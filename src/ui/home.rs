//! The right zone: climate devices, lights and sensors of Home Assistant.

mod climate;
mod fill;
mod known;
pub(crate) mod layout;
mod light;
mod mark;
mod scroll;
mod sensor;
mod text;

use std::cell::RefCell;
use std::time::Duration;

use gtk::glib;
use gtk::pango::EllipsizeMode;
use gtk::prelude::*;

use self::climate::ClimateCard;
use self::known::{Known, identity};
use self::light::LightTile;
use self::mark::{Badge, Mark};
use self::scroll::ScrollArea;
use self::sensor::SensorTile;
use super::touch::TouchInput;
use super::{GAP, SIDE as WIDTH, clear, svg};
use crate::config::Home;
use crate::fl;
use crate::hass::{self, EntityState, Kind};
use crate::state::Link;

const HINT_SIZE: i32 = 56;
const MARK_SIZE: i32 = 18;

/// What the zone contains.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Content {
    /// A sentence and the command that helps as well as the settings.
    Hint(String, String),
    Tiles,
}

impl Content {
    fn of(home: Option<&Home>) -> Self {
        match home {
            None => Self::Hint(fl!("home-set-up"), fl!("or-setup-home-assistant")),
            Some(home) if hass::entities(home).is_empty() => {
                Self::Hint(fl!("home-no-devices"), fl!("or-ha-list"))
            }
            Some(_) => Self::Tiles,
        }
    }
}

/// A symbol, a line, and perhaps the command that helps as well.
type Reason = (Mark, String, Option<String>);

/// Why all tiles are grey.
fn reason(link: Link, home: &Home) -> Option<Reason> {
    let login = || {
        let command = fl!("or-setup-home-assistant");
        (Mark::Warning, fl!("home-sign-in"), Some(command))
    };
    match link {
        Link::Online => None,
        // There is nothing to connect to before the setup.
        _ if home.url.is_none() => Some(login()),
        Link::Connecting => Some((Mark::Spinner, fl!("home-connecting"), None)),
        Link::Offline => Some((Mark::Warning, fl!("home-unavailable"), None)),
        Link::NeedsLogin => Some(login()),
    }
}

/// A tile for one entity.
trait Slot {
    fn widget(&self) -> &gtk::Widget;
    fn set_name(&self, name: &str);
    /// `None` while nothing is known about the entity.
    fn show(&self, state: Option<&EntityState>);
}

struct Entry {
    kind: Kind,
    id: String,
    tile: Box<dyn Slot>,
}

impl Entry {
    fn show(&self, known: &Known) {
        self.tile.set_name(known.name(self.kind, &self.id));
        self.tile.show(known.state(self.kind, &self.id));
    }
}

pub struct HomeZone {
    root: gtk::Box,
    reason: gtk::Box,
    reason_badge: Badge,
    reason_text: gtk::Label,
    reason_command: gtk::Label,
    area: ScrollArea,
    list: gtk::Box,
    hint: gtk::Box,
    hint_text: gtk::Label,
    hint_command: gtk::Label,
    touch: TouchInput,
    known: RefCell<Known>,
    entries: RefCell<Vec<Entry>>,
}

impl HomeZone {
    pub fn new(touch: TouchInput) -> Self {
        let reason_badge = Badge::new(MARK_SIZE);
        let reason_text = line("text");
        let reason = gtk::Box::builder()
            .css_classes(["reason"])
            .visible(false)
            .build();
        reason.append(reason_badge.widget());
        let reason_command = line("command");
        let reason_lines = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .valign(gtk::Align::Center)
            .build();
        reason_lines.append(&reason_text);
        reason_lines.append(&reason_command);
        reason.append(&reason_lines);
        let list = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(GAP)
            .build();
        let area = ScrollArea::new(&touch, &list);

        let symbol = gtk::Image::builder().pixel_size(HINT_SIZE).build();
        symbol.set_paintable(Some(&svg(include_bytes!("../../data/icons/house.svg"))));
        let hint_text = gtk::Label::builder().css_classes(["text"]).build();
        let hint_command = gtk::Label::builder().css_classes(["command"]).build();
        let hint = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .css_classes(["home-hint"])
            .valign(gtk::Align::Center)
            .vexpand(true)
            .visible(false)
            .build();
        hint.append(&symbol);
        hint.append(&hint_text);
        let advice = gtk::Label::builder()
            .label(fl!("open-settings"))
            .css_classes(["advice"])
            .build();
        hint.append(&advice);
        hint.append(&hint_command);

        let root = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(GAP)
            .vexpand(true)
            .build();
        root.append(&reason);
        root.append(area.widget());
        root.append(&hint);
        Self {
            root,
            reason,
            reason_badge,
            reason_text,
            reason_command,
            area,
            list,
            hint,
            hint_text,
            hint_command,
            touch,
            known: RefCell::new(Known::new()),
            entries: RefCell::default(),
        }
    }

    pub fn widget(&self) -> &gtk::Box {
        &self.root
    }

    /// Builds the zone anew if `[home]` has changed. The new tiles begin with
    /// what has been reported already, as nothing is reported twice.
    pub fn configure(&self, home: Option<Home>) {
        if !self.known.borrow_mut().configure(home) {
            return;
        }
        // The finger may be on a tile that is about to disappear.
        self.touch.cancel();
        clear(&self.list);
        self.area.reset();
        let known = self.known.borrow();
        let Some(home) = known.home() else {
            return;
        };
        let entries = home.as_ref().map(|home| self.build(home));
        self.entries.replace(entries.unwrap_or_default());
        if let Content::Hint(text, command) = Content::of(home.as_ref()) {
            self.hint_text.set_label(&text);
            self.hint_command.set_label(&command);
        }
        self.render(&known);
    }

    fn build(&self, home: &Home) -> Vec<Entry> {
        let entities = hass::entities(home);
        let kinds: Vec<Kind> = entities.iter().map(|(kind, _)| *kind).collect();
        let mut entries = Vec::new();
        for row in layout::rows(&kinds) {
            let is_shared = kinds[row.start] == Kind::Sensor;
            let line = is_shared.then(|| gtk::Box::builder().spacing(GAP).build());
            for (kind, id) in entities[row].iter().cloned() {
                let (touch, area) = (&self.touch, &self.area);
                let tile: Box<dyn Slot> = match kind {
                    Kind::Climate => Box::new(ClimateCard::new(touch, area, id.clone())),
                    Kind::Light => Box::new(LightTile::new(touch, area, id.clone())),
                    Kind::Sensor => Box::new(SensorTile::new()),
                };
                line.as_ref().unwrap_or(&self.list).append(tile.widget());
                entries.push(Entry { kind, id, tile });
            }
            if let Some(line) = line {
                self.list.append(&line);
            }
        }
        entries
    }

    pub fn show_link(&self, link: Link) {
        self.known.borrow_mut().report_link(link);
        self.render(&self.known.borrow());
    }

    pub fn show(&self, state: &EntityState) {
        self.known.borrow_mut().report(state);
        let known = self.known.borrow();
        let (kind, id, _) = identity(state);
        let entries = self.entries.borrow();
        if let Some(entry) = entries.iter().find(|e| e.kind == kind && e.id == id) {
            entry.show(&known);
        }
    }

    /// Everything, after a change of the link or the configuration.
    fn render(&self, known: &Known) {
        for entry in &*self.entries.borrow() {
            entry.show(known);
        }
        // Stays empty until there is a valid configuration.
        let Some(home) = known.home() else {
            return;
        };
        let tiles = Content::of(home.as_ref()) == Content::Tiles;
        self.area.widget().set_visible(tiles);
        self.hint.set_visible(!tiles);
        let reason = home
            .as_ref()
            .filter(|_| tiles)
            .and_then(|home| reason(known.link(), home));
        self.reason.set_visible(reason.is_some());
        let (mark, text, command) = match reason {
            Some((mark, text, command)) => (Some(mark), text, command),
            None => (None, String::new(), None),
        };
        self.reason_badge.show(mark);
        self.reason_text.set_label(&text);
        self.reason_command.set_visible(command.is_some());
        self.reason_command.set_label(&command.unwrap_or_default());
    }
}

/// Runs once the time has passed.
fn later(delay: Duration, then: impl FnOnce() + 'static) {
    // A millisecond more, as timers count in whole ones.
    glib::timeout_add_local_once(delay + Duration::from_millis(1), then);
}

/// A label that is cut off instead of asking for more room.
fn line(class: &str) -> gtk::Label {
    gtk::Label::builder()
        .css_classes([class])
        .ellipsize(EllipsizeMode::End)
        .single_line_mode(true)
        .max_width_chars(1)
        .hexpand(true)
        .xalign(0.0)
        .build()
}

fn spinner(size: i32) -> gtk::Image {
    let spinner = gtk::Image::builder()
        .css_classes(["spinner"])
        .pixel_size(size)
        .visible(false)
        .build();
    spinner.set_paintable(Some(&svg(include_bytes!("../../data/icons/spinner.svg"))));
    spinner
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;
    use crate::i18n::{Language, speak};

    fn home(url: Option<&str>, lights: &[&str]) -> Home {
        Home {
            url: url.map(str::to_owned),
            entities: lights.iter().map(|id| id.to_string()).collect(),
            names: HashMap::new(),
        }
    }

    fn try_out(state: &EntityState, online: bool) -> (bool, String, usize) {
        match state {
            EntityState::Climate { .. } => climate::try_out(state, online),
            EntityState::Light { .. } => light::try_out(state, online),
            EntityState::Sensor { .. } => sensor::try_out(state, online),
        }
    }

    /// Every variant, once with all its values and once without any.
    fn variants() -> [(EntityState, EntityState); 3] {
        let climate = |known: bool| EntityState::Climate {
            id: "climate.a".into(),
            name: "A".into(),
            current: known.then_some(19.0),
            target: known.then_some(21.0),
            step: 0.5,
            min: 7.0,
            max: 35.0,
            on: known.then_some(true),
            can_switch: true,
        };
        let light = |known: bool| EntityState::Light {
            id: "light.a".into(),
            name: "A".into(),
            on: known.then_some(true),
            brightness: known.then_some(40),
            dimmable: true,
        };
        let sensor = |known: bool| EntityState::Sensor {
            id: "sensor.a".into(),
            name: "A".into(),
            value: known.then(|| "3".into()),
            unit: known.then(|| "W".into()),
        };
        [
            (climate(true), climate(false)),
            (light(true), light(false)),
            (sensor(true), sensor(false)),
        ]
    }

    #[test]
    fn whatever_is_unknown_is_grey_and_does_not_react() {
        let _german = speak(Language::De);
        let texts = [
            "Nicht erreichbar/–/–",
            "Nicht erreichbar",
            "Nicht erreichbar",
        ];
        let offline = ["/–/–", "–", "–"];
        for (index, (known, unknown)) in variants().into_iter().enumerate() {
            let reactions = [3, 2, 0][index];
            let (grey, _, reacted) = try_out(&known, true);
            assert_eq!((grey, reacted), (false, reactions), "{known:?}");
            assert_eq!(try_out(&unknown, true), (true, texts[index].into(), 0));
            for state in [known, unknown] {
                assert_eq!(try_out(&state, false), (true, offline[index].into(), 0));
            }
        }
    }

    #[test]
    fn without_devices_the_zone_says_what_to_do() {
        let _german = speak(Language::De);
        let hint = |text: &str, command: &str| Content::Hint(text.into(), command.into());
        let command = "oder: ledgedeck setup home-assistant";
        let setup = hint("Home Assistant einrichten", command);
        assert_eq!(Content::of(None), setup);
        let choose = hint("Keine Geräte ausgewählt", "oder: ledgedeck ha list");
        assert_eq!(Content::of(Some(&home(None, &[]))), choose);
        assert_eq!(Content::of(Some(&home(Some("http://ha"), &[]))), choose);
        let chosen = home(Some("http://ha"), &["light.a"]);
        assert_eq!(Content::of(Some(&chosen)), Content::Tiles);
    }

    #[test]
    fn one_line_names_the_reason_for_grey_tiles() {
        let _german = speak(Language::De);
        let line = |mark, text: &str| Some((mark, text.to_owned(), None));
        let login = Some((
            Mark::Warning,
            "Neu anmelden: Einstellungen öffnen".to_owned(),
            Some("oder: ledgedeck setup home-assistant".to_owned()),
        ));
        let connected = home(Some("http://ha"), &["light.a"]);
        for (link, text) in [
            (Link::Online, None),
            (
                Link::Connecting,
                line(Mark::Spinner, "Verbinde mit Home Assistant …"),
            ),
            (
                Link::Offline,
                line(Mark::Warning, "Home Assistant nicht erreichbar"),
            ),
            (Link::NeedsLogin, login.clone()),
        ] {
            assert_eq!(reason(link, &connected), text);
            // The integration stays offline until there is an address.
            let without = reason(link, &home(None, &["light.a"]));
            let login = login.clone();
            assert_eq!(without, login.filter(|_| link != Link::Online));
        }
    }
}
