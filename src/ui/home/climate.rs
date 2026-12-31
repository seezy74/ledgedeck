//! A climate device: temperatures, a target that is changed in steps and, if
//! the device can be switched, a power button.

use std::cell::RefCell;
use std::rc::{Rc, Weak};
use std::time::{Duration, Instant};

use gtk::prelude::*;

use super::mark::{Badge, Mark};
use super::scroll::ScrollArea;
use super::text::{self, UNKNOWN};
use super::{Slot, WIDTH, later, layout, line, spinner};
use crate::fl;
use crate::hass::{EntityState, HassCmd, next_target};
use crate::state::Command;
use crate::ui::gesture::{Kind, Outcome};
use crate::ui::touch::{TouchInput, on_press};
use crate::ui::{set_class, svg};

const BUTTON_SIZE: i32 = 64;
const SYMBOL_SIZE: i32 = 28;
const MARK_SIZE: i32 = 18;
/// Room for the longest target, so that the buttons stay where they are.
const TARGET_WIDTH: i32 = 92;

/// A new target is sent once the user has stopped tapping for this long.
const SETTLED: Duration = Duration::from_millis(600);
/// How long a target that has been sent waits for confirmation.
const CONFIRM: Duration = Duration::from_secs(3);
/// How long a tap on the power button waits for the device to change.
const WORKING: Duration = Duration::from_secs(2);
/// Targets that differ by less are the same one.
const SAME: f64 = 0.001;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Button {
    Power,
    Minus,
    Plus,
}

/// The device between the finger and Home Assistant. Times count from any
/// fixed moment.
#[derive(Debug, Default)]
struct Climate {
    online: bool,
    confirmed: Confirmed,
    press: Option<Press>,
    pending: Option<Pending>,
    /// A tap on the power button is under way, at most until then.
    working: Option<Duration>,
    /// Stays while the device is out of reach, so that the card keeps its form.
    can_switch: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct Confirmed {
    /// `None` if the device cannot be reached.
    on: Option<bool>,
    current: Option<f64>,
    target: Option<f64>,
    step: f64,
    min: f64,
    max: f64,
}

/// What a tap means, decided by what was there when the finger went down.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Press {
    Switch { from: bool },
    Step { from: f64, to: f64 },
}

/// A target the user has chosen and Home Assistant has not confirmed.
#[derive(Debug, Clone, Copy)]
struct Pending {
    target: f64,
    phase: Phase,
    /// An earlier target is on its way, so the confirmed one is about to change.
    sent_before: bool,
}

#[derive(Debug, Clone, Copy)]
enum Phase {
    /// To be sent then.
    Settling(Duration),
    /// Forgotten then.
    Sent(Duration),
}

impl Climate {
    /// Without a link nothing is known and nothing is waited for.
    fn set_online(&mut self, online: bool) {
        self.online = online;
        if !online {
            self.confirmed = Confirmed::default();
            self.working = None;
            self.check();
        }
    }

    fn update(&mut self, state: &EntityState) {
        let &EntityState::Climate {
            current,
            target,
            step,
            min,
            max,
            on,
            can_switch,
            ..
        } = state
        else {
            return;
        };
        let new = Confirmed {
            on,
            current,
            target,
            step,
            min,
            max,
        };
        // The same state once more is how a failed command is answered.
        if new == self.confirmed || on != self.confirmed.on {
            self.working = None;
        }
        self.confirmed = new;
        if on.is_some() {
            self.can_switch = can_switch;
        }
        self.pending.take_if(|pending| {
            matches!(pending.phase, Phase::Sent(_)) && is_same(target, pending.target)
        });
        self.check();
    }

    fn on(&self) -> Option<bool> {
        self.confirmed.on.filter(|_| self.online)
    }

    /// The target on the card.
    fn target(&self) -> Option<f64> {
        let confirmed = self.on().and(self.confirmed.target)?;
        Some(self.pending.map_or(confirmed, |pending| pending.target))
    }

    /// Where a step leads. `None` if the button does nothing.
    fn next(&self, up: bool) -> Option<f64> {
        let Confirmed { step, min, max, .. } = self.confirmed;
        next_target(self.target()?, up, step, min, max)
    }

    fn press(&mut self, button: Button) {
        let step = |up| {
            let (from, to) = self.target().zip(self.next(up))?;
            Some(Press::Step { from, to })
        };
        self.press = match button {
            Button::Minus => step(false),
            Button::Plus => step(true),
            Button::Power => {
                let ready = self.can_switch && self.working.is_none();
                let on = self.on().filter(|_| ready);
                on.map(|from| Press::Switch { from })
            }
        };
    }

    /// Changes the target or says what to switch the device to.
    fn tap(&mut self, now: Duration) -> Option<bool> {
        match self.press.take()? {
            Press::Switch { from } => {
                self.working = Some(now + WORKING);
                Some(!from)
            }
            Press::Step { to, .. } => {
                self.pending = Some(Pending {
                    target: to,
                    phase: Phase::Settling(now + SETTLED),
                    sent_before: self.pending.is_some_and(|pending| pending.sent_before),
                });
                None
            }
        }
    }

    fn cancel(&mut self) {
        self.press = None;
    }

    /// Drops the wish and the press if they no longer fit the device. A press is
    /// void once the card is no longer as the user has seen it, even if it
    /// changes back.
    fn check(&mut self) {
        if self.on().and(self.confirmed.target).is_none() {
            self.pending = None;
        }
        let (on, target) = (self.on(), self.target());
        self.press.take_if(|press| match press {
            Press::Switch { from } => on != Some(*from),
            Press::Step { from, .. } => target != Some(*from),
        });
    }

    /// Whatever is due by now, possibly a target to be sent.
    fn expire(&mut self, now: Duration) -> Option<f64> {
        self.working.take_if(|until| now >= *until);
        let sent = match self.pending?.phase {
            Phase::Settling(due) if now >= due => self.send_now(now),
            Phase::Sent(until) if now >= until => {
                self.pending = None;
                None
            }
            _ => None,
        };
        self.check();
        sent
    }

    /// Takes a target that is still to be sent, without waiting any longer.
    fn send_now(&mut self, now: Duration) -> Option<f64> {
        let pending = self.pending.as_mut()?;
        if let Phase::Sent(_) = pending.phase {
            return None;
        }
        if is_same(self.confirmed.target, pending.target) && !pending.sent_before {
            self.pending = None;
            return None;
        }
        pending.phase = Phase::Sent(now + CONFIRM);
        pending.sent_before = true;
        Some(pending.target)
    }
}

fn is_same(confirmed: Option<f64>, target: f64) -> bool {
    confirmed.is_some_and(|confirmed| (confirmed - target).abs() < SAME)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Power {
    On,
    Off,
    Working,
    Dimmed,
}

/// What the card shows besides the name.
#[derive(Debug, Clone, PartialEq)]
struct View {
    grey: bool,
    status: String,
    /// The symbol of the status. A power button is one already.
    mark: Option<Mark>,
    current: String,
    target: String,
    /// The target is the user's wish and not confirmed.
    pending: bool,
    minus: bool,
    plus: bool,
    /// `None` if the device cannot be switched.
    power: Option<Power>,
}

impl View {
    fn of(climate: &Climate) -> Self {
        let on = climate.on();
        let degrees = |value: Option<f64>| value.map_or_else(|| UNKNOWN.into(), text::temperature);
        let pending = climate.pending.is_some();
        Self {
            grey: on.is_none(),
            status: match on {
                None if climate.online => fl!("state-unavailable"),
                None => String::new(),
                Some(_) if pending => fl!("climate-setting"),
                Some(true) => fl!("state-on"),
                Some(false) => fl!("state-off"),
            },
            mark: match on {
                None => climate.online.then_some(Mark::Warning),
                Some(_) if pending => Some(Mark::Spinner),
                Some(_) if climate.can_switch => None,
                Some(true) => Some(Mark::On),
                Some(false) => Some(Mark::Off),
            },
            current: degrees(on.and(climate.confirmed.current)),
            target: degrees(climate.target()),
            pending,
            minus: climate.next(false).is_some(),
            plus: climate.next(true).is_some(),
            power: climate.can_switch.then_some(match on {
                None => Power::Dimmed,
                Some(_) if climate.working.is_some() => Power::Working,
                Some(true) => Power::On,
                Some(false) => Power::Off,
            }),
        }
    }
}

pub struct ClimateCard(Rc<Inner>);

struct Inner {
    id: String,
    card: gtk::Box,
    name: gtk::Label,
    badge: Badge,
    status: gtk::Label,
    current: gtk::Label,
    target: gtk::Label,
    power: gtk::Box,
    power_symbol: gtk::Image,
    power_spinner: gtk::Image,
    minus: gtk::Box,
    plus: gtk::Box,
    climate: RefCell<Climate>,
    born: Instant,
    send: Rc<dyn Fn(Command)>,
}

impl ClimateCard {
    pub fn new(touch: &TouchInput, area: &ScrollArea, id: String) -> Self {
        let name = line("name");
        name.set_hexpand(true);
        let status = gtk::Label::builder().css_classes(["status"]).build();
        let badge = Badge::new(MARK_SIZE);
        let heading = gtk::Box::builder().css_classes(["heading"]).build();
        heading.append(&name);
        heading.append(badge.widget());
        heading.append(&status);

        let (power, power_symbol) = button(include_bytes!("../../../data/icons/power.svg"));
        power.add_css_class("power");
        let power_spinner = spinner(SYMBOL_SIZE);
        power_spinner.set_hexpand(true);
        power.append(&power_spinner);
        let current = line("current");
        current.set_hexpand(true);
        let (minus, _) = button(include_bytes!("../../../data/icons/minus.svg"));
        let target = gtk::Label::builder()
            .css_classes(["target"])
            .width_request(TARGET_WIDTH)
            .build();
        let (plus, _) = button(include_bytes!("../../../data/icons/plus.svg"));
        let row = gtk::Box::builder().css_classes(["controls"]).build();
        row.append(&power);
        row.append(&current);
        row.append(&minus);
        row.append(&target);
        row.append(&plus);

        let card = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .css_classes(["home-tile", "climate"])
            .width_request(WIDTH)
            .height_request(layout::CLIMATE)
            .build();
        card.append(&heading);
        card.append(&row);
        let card = Self(Rc::new(Inner {
            id,
            card,
            name,
            badge,
            status,
            current,
            target,
            power,
            power_symbol,
            power_spinner,
            minus,
            plus,
            climate: RefCell::default(),
            born: Instant::now(),
            send: touch.sender(),
        }));

        for (button, widget) in [
            (Button::Power, &card.0.power),
            (Button::Minus, &card.0.minus),
            (Button::Plus, &card.0.plus),
        ] {
            // Weak: the targets belong to the touch input, not to the cards.
            let (weak, area) = (Rc::downgrade(&card.0), area.clone());
            on_press(widget, move || {
                if let Some(inner) = weak.upgrade()
                    && !area.is_coasting()
                {
                    inner.climate.borrow_mut().press(button);
                }
            });
            let weak = Rc::downgrade(&card.0);
            touch.add_target(widget, Kind::Key { hold: false }, move |outcome| {
                weak.upgrade()?.react(outcome).map(Command::Hass)
            });
        }
        card.0.render();
        card
    }
}

impl Slot for ClimateCard {
    fn widget(&self) -> &gtk::Widget {
        self.0.card.upcast_ref()
    }

    fn set_name(&self, name: &str) {
        self.0.name.set_label(name);
    }

    fn show(&self, state: Option<&EntityState>) {
        let mut climate = self.0.climate.borrow_mut();
        climate.set_online(state.is_some());
        if let Some(state) = state {
            climate.update(state);
        }
        drop(climate);
        self.0.render();
    }
}

impl Inner {
    fn react(self: Rc<Self>, outcome: Outcome) -> Option<HassCmd> {
        if outcome != Outcome::Tap {
            self.climate.borrow_mut().cancel();
            return None;
        }
        let now = self.born.elapsed();
        let switch_to = self.climate.borrow_mut().tap(now);
        if switch_to.is_some() {
            // First the target: afterwards it might switch the device on again.
            let target = self.climate.borrow_mut().send_now(now);
            self.send_target(target);
            self.expire_after(WORKING);
        } else {
            self.expire_after(SETTLED);
        }
        self.render();
        switch_to.map(|on| HassCmd::SwitchClimate(self.id.clone(), on))
    }

    fn send_target(self: &Rc<Self>, target: Option<f64>) {
        if let Some(target) = target {
            let command = HassCmd::SetTarget(self.id.clone(), target);
            (self.send)(Command::Hass(command));
            self.expire_after(CONFIRM);
        }
    }

    fn expire_after(self: &Rc<Self>, delay: Duration) {
        let weak = Rc::downgrade(self);
        later(delay, move || {
            if let Some(inner) = Weak::upgrade(&weak) {
                let target = inner.climate.borrow_mut().expire(inner.born.elapsed());
                inner.send_target(target);
                inner.render();
            }
        });
    }

    fn render(&self) {
        let view = View::of(&self.climate.borrow());
        set_class(&self.card, "grey", view.grey);
        set_class(&self.card, "pending", view.pending);
        self.badge.show(view.mark);
        self.status.set_label(&view.status);
        self.current.set_label(&view.current);
        self.target.set_label(&view.target);
        set_class(&self.minus, "disabled", !view.minus);
        set_class(&self.plus, "disabled", !view.plus);
        self.power.set_visible(view.power.is_some());
        set_class(&self.power, "on", view.power == Some(Power::On));
        set_class(&self.power, "disabled", view.power == Some(Power::Dimmed));
        let working = view.power == Some(Power::Working);
        self.power_symbol.set_visible(!working);
        self.power_spinner.set_visible(working);
    }
}

fn button(symbol: &'static [u8]) -> (gtk::Box, gtk::Image) {
    let image = gtk::Image::builder()
        .pixel_size(SYMBOL_SIZE)
        .hexpand(true)
        .build();
    image.set_paintable(Some(&svg(symbol)));
    let button = gtk::Box::builder()
        .css_classes(["home-button"])
        .width_request(BUTTON_SIZE)
        .height_request(BUTTON_SIZE)
        .hexpand(false)
        .build();
    button.append(&image);
    (button, image)
}

/// Whether a state is grey, all its texts and how many buttons react.
#[cfg(test)]
pub fn try_out(state: &EntityState, online: bool) -> (bool, String, usize) {
    let mut climate = Climate::default();
    climate.set_online(online);
    climate.update(state);
    let view = View::of(&climate);
    let mut reactions = 0;
    for button in [Button::Power, Button::Minus, Button::Plus] {
        climate.press(button);
        let switches = climate.tap(Duration::ZERO).is_some();
        let sends = climate.expire(Duration::from_secs(1)).is_some();
        reactions += usize::from(switches || sends);
    }
    let text = format!("{}/{}/{}", view.status, view.current, view.target);
    (view.grey, text, reactions)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::{Language, speak};

    fn at(ms: u64) -> Duration {
        Duration::from_millis(ms)
    }

    fn state(on: Option<bool>, target: Option<f64>) -> EntityState {
        EntityState::Climate {
            id: "climate.a".into(),
            name: "A".into(),
            current: on.map(|_| 19.46),
            target,
            step: 0.5,
            min: 5.0,
            max: 30.0,
            on,
            can_switch: on.is_some(),
        }
    }

    fn heating(target: f64) -> EntityState {
        state(Some(true), Some(target))
    }

    fn climate(state: EntityState) -> Climate {
        let mut climate = Climate::default();
        climate.set_online(true);
        climate.update(&state);
        climate
    }

    fn tap(climate: &mut Climate, button: Button, ms: u64) -> Option<bool> {
        climate.press(button);
        climate.tap(at(ms))
    }

    fn view(climate: &Climate) -> View {
        let mut view = View::of(climate);
        view.current = view.current.replace('\u{202f}', " ");
        view.target = view.target.replace('\u{202f}', " ");
        view
    }

    #[test]
    fn a_heating_device() {
        let _german = speak(Language::De);
        let climate = climate(heating(21.0));
        let expected = View {
            grey: false,
            status: "An".into(),
            mark: None,
            current: "19,5 °C".into(),
            target: "21,0 °C".into(),
            pending: false,
            minus: true,
            plus: true,
            power: Some(Power::On),
        };
        assert_eq!(view(&climate), expected);
    }

    #[test]
    fn a_device_out_of_reach_keeps_its_form_but_no_values() {
        let _german = speak(Language::De);
        let grey = |status: &str, power| View {
            grey: true,
            status: status.into(),
            mark: (!status.is_empty()).then_some(Mark::Warning),
            current: "–".into(),
            target: "–".into(),
            pending: false,
            minus: false,
            plus: false,
            power,
        };
        let mut climate = climate(state(None, None));
        assert_eq!(view(&climate), grey("Nicht erreichbar", None));
        climate.update(&heating(21.0));
        climate.update(&state(None, None));
        let power = Some(Power::Dimmed);
        assert_eq!(view(&climate), grey("Nicht erreichbar", power));
        climate.set_online(false);
        assert_eq!(view(&climate), grey("", power));
        // Reported again, but the link is not complete yet.
        climate.update(&heating(21.0));
        assert_eq!(view(&climate), grey("", power));
        climate.set_online(true);
        assert_eq!(view(&climate).target, "21,0 °C");
    }

    #[test]
    fn a_device_without_a_target_has_dimmed_buttons() {
        let _german = speak(Language::De);
        let mut climate = climate(state(Some(false), None));
        let shown = view(&climate);
        assert_eq!((shown.grey, shown.status.as_str()), (false, "Aus"));
        assert_eq!(
            (shown.target.as_str(), shown.power),
            ("–", Some(Power::Off))
        );
        assert_eq!((shown.minus, shown.plus), (false, false));
        tap(&mut climate, Button::Plus, 0);
        assert_eq!(climate.expire(at(5000)), None);
        assert_eq!(view(&climate), shown);
    }

    #[test]
    fn the_limits_dim_their_button() {
        let _german = speak(Language::De);
        for (target, minus, plus) in [(5.0, false, true), (30.0, true, false), (5.5, true, true)] {
            let mut climate = climate(heating(target));
            let shown = view(&climate);
            assert_eq!((shown.minus, shown.plus), (minus, plus), "{target}");
            for (button, works) in [(Button::Minus, minus), (Button::Plus, plus)] {
                climate.press(button);
                climate.tap(at(0));
                assert_eq!(climate.pending.take().is_some(), works);
            }
        }
        // Also when the user gets there.
        let mut climate = climate(heating(29.5));
        tap(&mut climate, Button::Plus, 0);
        let shown = view(&climate);
        assert_eq!((shown.target.as_str(), shown.plus), ("30,0 °C", false));
    }

    #[test]
    fn several_taps_become_one_target() {
        let _german = speak(Language::De);
        let mut climate = climate(heating(21.0));
        for (ms, target) in [(0, "21,5 °C"), (400, "22,0 °C"), (900, "22,5 °C")] {
            assert_eq!(climate.expire(at(ms)), None);
            assert_eq!(tap(&mut climate, Button::Plus, ms), None);
            let view = view(&climate);
            assert_eq!((view.target.as_str(), view.pending), (target, true));
            assert_eq!(view.status, "Wird gesetzt …");
            assert_eq!(view.mark, Some(Mark::Spinner));
        }
        assert_eq!(climate.expire(at(1499)), None);
        assert_eq!(climate.expire(at(1500)), Some(22.5));
        assert_eq!(climate.expire(at(1501)), None, "once");
        assert!(view(&climate).pending);
        climate.update(&heating(22.5));
        assert!(!view(&climate).pending);
    }

    #[test]
    fn without_a_confirmation_the_old_target_comes_back() {
        let _german = speak(Language::De);
        let mut climate = climate(heating(21.0));
        tap(&mut climate, Button::Minus, 0);
        assert_eq!(climate.expire(at(600)), Some(20.5));
        climate.expire(at(3599));
        assert_eq!(view(&climate).target, "20,5 °C");
        climate.expire(at(3600));
        let view = view(&climate);
        assert_eq!((view.target.as_str(), view.pending), ("21,0 °C", false));
    }

    #[test]
    fn the_wish_of_the_user_wins_over_changes_from_elsewhere() {
        let _german = speak(Language::De);
        let mut climate = climate(heating(21.0));
        tap(&mut climate, Button::Plus, 0);
        climate.update(&heating(18.0));
        assert_eq!(view(&climate).target, "21,5 °C");
        assert_eq!(climate.expire(at(600)), Some(21.5));
        climate.update(&heating(17.0));
        assert_eq!(view(&climate).target, "21,5 °C");
        climate.expire(at(3600));
        assert_eq!(view(&climate).target, "17,0 °C");
    }

    #[test]
    fn a_tap_after_sending_starts_over() {
        let _german = speak(Language::De);
        let mut climate = climate(heating(21.0));
        tap(&mut climate, Button::Plus, 0);
        assert_eq!(climate.expire(at(600)), Some(21.5));
        tap(&mut climate, Button::Plus, 700);
        // The confirmation of the first one does not end the second.
        climate.update(&heating(21.5));
        assert_eq!(view(&climate).target, "22,0 °C");
        assert_eq!(climate.expire(at(1300)), Some(22.0));
        climate.update(&heating(22.0));
        assert!(!view(&climate).pending);
    }

    #[test]
    fn there_and_back_sends_nothing_unless_something_is_on_its_way() {
        let mut climate = climate(heating(21.0));
        tap(&mut climate, Button::Plus, 0);
        tap(&mut climate, Button::Minus, 100);
        assert_eq!(climate.expire(at(700)), None);
        assert!(!view(&climate).pending);

        tap(&mut climate, Button::Plus, 1000);
        assert_eq!(climate.expire(at(1600)), Some(21.5));
        // Not confirmed yet, so 21 has to be asked for, even if other news still
        // come with the old target.
        tap(&mut climate, Button::Minus, 1700);
        let mut warmer = heating(21.0);
        if let EntityState::Climate { current, .. } = &mut warmer {
            *current = Some(20.0);
        }
        climate.update(&warmer);
        assert_eq!(climate.expire(at(2300)), Some(21.0));
    }

    #[test]
    fn a_tap_counts_from_the_target_that_was_seen() {
        let _german = speak(Language::De);
        let mut climate = climate(heating(21.0));
        climate.press(Button::Plus);
        climate.update(&heating(18.0));
        climate.update(&heating(21.0));
        climate.tap(at(0));
        assert!(!view(&climate).pending);

        // The wait for a confirmation ends below the finger.
        tap(&mut climate, Button::Plus, 0);
        climate.expire(at(600));
        climate.press(Button::Plus);
        climate.expire(at(3600));
        climate.tap(at(3601));
        assert_eq!(view(&climate).target, "21,0 °C");
        assert!(!view(&climate).pending);
    }

    #[test]
    fn a_moved_finger_changes_nothing() {
        let mut climate = climate(heating(21.0));
        for button in [Button::Minus, Button::Plus, Button::Power] {
            climate.press(button);
            climate.cancel();
            assert_eq!(climate.tap(at(0)), None);
        }
        assert!(!view(&climate).pending);
    }

    #[test]
    fn the_power_button_switches_from_what_was_seen() {
        let _german = speak(Language::De);
        for on in [true, false] {
            let mut climate = climate(state(Some(on), Some(21.0)));
            assert_eq!(tap(&mut climate, Button::Power, 0), Some(!on));
            let shown = view(&climate);
            assert_eq!(shown.power, Some(Power::Working));
            assert_eq!(shown.status, if on { "An" } else { "Aus" });
            // Nothing more until this is settled.
            assert_eq!(tap(&mut climate, Button::Power, 10), None);
            climate.update(&state(Some(!on), Some(21.0)));
            let power = if on { Power::Off } else { Power::On };
            assert_eq!(view(&climate).power, Some(power));

            climate.press(Button::Power);
            climate.update(&state(Some(on), Some(21.0)));
            climate.update(&state(Some(!on), Some(21.0)));
            assert_eq!(climate.tap(at(20)), None);
        }
    }

    #[test]
    fn the_power_button_waits_two_seconds_or_until_a_refusal() {
        let mut climate = climate(heating(21.0));
        tap(&mut climate, Button::Power, 0);
        climate.update(&heating(20.0));
        climate.expire(at(1999));
        assert_eq!(view(&climate).power, Some(Power::Working));
        climate.expire(at(2000));
        assert_eq!(view(&climate).power, Some(Power::On));

        tap(&mut climate, Button::Power, 3000);
        climate.update(&heating(20.0));
        assert_eq!(view(&climate).power, Some(Power::On));
    }

    #[test]
    fn a_device_that_cannot_be_switched_has_no_power_button() {
        let _german = speak(Language::De);
        let mut fixed = heating(21.0);
        if let EntityState::Climate { can_switch, .. } = &mut fixed {
            *can_switch = false;
        }
        let mut climate = climate(fixed.clone());
        let shown = view(&climate);
        assert_eq!((shown.power, shown.status.as_str()), (None, "An"));
        assert_eq!(shown.mark, Some(Mark::On));
        assert_eq!(tap(&mut climate, Button::Power, 0), None);
        if let EntityState::Climate { on, .. } = &mut fixed {
            *on = Some(false);
        }
        climate.update(&fixed);
        let shown = view(&climate);
        assert_eq!(
            (shown.status.as_str(), shown.mark),
            ("Aus", Some(Mark::Off))
        );
    }

    /// Otherwise a target set just before could switch the device on again.
    #[test]
    fn a_waiting_target_can_be_sent_at_once() {
        let mut climate = climate(heating(21.0));
        assert_eq!(climate.send_now(at(0)), None);
        tap(&mut climate, Button::Plus, 0);
        assert_eq!(climate.send_now(at(100)), Some(21.5));
        assert_eq!(climate.send_now(at(110)), None);
        assert_eq!(climate.expire(at(700)), None);
        assert!(view(&climate).pending);
        climate.expire(at(3100));
        assert!(!view(&climate).pending);
    }

    #[test]
    fn nothing_is_sent_once_the_device_is_lost() {
        let _german = speak(Language::De);
        for lose in [
            |climate: &mut Climate| climate.set_online(false),
            |climate: &mut Climate| climate.update(&state(None, None)),
            |climate: &mut Climate| climate.update(&state(Some(false), None)),
        ] {
            let mut climate = climate(heating(21.0));
            tap(&mut climate, Button::Plus, 0);
            climate.press(Button::Plus);
            lose(&mut climate);
            assert!(!view(&climate).pending);
            climate.set_online(true);
            climate.update(&heating(21.0));
            assert_eq!(climate.tap(at(10)), None);
            assert_eq!(climate.expire(at(5000)), None);
            assert_eq!(view(&climate).target, "21,0 °C");
        }
    }
}
