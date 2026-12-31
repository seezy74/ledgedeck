//! The volume row of the media card: mute button, slider and percentage.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};

use gtk::glib;
use gtk::prelude::*;

use super::gesture::{Kind, Outcome};
use super::set_class;
use super::touch::{TouchInput, on_press};
use crate::audio::{DeviceCmd, Output, VolumeCmd, VolumeState};
use crate::fl;
use crate::i18n;
use crate::state::Command;

/// The pause between two values while dragging: at most 20 a second.
const PAUSE: Duration = Duration::from_millis(50);
/// How long a released value waits for the server to confirm it.
const CONFIRM: Duration = Duration::from_millis(500);
/// Height of the row and size of the button.
const HEIGHT: i32 = 56;
/// Room for the longest text, so that the slider keeps its width.
const TEXT_WIDTH: i32 = 80;

const MUTED: &str = "audio-volume-muted-symbolic";
const LOW: &str = "audio-volume-low-symbolic";
const MEDIUM: &str = "audio-volume-medium-symbolic";
const HIGH: &str = "audio-volume-high-symbolic";

/// What the row shows for a state.
struct View {
    icon: &'static str,
    text: String,
    percent: u8,
    dim_slider: bool,
    /// There is a device.
    enabled: bool,
}

impl View {
    fn of(state: Option<VolumeState>) -> Self {
        let Some(VolumeState { percent, muted }) = state else {
            return Self {
                icon: LOW,
                text: fl!("volume-no-device"),
                percent: 0,
                dim_slider: false,
                enabled: false,
            };
        };
        let (icon, text) = if muted {
            (MUTED, fl!("volume-muted"))
        } else {
            let icon = match percent {
                0..=33 => LOW,
                34..=66 => MEDIUM,
                _ => HIGH,
            };
            (icon, i18n::percent(&percent.to_string(), ' '))
        };
        Self {
            icon,
            text,
            percent,
            dim_slider: muted,
            enabled: true,
        }
    }
}

/// The slider's value between the finger and the server. Times count from any
/// fixed moment.
#[derive(Default)]
struct Slider {
    output: Option<Output>,
    /// The device a finger has come down on. `None` as well once the finger can
    /// do nothing more, because another one has become the default.
    pressed: Option<u64>,
    drag: Option<Drag>,
    /// A released value and until when it stands for the server's one.
    held: Option<(u8, Duration)>,
}

struct Drag {
    device: u64,
    start: u8,
    value: u8,
    sent: u8,
    sent_at: Option<Duration>,
    /// The device has changed: the rest of this touch does nothing.
    dead: bool,
}

#[derive(Default)]
struct Step {
    command: Option<DeviceCmd>,
    /// When to call [`Slider::flush`], counted from now.
    later: Option<Duration>,
}

impl Slider {
    fn update(&mut self, output: Option<Output>) {
        let device = output.map(|o| o.device);
        self.pressed.take_if(|pressed| device != Some(*pressed));
        if let Some(drag) = &mut self.drag
            && device != Some(drag.device)
        {
            drag.dead = true;
        }
        let same = device == self.output.map(|o| o.device);
        let confirmed = output.map(|o| o.state.percent) == self.held.map(|(value, _)| value);
        if !same || confirmed {
            self.held = None;
        }
        self.output = output;
    }

    /// A finger goes down on the track.
    fn press(&mut self) {
        self.pressed = self.output.map(|output| output.device);
    }

    fn shown(&self) -> Option<VolumeState> {
        let mut state = self.output?.state;
        if let Some(drag) = self.drag.as_ref().filter(|drag| !drag.dead) {
            state.percent = drag.value;
        } else if let Some((value, _)) = self.held {
            state.percent = value;
        }
        Some(state)
    }

    /// Takes the finger's distance from where it went down, as a fraction of
    /// the track.
    fn follow(&mut self, fraction: f64) -> Option<&mut Drag> {
        if self.drag.is_none() {
            let device = self.pressed.take()?;
            let start = self.shown()?.percent;
            self.drag = Some(Drag {
                device,
                start,
                value: start,
                sent: start,
                sent_at: None,
                dead: false,
            });
        }
        let drag = self.drag.as_mut().filter(|drag| !drag.dead)?;
        let value = (f64::from(drag.start) + fraction * 100.0).round();
        drag.value = value.clamp(0.0, 100.0) as u8;
        Some(drag)
    }

    fn drag(&mut self, fraction: f64, now: Duration) -> Step {
        if self.follow(fraction).is_none() {
            return Step::default();
        }
        let command = self.flush(now);
        let later = self.due(now);
        Step { command, later }
    }

    /// How long until a value that is held back may be sent.
    fn due(&self, now: Duration) -> Option<Duration> {
        let drag = self.drag.as_ref().filter(|drag| !drag.dead)?;
        let sent = drag.sent_at.filter(|_| drag.value != drag.sent)?;
        Some((sent + PAUSE).saturating_sub(now))
    }

    /// The latest value, if it is new and the pause is over.
    fn flush(&mut self, now: Duration) -> Option<DeviceCmd> {
        let drag = self.drag.as_mut().filter(|drag| !drag.dead)?;
        let too_soon = drag.sent_at.is_some_and(|sent| now < sent + PAUSE);
        if drag.value == drag.sent || too_soon {
            return None;
        }
        drag.sent = drag.value;
        drag.sent_at = Some(now);
        Some(drag.command())
    }

    /// The final value goes out whatever the pause.
    fn release(&mut self, fraction: f64, now: Duration) -> Option<DeviceCmd> {
        let command = self
            .follow(fraction)
            .filter(|drag| drag.value != drag.sent)
            .map(|drag| {
                drag.sent = drag.value;
                drag.sent_at = Some(now);
                drag.command()
            });
        self.cancel(now);
        command
    }

    /// Ends the drag. What has been sent stays on the screen for a while.
    fn cancel(&mut self, now: Duration) {
        self.pressed = None;
        if let Some(drag) = self.drag.take()
            && !drag.dead
            && drag.sent_at.is_some()
        {
            self.held = Some((drag.sent, now + CONFIRM));
        }
    }

    fn expire(&mut self, now: Duration) {
        self.held.take_if(|(_, until)| now >= *until);
    }
}

impl Drag {
    fn command(&self) -> DeviceCmd {
        DeviceCmd {
            device: self.device,
            cmd: VolumeCmd::Set(self.sent),
        }
    }
}

#[derive(Clone)]
pub struct VolumeRow(Rc<Inner>);

struct Inner {
    row: gtk::Box,
    button: gtk::Box,
    icon: gtk::Image,
    track: gtk::Box,
    scale: gtk::Scale,
    text: gtk::Label,
    slider: RefCell<Slider>,
    born: Instant,
    /// A timer for [`Slider::flush`] is running.
    waiting: Cell<bool>,
}

impl VolumeRow {
    pub fn new(touch: &TouchInput) -> Self {
        let icon = gtk::Image::builder().pixel_size(28).hexpand(true).build();
        let button = gtk::Box::builder()
            .css_classes(["volume-button"])
            .width_request(HEIGHT)
            .height_request(HEIGHT)
            .hexpand(false)
            .build();
        button.append(&icon);

        // Only shows the value: it gets no events, or a touch would make it
        // jump to the finger.
        let scale = gtk::Scale::with_range(gtk::Orientation::Horizontal, 0.0, 100.0, 1.0);
        scale.set_draw_value(false);
        scale.set_can_target(false);
        scale.set_focusable(false);
        scale.set_hexpand(true);
        scale.set_valign(gtk::Align::Center);
        let track = gtk::Box::builder()
            .css_classes(["volume-track"])
            .height_request(HEIGHT)
            .hexpand(true)
            .build();
        track.append(&scale);

        let text = gtk::Label::builder()
            .css_classes(["volume-text"])
            .width_request(TEXT_WIDTH)
            .xalign(1.0)
            .build();

        let row = gtk::Box::builder().css_classes(["volume"]).build();
        row.append(&button);
        row.append(&track);
        row.append(&text);

        let volume = Self(Rc::new(Inner {
            row,
            button,
            icon,
            track,
            scale,
            text,
            slider: RefCell::default(),
            born: Instant::now(),
            waiting: Cell::default(),
        }));

        // Weak: the row holds no touch input, which in turn holds the targets.
        let weak = Rc::downgrade(&volume.0);
        touch.add_target(
            &volume.0.button,
            Kind::Key { hold: false },
            move |outcome| {
                let inner = weak.upgrade()?;
                let output = inner.slider.borrow().output?;
                (outcome == Outcome::Tap).then_some(Command::Volume(DeviceCmd {
                    device: output.device,
                    cmd: VolumeCmd::ToggleMute,
                }))
            },
        );
        let weak = Rc::downgrade(&volume.0);
        on_press(&volume.0.track, move || {
            if let Some(inner) = weak.upgrade() {
                inner.slider.borrow_mut().press();
            }
        });
        let weak = Rc::downgrade(&volume.0);
        let sender = touch.sender();
        touch.add_target(&volume.0.track, Kind::Slider, move |outcome| {
            let row = Self(weak.upgrade()?);
            row.react(outcome, &sender).map(Command::Volume)
        });
        volume.render();
        volume
    }

    pub fn widget(&self) -> &gtk::Box {
        &self.0.row
    }

    pub fn show(&self, output: Option<Output>) {
        self.0.slider.borrow_mut().update(output);
        self.render();
    }

    /// `send` is for values that are due while the finger rests.
    fn react(&self, outcome: Outcome, send: &Rc<dyn Fn(Command)>) -> Option<DeviceCmd> {
        let inner = &self.0;
        let now = inner.born.elapsed();
        let width = f64::from(inner.track.width().max(1));
        let command = match outcome {
            Outcome::DragX(dx) => {
                let step = inner.slider.borrow_mut().drag(dx / width, now);
                if let Some(later) = step.later {
                    self.flush_after(later, send.clone());
                }
                step.command
            }
            Outcome::DragEnd(dx) => {
                let command = inner.slider.borrow_mut().release(dx / width, now);
                self.expire_later();
                command
            }
            Outcome::Cancelled => {
                inner.slider.borrow_mut().cancel(now);
                self.expire_later();
                None
            }
            _ => None,
        };
        self.render();
        command
    }

    fn flush_after(&self, delay: Duration, send: Rc<dyn Fn(Command)>) {
        if self.0.waiting.replace(true) {
            return;
        }
        let row = self.clone();
        // A millisecond more, as timers count in whole ones.
        glib::timeout_add_local_once(delay + Duration::from_millis(1), move || {
            row.0.waiting.set(false);
            let now = row.0.born.elapsed();
            let command = row.0.slider.borrow_mut().flush(now);
            if let Some(command) = command {
                send(Command::Volume(command));
            }
            let due = row.0.slider.borrow().due(now);
            if let Some(later) = due {
                row.flush_after(later, send);
            }
        });
    }

    fn expire_later(&self) {
        let row = self.clone();
        glib::timeout_add_local_once(CONFIRM + Duration::from_millis(1), move || {
            let now = row.0.born.elapsed();
            row.0.slider.borrow_mut().expire(now);
            row.render();
        });
    }

    fn render(&self) {
        let inner = &self.0;
        let view = View::of(inner.slider.borrow().shown());
        inner.icon.set_icon_name(Some(view.icon));
        inner.text.set_label(&view.text);
        inner.scale.set_value(f64::from(view.percent));
        set_class(&inner.track, "muted", view.dim_slider);
        set_class(&inner.row, "disabled", !view.enabled);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::{Language, speak};

    fn output(device: u64, percent: u8) -> Output {
        Output {
            device,
            state: VolumeState {
                percent,
                muted: false,
            },
        }
    }

    fn set(device: u64, percent: u8) -> Option<DeviceCmd> {
        let cmd = VolumeCmd::Set(percent);
        Some(DeviceCmd { device, cmd })
    }

    fn at(ms: u64) -> Duration {
        Duration::from_millis(ms)
    }

    fn slider(percent: u8) -> Slider {
        let mut slider = Slider::default();
        slider.update(Some(output(1, percent)));
        slider.press();
        slider
    }

    fn percent(slider: &Slider) -> u8 {
        slider.shown().unwrap().percent
    }

    #[test]
    fn dragging_changes_the_value_by_the_distance_not_to_the_position() {
        let mut slider = slider(30);
        assert_eq!(slider.drag(0.25, at(0)).command, set(1, 55));
        assert_eq!(slider.drag(-0.1, at(60)).command, set(1, 20));
        assert_eq!(slider.drag(5.0, at(120)).command, set(1, 100));
        assert_eq!(slider.drag(-5.0, at(180)).command, set(1, 0));
    }

    #[test]
    fn a_tap_changes_nothing() {
        let mut slider = slider(30);
        slider.cancel(at(0));
        assert_eq!(percent(&slider), 30);
        assert_eq!(slider.flush(at(100)), None);
    }

    #[test]
    fn while_dragging_the_slider_follows_the_finger_and_ignores_echoes() {
        let mut slider = slider(30);
        slider.drag(0.25, at(0));
        slider.update(Some(output(1, 31)));
        assert_eq!(percent(&slider), 55);
        // The distance still counts from where the drag began.
        assert_eq!(slider.drag(0.3, at(60)).command, set(1, 60));
    }

    #[test]
    fn at_most_20_values_a_second_and_the_final_one_always() {
        let mut slider = slider(0);
        let mut sent = Vec::new();
        for ms in 0..1000 {
            let step = slider.drag(ms as f64 / 1000.0, at(ms));
            sent.extend(step.command);
        }
        assert!(sent.len() <= 20, "{}", sent.len());
        assert!(sent.len() >= 18, "{}", sent.len());
        assert_eq!(slider.release(1.0, at(1000)), set(1, 100));
    }

    #[test]
    fn a_resting_finger_gets_its_value_sent_after_the_pause() {
        let mut slider = slider(30);
        slider.drag(0.1, at(0));
        let step = slider.drag(0.2, at(10));
        assert_eq!(step.command, None);
        assert_eq!(step.later, Some(at(40)));
        assert_eq!(slider.flush(at(30)), None);
        assert_eq!(slider.flush(at(50)), set(1, 50));
        assert_eq!(slider.flush(at(120)), None);
        assert_eq!(slider.release(0.2, at(130)), None);
    }

    /// A timer that runs late can find that a value has just gone out.
    #[test]
    fn a_value_that_is_still_waiting_says_when_it_is_due() {
        let mut slider = slider(30);
        slider.drag(0.1, at(0));
        slider.drag(0.2, at(60));
        slider.drag(0.3, at(70));
        assert_eq!(slider.flush(at(75)), None);
        assert_eq!(slider.due(at(75)), Some(at(35)));
        assert_eq!(slider.flush(at(110)), set(1, 60));
        assert_eq!(slider.due(at(110)), None);
    }

    #[test]
    fn after_release_the_value_stays_until_confirmed() {
        let mut slider = slider(30);
        slider.drag(0.2, at(0));
        slider.release(0.3, at(10));
        slider.update(Some(output(1, 50)));
        assert_eq!(percent(&slider), 60);
        slider.expire(at(400));
        assert_eq!(percent(&slider), 60);
        slider.update(Some(output(1, 60)));
        slider.update(Some(output(1, 45)));
        assert_eq!(percent(&slider), 45, "confirmed, so the server counts");
    }

    #[test]
    fn without_a_confirmation_the_server_counts_again_after_500_ms() {
        let mut slider = slider(30);
        slider.drag(0.2, at(0));
        slider.release(0.2, at(100));
        slider.expire(at(599));
        assert_eq!(percent(&slider), 50);
        slider.expire(at(600));
        assert_eq!(percent(&slider), 30);
    }

    #[test]
    fn a_value_above_100_stays_until_the_user_lowers_it() {
        let mut slider = slider(100);
        assert_eq!(slider.drag(0.3, at(0)).command, None);
        assert_eq!(slider.release(0.3, at(10)), None);
        slider.press();
        assert_eq!(slider.drag(-0.1, at(20)).command, set(1, 90));
    }

    #[test]
    fn a_new_default_device_ends_the_drag() {
        for new in [Some(output(2, 80)), None] {
            let mut slider = slider(30);
            slider.drag(0.2, at(0));
            slider.drag(0.3, at(10));
            slider.update(new);
            assert_eq!(slider.flush(at(100)), None);
            assert_eq!(slider.drag(0.5, at(100)).command, None);
            assert_eq!(slider.shown(), new.map(|o| o.state));
            assert_eq!(slider.release(0.5, at(200)), None);
            // The next touch works again.
            slider.update(Some(output(3, 10)));
            slider.press();
            assert_eq!(slider.drag(0.1, at(300)).command, set(3, 20));
        }
    }

    /// The finger is down but has not moved yet.
    #[test]
    fn a_touch_belongs_to_the_device_it_has_begun_on() {
        for (before, after) in [
            (Some(output(1, 30)), Some(output(2, 80))),
            (Some(output(1, 30)), None),
            (None, Some(output(2, 80))),
        ] {
            let mut slider = Slider::default();
            slider.update(before);
            slider.press();
            slider.update(after);
            // Also if the first one comes back.
            for output in [after, before] {
                slider.update(output);
                assert_eq!(slider.drag(0.2, at(0)).command, None);
                assert_eq!(slider.shown(), output.map(|o| o.state));
            }
            slider.update(after);
            assert_eq!(slider.release(0.3, at(100)), None);
        }
        // Another volume of the same device is no reason to stop.
        let mut slider = slider(30);
        slider.update(Some(output(1, 40)));
        assert_eq!(slider.drag(0.2, at(0)).command, set(1, 60));
    }

    #[test]
    fn a_cancelled_drag_sends_nothing_more() {
        let mut slider = slider(30);
        slider.drag(0.2, at(0));
        slider.drag(0.4, at(10));
        slider.cancel(at(20));
        assert_eq!(slider.flush(at(100)), None);
        assert_eq!(percent(&slider), 50, "what has been sent");
        slider.expire(at(520));
        assert_eq!(percent(&slider), 30);
    }

    #[test]
    fn muted_is_said_and_keeps_the_position() {
        let _german = speak(Language::De);
        let state = |percent, muted| Some(VolumeState { percent, muted });
        let view = View::of(state(40, true));
        assert_eq!((view.text.as_str(), view.icon), ("Stumm", MUTED));
        assert_eq!(
            (view.percent, view.dim_slider, view.enabled),
            (40, true, true)
        );
        for (percent, icon) in [(0, LOW), (33, LOW), (34, MEDIUM), (66, MEDIUM), (67, HIGH)] {
            let view = View::of(state(percent, false));
            assert_eq!((view.icon, view.dim_slider), (icon, false), "{percent}");
            assert_eq!(view.text, format!("{percent} %"));
        }
        let view = View::of(None);
        assert_eq!(view.text, "Kein Gerät");
        assert!(!view.enabled);
        let _english = speak(Language::En);
        assert_eq!(View::of(state(40, false)).text, "40%");
    }
}
