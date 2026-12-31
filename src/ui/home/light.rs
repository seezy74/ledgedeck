//! A light: a tap switches it, a horizontal drag anywhere on it dims it.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::time::{Duration, Instant};

use gtk::prelude::*;

use super::fill::Fill;
use super::scroll::ScrollArea;
use super::text::{self, UNKNOWN};
use super::{Slot, WIDTH, later, layout, line, spinner};
use crate::fl;
use crate::hass::{EntityState, HassCmd};
use crate::state::Command;
use crate::ui::gesture::{Kind, Outcome};
use crate::ui::touch::{PRESSED, TouchInput, on_press};
use crate::ui::{set_class, svg};

const SYMBOL_SIZE: i32 = 32;

/// How long a released brightness waits for Home Assistant to confirm it.
const HELD: Duration = Duration::from_millis(1500);
/// How long a tap waits for the light to change.
const WORKING: Duration = Duration::from_secs(2);

/// The light between the finger and Home Assistant. Times count from any fixed
/// moment.
#[derive(Debug, Default)]
struct Light {
    online: bool,
    confirmed: Confirmed,
    press: Option<Press>,
    drag: Option<Drag>,
    /// A released brightness and until when it stands for the confirmed one.
    held: Option<(u8, Duration)>,
    /// A tap is under way, at most until then.
    working: Option<Duration>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct Confirmed {
    /// `None` if the light cannot be reached.
    on: Option<bool>,
    brightness: Option<u8>,
    dimmable: bool,
}

impl Confirmed {
    fn is_at(self, brightness: u8) -> bool {
        self.on == Some(true) && self.brightness == Some(brightness)
    }
}

/// What the user has seen when the finger went down.
#[derive(Debug, Clone, Copy)]
struct Press {
    on: bool,
    /// An earlier tap was still under way.
    busy: bool,
}

#[derive(Debug, Clone, Copy)]
enum Drag {
    Dimming {
        start: u8,
        /// The latest one that has been sent.
        sent: Option<u8>,
    },
    /// The rest of this touch does nothing.
    Dead,
}

impl Light {
    /// Without a link nothing is known and nothing is waited for.
    fn set_online(&mut self, online: bool) {
        self.online = online;
        if !online {
            self.confirmed = Confirmed::default();
            self.let_go();
        }
    }

    fn update(&mut self, state: &EntityState) {
        let &EntityState::Light {
            on,
            brightness,
            dimmable,
            ..
        } = state
        else {
            return;
        };
        let new = Confirmed {
            on,
            brightness,
            dimmable,
        };
        if self.working.is_some() && on == Some(false) {
            self.held = None;
        }
        // The same state once more is how a failed command is answered.
        if new == self.confirmed || on != self.confirmed.on {
            self.working = None;
        }
        self.confirmed = new;
        if on.is_none() {
            self.let_go();
        }
        if !dimmable && self.drag.is_some() {
            self.drag = Some(Drag::Dead);
        }
        self.held.take_if(|(value, _)| new.is_at(*value));
        self.check_press();
    }

    /// On or off and the brightness as the tile shows them.
    fn shown(&self) -> (Option<bool>, Option<u8>) {
        if !self.online {
            return (None, None);
        }
        if let Some(Drag::Dimming { start, sent }) = self.drag {
            return match sent.unwrap_or(start) {
                0 => (Some(false), None),
                value => (Some(true), Some(value)),
            };
        }
        match self.held {
            Some((value, _)) => (Some(true), Some(value)),
            None => (self.confirmed.on, self.confirmed.brightness),
        }
    }

    fn press(&mut self) {
        self.drag = None;
        self.press = self.shown().0.map(|on| Press {
            on,
            busy: self.working.is_some(),
        });
    }

    /// The state from which a tap switches the light over.
    fn tap(&mut self, now: Duration) -> Option<bool> {
        let press = self.press.take().filter(|press| !press.busy)?;
        self.working = Some(now + WORKING);
        Some(press.on)
    }

    /// The brightness to send for the finger's distance from where it went
    /// down, as a fraction of the tile's width.
    fn drag(&mut self, fraction: f64) -> Option<u8> {
        if self.drag.is_none() {
            self.drag = Some(self.begin_drag());
        }
        let Some(Drag::Dimming { start, sent }) = &mut self.drag else {
            return None;
        };
        // Only a tap switches off. A light that is off stays so until the
        // finger has moved to the right.
        let lowest = if *start == 0 && sent.is_none() {
            0.0
        } else {
            1.0
        };
        let value = (f64::from(*start) + fraction * 100.0).round();
        let value = value.clamp(lowest, 100.0) as u8;
        if value == sent.unwrap_or(*start) {
            return None;
        }
        *sent = Some(value);
        *sent
    }

    fn release(&mut self, fraction: f64, now: Duration) -> Option<u8> {
        let value = self.drag(fraction);
        self.cancel(now);
        value
    }

    /// Ends the touch. What has been sent stays on the tile for a while.
    fn cancel(&mut self, now: Duration) {
        self.press = None;
        if let Some(Drag::Dimming {
            sent: Some(value), ..
        }) = self.drag.take()
            && !self.confirmed.is_at(value)
        {
            self.held = Some((value, now + HELD));
        }
    }

    /// The light is out of reach: whatever the finger does means nothing.
    fn let_go(&mut self) {
        self.press = None;
        self.drag = self.drag.map(|_| Drag::Dead);
        self.held = None;
        self.working = None;
    }

    /// A press is void once the light is no longer as the user has seen it,
    /// even if it changes back.
    fn check_press(&mut self) {
        let on = self.shown().0;
        self.press.take_if(|press| Some(press.on) != on);
    }

    fn begin_drag(&mut self) -> Drag {
        let start = match self.shown() {
            (Some(true), Some(brightness)) => brightness,
            // On, but not how much: from the top nothing gets brighter.
            (Some(true), None) => 100,
            _ => 0,
        };
        if self.press.take().is_none() || !self.confirmed.dimmable {
            return Drag::Dead;
        }
        self.held = None;
        self.working = None;
        Drag::Dimming { start, sent: None }
    }

    fn expire(&mut self, now: Duration) {
        self.working.take_if(|until| now >= *until);
        self.held.take_if(|(_, until)| now >= *until);
        self.check_press();
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Look {
    On,
    Off,
    Unreachable,
    /// Not connected or not reported yet.
    Unknown,
}

impl Look {
    fn is_grey(self) -> bool {
        matches!(self, Self::Unreachable | Self::Unknown)
    }
}

/// What the tile shows besides the name.
#[derive(Debug, Clone, PartialEq)]
struct View {
    look: Look,
    text: String,
    /// Percent of the tile that is filled. Lights that cannot be dimmed have none.
    fill: u8,
    working: bool,
    dimming: bool,
}

impl View {
    fn of(light: &Light) -> Self {
        let (on, brightness) = light.shown();
        let brightness = brightness.filter(|_| light.confirmed.dimmable);
        let (look, text) = match on {
            None if light.online => (Look::Unreachable, fl!("state-unavailable")),
            None => (Look::Unknown, UNKNOWN.into()),
            Some(false) => (Look::Off, fl!("state-off")),
            Some(true) => {
                let text = brightness.map_or_else(|| fl!("state-on"), text::percent);
                (Look::On, text)
            }
        };
        Self {
            look,
            text,
            fill: brightness.unwrap_or_default(),
            working: light.working.is_some(),
            dimming: matches!(light.drag, Some(Drag::Dimming { .. })),
        }
    }
}

pub struct LightTile(Rc<Inner>);

struct Inner {
    id: String,
    widget: gtk::Overlay,
    fill: Fill,
    symbol: gtk::Image,
    spinner: gtk::Image,
    name: gtk::Label,
    text: gtk::Label,
    light: RefCell<Light>,
    born: Instant,
    look: Cell<Option<Look>>,
}

impl LightTile {
    pub fn new(touch: &TouchInput, area: &ScrollArea, id: String) -> Self {
        let fill = Fill::new();
        let symbol = gtk::Image::builder().pixel_size(SYMBOL_SIZE).build();
        let spinner = spinner(SYMBOL_SIZE);
        let name = line("name");
        name.set_hexpand(true);
        let text = gtk::Label::builder().css_classes(["state"]).build();
        let row = gtk::Box::builder().css_classes(["row"]).build();
        row.append(&symbol);
        row.append(&spinner);
        row.append(&name);
        row.append(&text);
        let widget = gtk::Overlay::builder()
            .css_classes(["home-tile", "light"])
            .width_request(WIDTH)
            .height_request(layout::LIGHT)
            // Cuts the fill to the rounded corners.
            .overflow(gtk::Overflow::Hidden)
            .child(&fill)
            .build();
        widget.add_overlay(&row);
        let tile = Self(Rc::new(Inner {
            id,
            widget,
            fill,
            symbol,
            spinner,
            name,
            text,
            light: RefCell::default(),
            born: Instant::now(),
            look: Cell::default(),
        }));

        // Weak: the targets belong to the touch input, not to the tiles.
        let (weak, area) = (Rc::downgrade(&tile.0), area.clone());
        on_press(&tile.0.widget, move || {
            if let Some(inner) = weak.upgrade()
                && !area.is_coasting()
            {
                inner.light.borrow_mut().press();
            }
        });
        let weak = Rc::downgrade(&tile.0);
        // Whether it can be dimmed is only known later and may change.
        touch.add_target(&tile.0.widget, Kind::Slider, move |outcome| {
            weak.upgrade()?.react(outcome).map(Command::Hass)
        });
        tile.0.render();
        tile
    }
}

impl Slot for LightTile {
    fn widget(&self) -> &gtk::Widget {
        self.0.widget.upcast_ref()
    }

    fn set_name(&self, name: &str) {
        self.0.name.set_label(name);
    }

    fn show(&self, state: Option<&EntityState>) {
        let mut light = self.0.light.borrow_mut();
        light.set_online(state.is_some());
        if let Some(state) = state {
            light.update(state);
        }
        drop(light);
        self.0.render();
    }
}

impl Inner {
    fn react(self: Rc<Self>, outcome: Outcome) -> Option<HassCmd> {
        let now = self.born.elapsed();
        let width = f64::from(self.widget.width().max(1));
        let dim = |percent| HassCmd::Dim(self.id.clone(), percent);
        let mut light = self.light.borrow_mut();
        let command = match outcome {
            Outcome::Tap => {
                let seen = light.tap(now);
                self.expire_after(WORKING);
                let id = self.id.clone();
                seen.map(|seen| HassCmd::ToggleLight { id, seen })
            }
            Outcome::DragX(distance) => light.drag(distance / width).map(dim),
            Outcome::DragEnd(distance) => {
                self.expire_after(HELD);
                light.release(distance / width, now).map(dim)
            }
            Outcome::Cancelled => {
                self.expire_after(HELD);
                light.cancel(now);
                None
            }
            _ => None,
        };
        drop(light);
        if let Outcome::DragX(_) = outcome {
            // No longer a tap.
            self.widget.remove_css_class(PRESSED);
        }
        self.render();
        command
    }

    fn expire_after(self: &Rc<Self>, delay: Duration) {
        let weak = Rc::downgrade(self);
        later(delay, move || {
            if let Some(inner) = Weak::upgrade(&weak) {
                inner.light.borrow_mut().expire(inner.born.elapsed());
                inner.render();
            }
        });
    }

    fn render(&self) {
        let view = View::of(&self.light.borrow());
        if self.look.replace(Some(view.look)) != Some(view.look) {
            self.symbol.set_paintable(Some(&svg(match view.look {
                Look::On => include_bytes!("../../../data/icons/lamp-on.svg"),
                Look::Off => include_bytes!("../../../data/icons/lamp-off.svg"),
                Look::Unreachable => include_bytes!("../../../data/icons/warning.svg"),
                Look::Unknown => include_bytes!("../../../data/icons/lamp-unknown.svg"),
            })));
        }
        set_class(&self.widget, "on", view.look == Look::On);
        set_class(&self.widget, "grey", view.look.is_grey());
        set_class(&self.widget, "dimming", view.dimming);
        self.symbol.set_visible(!view.working);
        self.spinner.set_visible(view.working);
        self.text.set_label(&view.text);
        self.fill.set_percent(view.fill);
    }
}

/// The text for a state and what a tap and a drag on it would send.
#[cfg(test)]
pub fn try_out(state: &EntityState, online: bool) -> (bool, String, usize) {
    let mut light = Light::default();
    light.set_online(online);
    light.update(state);
    let view = View::of(&light);
    light.press();
    let tapped = light.tap(Duration::ZERO).is_some();
    light.press();
    let dragged = light.release(0.5, Duration::ZERO).is_some();
    let sent = [tapped, dragged].into_iter().filter(|sent| *sent).count();
    (view.look.is_grey(), view.text, sent)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::{Language, speak};

    fn at(ms: u64) -> Duration {
        Duration::from_millis(ms)
    }

    fn state(on: Option<bool>, brightness: Option<u8>, dimmable: bool) -> EntityState {
        EntityState::Light {
            id: "light.a".into(),
            name: "A".into(),
            on,
            brightness,
            dimmable,
        }
    }

    fn off() -> EntityState {
        state(Some(false), None, true)
    }

    fn on(brightness: u8) -> EntityState {
        state(Some(true), Some(brightness), true)
    }

    fn light(state: EntityState) -> Light {
        let mut light = Light::default();
        light.set_online(true);
        light.update(&state);
        light
    }

    fn text(light: &Light) -> String {
        View::of(light).text.replace('\u{202f}', " ")
    }

    #[test]
    fn every_state_has_its_look() {
        let _german = speak(Language::De);
        for (state, look, text, fill) in [
            (off(), Look::Off, "Aus", 0),
            (on(45), Look::On, "45\u{202f}%", 45),
            (state(Some(true), None, true), Look::On, "An", 0),
            // A light that cannot be dimmed has no bar.
            (state(Some(true), Some(45), false), Look::On, "An", 0),
            (state(Some(false), None, false), Look::Off, "Aus", 0),
            (
                state(None, None, false),
                Look::Unreachable,
                "Nicht erreichbar",
                0,
            ),
        ] {
            let expected = View {
                look,
                text: text.into(),
                fill,
                working: false,
                dimming: false,
            };
            let mut light = light(state);
            assert_eq!(View::of(&light), expected);
            light.set_online(false);
            let offline = View {
                look: Look::Unknown,
                text: "–".into(),
                fill: 0,
                ..expected
            };
            assert_eq!(View::of(&light), offline);
        }
    }

    #[test]
    fn a_tap_switches_from_what_was_seen() {
        for (state, seen) in [(off(), false), (on(45), true)] {
            let mut light = light(state);
            light.press();
            assert_eq!(light.tap(at(0)), Some(seen));
            assert_eq!(light.tap(at(0)), None, "every press counts once");
        }
    }

    #[test]
    fn a_tap_does_nothing_if_the_light_has_been_switched_meanwhile() {
        for (before, after) in [(off(), on(45)), (on(45), off())] {
            for between in [None, Some(before.clone())] {
                let mut light = light(before.clone());
                light.press();
                light.update(&after);
                // Even if it is back again: the user has not seen that.
                between.iter().for_each(|state| light.update(state));
                assert_eq!(light.tap(at(0)), None);
            }
        }
        // Another brightness does not change what the tap means.
        let mut light = light(on(45));
        light.press();
        light.update(&on(46));
        assert_eq!(light.tap(at(0)), Some(true));
    }

    #[test]
    fn unknown_lights_do_not_react() {
        let unknown = state(None, None, false);
        let mut offline = light(on(45));
        offline.set_online(false);
        // Reported again, but the link is not complete yet.
        offline.update(&on(45));
        for mut light in [light(unknown.clone()), offline, Light::default()] {
            light.press();
            assert_eq!(light.tap(at(0)), None);
            light.press();
            assert_eq!(light.drag(0.5), None);
            assert_eq!(light.release(0.5, at(0)), None);
            assert!(View::of(&light).look.is_grey());
        }
        // Lost while the finger is on it.
        for lose in [
            |light: &mut Light| light.set_online(false),
            |light: &mut Light| light.update(&state(None, None, false)),
        ] {
            let mut light = light(on(45));
            light.press();
            lose(&mut light);
            light.set_online(true);
            light.update(&on(45));
            assert_eq!(light.tap(at(0)), None);

            light.press();
            assert_eq!(light.drag(0.1), Some(55));
            lose(&mut light);
            assert!(View::of(&light).look.is_grey());
            light.set_online(true);
            light.update(&on(45));
            assert_eq!(light.drag(0.2), None);
            assert_eq!(light.release(0.3, at(10)), None);
            assert_eq!(text(&light), "45%");
        }
    }

    #[test]
    fn a_tap_shows_the_confirmed_state_until_it_changes() {
        let _german = speak(Language::De);
        let mut light = light(off());
        light.press();
        light.tap(at(0));
        let view = View::of(&light);
        assert_eq!((view.text.as_str(), view.working), ("Aus", true));
        light.update(&on(80));
        let view = View::of(&light);
        assert_eq!((view.fill, view.working), (80, false));
    }

    #[test]
    fn a_tap_without_an_effect_ends_after_two_seconds_or_a_refusal() {
        let mut light = light(on(45));
        light.press();
        light.tap(at(0));
        light.update(&on(44));
        light.expire(at(1999));
        assert!(View::of(&light).working);
        light.expire(at(2000));
        assert!(!View::of(&light).working);

        light.press();
        light.tap(at(3000));
        // The same state once more is the answer to a failed command.
        light.update(&on(44));
        assert!(!View::of(&light).working);
    }

    #[test]
    fn while_a_tap_is_under_way_another_one_does_nothing() {
        let mut light = light(off());
        light.press();
        light.tap(at(0));
        light.press();
        assert_eq!(light.tap(at(100)), None);
        // Dimming is possible: it says plainly what is wanted.
        light.press();
        assert_eq!(light.drag(0.3), Some(30));
        assert!(!View::of(&light).working);
    }

    #[test]
    fn touching_never_makes_the_brightness_jump() {
        let mut light = light(on(45));
        light.press();
        assert_eq!(text(&light), "45%");
        light.cancel(at(0));
        assert_eq!(text(&light), "45%");
        light.press();
        assert_eq!(light.drag(0.03), Some(48));
        assert_eq!(light.drag(0.5), Some(95));
        assert_eq!(light.drag(1.0), Some(100));
        assert_eq!(light.drag(1.2), None, "nothing new");
        assert_eq!(light.drag(-0.25), Some(20));
        assert_eq!(light.release(0.0, at(0)), Some(45));
    }

    #[test]
    fn a_drag_never_switches_a_light_off() {
        let mut light = light(on(45));
        light.press();
        assert_eq!(light.drag(-0.44), Some(1));
        assert_eq!(light.drag(-1.0), None);
        let view = View::of(&light);
        assert_eq!((view.look, view.fill, view.dimming), (Look::On, 1, true));
        assert_eq!(light.release(-2.0, at(0)), None);
    }

    #[test]
    fn a_light_that_is_off_starts_at_zero() {
        let _german = speak(Language::De);
        let mut light = light(off());
        light.press();
        // To the left there is nothing to dim, and it must not come on.
        assert_eq!(light.drag(-0.2), None);
        assert_eq!(text(&light), "Aus");
        assert_eq!(light.drag(0.004), None);
        assert_eq!(light.drag(0.03), Some(3));
        assert_eq!(text(&light), "3 %");
        // From here on it is on.
        assert_eq!(light.drag(-0.2), Some(1));
        assert_eq!(light.release(0.6, at(0)), Some(60));

        light = self::light(off());
        light.press();
        assert_eq!(light.release(-0.5, at(0)), None);
        assert_eq!(text(&light), "Aus");
    }

    #[test]
    fn a_light_without_a_known_brightness_is_dimmed_from_the_top() {
        let mut light = light(state(Some(true), None, true));
        light.press();
        assert_eq!(light.drag(-0.1), Some(90));
    }

    #[test]
    fn lights_that_cannot_be_dimmed_ignore_drags() {
        let _german = speak(Language::De);
        let mut light = light(state(Some(true), None, false));
        light.press();
        assert_eq!(light.drag(0.3), None);
        assert!(!View::of(&light).dimming);
        assert_eq!(light.release(0.3, at(0)), None);
        assert_eq!(text(&light), "An");
    }

    #[test]
    fn while_dragging_the_tile_follows_the_finger_and_ignores_events() {
        let mut light = light(on(45));
        light.press();
        light.drag(0.2);
        light.update(&on(50));
        light.update(&off());
        assert_eq!(text(&light), "65%");
        // The distance still counts from where the drag has begun.
        assert_eq!(light.drag(0.3), Some(75));
        assert_eq!(light.release(0.3, at(0)), None);
        assert_eq!(text(&light), "75%");
    }

    #[test]
    fn a_light_switched_before_the_drag_begins_is_left_alone() {
        for (before, after) in [(off(), on(45)), (on(45), off())] {
            let mut light = light(before);
            light.press();
            light.update(&after);
            let shown = text(&light);
            assert_eq!(light.drag(0.3), None);
            assert_eq!(light.release(0.4, at(0)), None);
            assert_eq!(text(&light), shown);
        }
    }

    #[test]
    fn after_release_the_value_stays_until_it_is_confirmed() {
        let mut light = light(on(45));
        light.press();
        light.drag(0.1);
        light.release(0.3, at(0));
        light.update(&on(55));
        light.expire(at(1499));
        assert_eq!(text(&light), "75%");
        light.update(&on(75));
        light.update(&on(20));
        assert_eq!(text(&light), "20%", "confirmed, so Home Assistant counts");
    }

    #[test]
    fn without_a_confirmation_the_confirmed_state_comes_back() {
        for state in [on(45), off()] {
            let mut light = light(state);
            let before = View::of(&light);
            light.press();
            light.drag(0.2);
            light.release(0.3, at(100));
            assert_eq!(View::of(&light).look, Look::On);
            light.expire(at(1600));
            assert_eq!(View::of(&light), before);
        }
    }

    #[test]
    fn a_value_confirmed_during_the_drag_needs_no_waiting() {
        let mut light = light(on(45));
        light.press();
        light.drag(0.2);
        light.update(&on(65));
        light.release(0.2, at(0));
        light.update(&on(30));
        assert_eq!(text(&light), "30%");
    }

    #[test]
    fn a_cancelled_drag_keeps_what_has_been_sent() {
        let mut light = light(on(45));
        light.press();
        light.drag(0.2);
        light.cancel(at(0));
        assert_eq!(text(&light), "65%");
        assert_eq!(light.release(0.5, at(10)), None);
        light.expire(at(1500));
        assert_eq!(text(&light), "45%");
    }

    /// Switched off by a tap while the value of a drag is still on the tile.
    #[test]
    fn a_tap_ends_the_waiting_for_a_brightness() {
        let _german = speak(Language::De);
        let mut light = light(on(45));
        light.press();
        light.release(0.3, at(0));
        light.press();
        assert_eq!(light.tap(at(100)), Some(true));
        light.update(&off());
        assert_eq!(text(&light), "Aus");
    }

    /// The next drag begins at what is on the tile, not at the older state.
    #[test]
    fn a_second_drag_continues_the_first() {
        let mut light = light(on(45));
        light.press();
        light.release(0.3, at(0));
        light.press();
        light.expire(at(1500));
        assert_eq!(text(&light), "45%");
        light.cancel(at(1500));

        light.press();
        light.release(0.3, at(2000));
        light.press();
        assert_eq!(light.drag(0.1), Some(85));
    }
}
