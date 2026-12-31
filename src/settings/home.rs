//! The area "Home Assistant": which devices the deck shows, in which order and
//! under which names.
//!
//! [`rules`] and [`devices`] decide, [`chosen`] and [`available`] only show the
//! result and tell what the user wants. This file is between them. It asks Home
//! Assistant only for its lists: nothing here switches anything or shows a state.

mod available;
mod chosen;
mod devices;
mod rules;
pub mod source;

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use adw::prelude::*;
use gtk::{gdk, glib};
use libadwaita as adw;

use self::available::Available;
use self::chosen::Chosen;
use self::devices::{Devices, describe};
use self::source::{Asked, Fetch, LIMIT, Problem};
use super::area::{Access, Area};
use super::title::Title;
use crate::config::Config;
use crate::fl;
use crate::hass::Kind;
use crate::hass::list::List;
use crate::secrets::Keyring;
use crate::ui::svg;

pub fn build(access: Access) -> Rc<dyn Area> {
    HomeArea::new(access)
}

struct HomeArea {
    root: gtk::Box,
    access: Access,
    chosen: Rc<Chosen>,
    available: Rc<Available>,
    /// `None` until Home Assistant has told them.
    devices: RefCell<Option<Rc<Devices>>>,
    /// The question that is being answered.
    fetch: RefCell<Option<Fetch>>,
    /// Counts the questions, so that an old answer is not taken for a new one.
    asked: Cell<u64>,
    addresses: RefCell<Asked>,
    /// What was shown last, to see what has changed since.
    shown: RefCell<Option<Config>>,
    /// The next change is one of this area, which knows what to show.
    is_own: Cell<bool>,
    this: Weak<Self>,
}

impl Area for HomeArea {
    fn widget(&self) -> gtk::Widget {
        self.root.clone().upcast()
    }

    fn refresh(&self, config: &Config) {
        let old = self.shown.replace(Some(config.clone()));
        self.show(config);
        self.ask_if_new();
        if self.is_own.get() {
            return;
        }
        // Such as after undo.
        let entities = |config: &Config| config.home.as_ref().map(|home| home.entities.clone());
        let old = old.as_ref().and_then(entities);
        let new = entities(config).unwrap_or_default();
        if let Some(id) = old.and_then(|old| rules::changed(&old, &new).map(str::to_owned)) {
            self.chosen.reveal(&id, true);
        }
    }
}

impl HomeArea {
    fn new(access: Access) -> Rc<Self> {
        let area = Rc::new_cyclic(|this: &Weak<Self>| {
            let handle = this.clone();
            let chosen = Chosen::new(&access, move |event| {
                if let Some(area) = handle.upgrade() {
                    area.on_chosen(event);
                }
            });
            let handle = this.clone();
            let available = Available::new(move |event| {
                if let Some(area) = handle.upgrade() {
                    area.on_available(event);
                }
            });
            let root = gtk::Box::builder()
                .css_classes(["home-devices"])
                .homogeneous(true)
                .build();
            root.append(chosen.widget());
            root.append(available.widget());
            Self {
                root,
                access,
                chosen,
                available,
                devices: RefCell::default(),
                fetch: RefCell::default(),
                asked: Cell::default(),
                addresses: RefCell::default(),
                shown: RefCell::default(),
                is_own: Cell::default(),
                this: this.clone(),
            }
        });
        let this = area.this.clone();
        area.root.connect_map(move |_| {
            if let Some(area) = this.upgrade() {
                area.ask_if_new();
            }
        });
        let this = area.this.clone();
        area.access.listen_for_home_login(move |address| {
            if let Some(area) = this.upgrade() {
                let shown = area.shown.borrow().as_ref().and_then(address_in);
                area.addresses.borrow_mut().log_in(address, shown);
                area.ask_if_new();
            }
        });
        let this = area.this.clone();
        // Only when the window closes.
        area.root.connect_unrealize(move |_| {
            if let Some(area) = this.upgrade() {
                area.fetch.take();
            }
        });
        area
    }

    fn devices(&self) -> Option<Rc<Devices>> {
        self.devices.borrow().clone()
    }

    fn show(&self, config: &Config) {
        let home = config.home.as_ref();
        self.chosen.show(home, self.devices().as_deref());
        self.available.show_home(home);
        if self.fetch.borrow().is_some() {
            self.available.show_loading(self.devices().is_some());
        }
    }

    /// Asks once the area is open, and again if there is another address.
    fn ask_if_new(&self) {
        let shown = self.shown.borrow();
        let Some(config) = shown.as_ref().filter(|_| self.root.is_mapped()) else {
            return;
        };
        let is_due = self.addresses.borrow_mut().is_due(&address_in(config));
        if is_due {
            // These are the devices of another one.
            self.devices.take();
            self.chosen.show(config.home.as_ref(), None);
            drop(shown);
            self.ask();
        }
    }

    fn ask(&self) {
        let home = self.access.config().home.unwrap_or_default();
        self.addresses.borrow_mut().ask(home.url.clone());
        let number = self.asked.get() + 1;
        self.asked.set(number);
        if home.url.is_none() {
            self.fetch.take();
            self.available.show_problem(&Problem::NotSetUp, false);
            return;
        }
        // Nobody expects to be asked for a password for looking at this area.
        let (fetch, answer) = match source::fetch(Keyring::unattended(), home, LIMIT) {
            Ok(fetch) => fetch,
            Err(error) => {
                let error = error.to_string();
                let problem = Problem::Other(fl!("devices-not-requested", error = error));
                self.available.show_problem(&problem, true);
                return;
            }
        };
        self.fetch.replace(Some(fetch));
        self.available.show_loading(self.devices().is_some());
        let this = self.this.clone();
        glib::spawn_future_local(async move {
            // None if somebody else is asked by now, or the window is closed.
            let answer = answer.await;
            if let (Some(area), Ok(answer)) = (this.upgrade(), answer)
                && area.asked.get() == number
            {
                area.fetch.take();
                area.take_answer(answer);
            }
        });
    }

    fn take_answer(&self, answer: Result<List, Problem>) {
        match answer {
            Ok(list) => {
                let devices = Rc::new(Devices::new(list));
                self.devices.replace(Some(devices.clone()));
                self.available.show_devices(devices);
                self.show(&self.access.config());
            }
            // The names that are known already stay.
            Err(problem) => self.available.show_problem(&problem, true),
        }
    }

    fn on_available(&self, event: available::Event) {
        match event {
            available::Event::Add(id) => {
                let title = Title::DeviceAdded(self.name(&id));
                if self
                    .change(title, |config| rules::add(config, &id))
                    .is_some()
                {
                    self.chosen.reveal(&id, true);
                }
            }
            available::Event::Show(id) => self.chosen.reveal(&id, true),
            available::Event::Reload => self.ask(),
        }
    }

    fn on_chosen(&self, event: chosen::Event) {
        match event {
            chosen::Event::Move(id, way) => {
                let config = self.access.config();
                let entities = config.home.map(|home| home.entities).unwrap_or_default();
                let from = entities.iter().position(|other| *other == id);
                if let Some(to) = from.and_then(|from| way.landing(from, entities.len())) {
                    self.move_to(&id, to);
                }
            }
            chosen::Event::Drop(id, gap) => {
                let config = self.access.config();
                let entities = config.home.map(|home| home.entities).unwrap_or_default();
                let from = entities.iter().position(|other| *other == id);
                if let Some(to) = gap.landing(from).filter(|_| from.is_some()) {
                    self.move_to(&id, to);
                }
            }
            chosen::Event::Remove(id) => {
                let title = Title::DeviceRemoved(self.name(&id));
                let text = title.text();
                if let Some(index) = self.change(title, |config| rules::remove(config, &id)) {
                    if !self.chosen.focus(index) {
                        self.available.focus();
                    }
                    self.access.toast_undo(&text);
                }
            }
        }
    }

    fn move_to(&self, id: &str, to: usize) {
        let title = Title::DeviceMoved(self.name(id));
        let rule = |config: &mut Config| rules::move_to(config, id, to);
        if self.change(title, rule).is_some() {
            self.chosen.reveal(id, false);
        }
    }

    /// Changes the configuration by one of the rules. If that is not possible,
    /// the user is told why.
    fn change<T>(
        &self,
        title: Title,
        rule: impl FnOnce(&mut Config) -> Result<T, String>,
    ) -> Option<T> {
        let mut config = self.access.config();
        let result = match rule(&mut config) {
            Ok(result) => result,
            Err(reason) => {
                self.access.toast(&reason);
                return None;
            }
        };
        self.is_own.set(true);
        let is_done = self.access.change(title, |old| *old = config);
        self.is_own.set(false);
        is_done.then_some(result)
    }

    /// What the user calls a device, for the title of a step.
    fn name(&self, id: &str) -> String {
        let home = self.access.config().home.unwrap_or_default();
        let own = home.names.get(id).cloned();
        own.unwrap_or_else(|| describe(self.devices().as_deref(), &home, id).name)
    }
}

fn address_in(config: &Config) -> Option<String> {
    config.home.as_ref()?.url.clone()
}

/// The symbol of a kind, in the colour of the text around it.
fn kind_symbol(kind: Kind) -> gtk::Image {
    thread_local! {
        static SYMBOLS: [gdk::Paintable; 3] = [
            &include_bytes!("../../data/icons/lamp-on.svg")[..],
            include_bytes!("../../data/icons/thermostat.svg"),
            include_bytes!("../../data/icons/sensor.svg"),
        ]
        .map(|data| svg(data).upcast());
    }
    let index = match kind {
        Kind::Light => 0,
        Kind::Climate => 1,
        Kind::Sensor => 2,
    };
    let symbol = gtk::Image::builder().css_classes(["kind"]).build();
    SYMBOLS.with(|symbols| symbol.set_paintable(Some(&symbols[index])));
    symbol
}
