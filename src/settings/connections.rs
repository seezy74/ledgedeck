//! The area "Connections": how the deck stands with Discord and Home Assistant,
//! signing in to them, and what helps if the deck itself is the problem.
//!
//! The state comes from the running deck, see [`deck`]. Signing in is the same
//! as in the terminal: [`attempt`] runs it, [`dialog`] shows it. Nothing here
//! switches anything in Discord or Home Assistant.

pub mod attempt;
mod cards;
pub mod deck;
mod dialog;
mod form;
mod log;
mod programs;
mod prose;

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::sync::{Arc, OnceLock};

use adw::prelude::*;
use gtk::glib;
use libadwaita as adw;

use self::attempt::Attempt;
use self::cards::{Card, Mark, Service, card, deck_button};
use self::deck::{Deck, Watch};
use self::dialog::{End, Login};
use self::programs::{Programs, Restart};
use super::area::{Access, Area};
use crate::config::Config;
use crate::discord::auth::TokenEndpoint;
use crate::discord::client::Services;
use crate::fl;
use crate::hass::protocol::brief_address;
use crate::secrets::Keyring;
use crate::ui::{self, svg};
use crate::{discord, hass};

const WIDTH: i32 = 740;

pub fn build(access: Access) -> Rc<dyn Area> {
    Connections::new(access)
}

struct Connections {
    root: gtk::ScrolledWindow,
    access: Access,
    services: [ServiceCard; 2],
    log: gtk::Button,
    restart: gtk::Button,
    programs: Rc<Programs>,
    /// `None` without a bus.
    watch: RefCell<Option<Watch>>,
    /// `None` until the file is valid for the first time.
    config: RefCell<Option<Config>>,
    /// The dialog that was opened last.
    login: RefCell<Option<Rc<Login>>>,
    is_opening: Cell<bool>,
    this: Weak<Self>,
}

impl Area for Connections {
    fn widget(&self) -> gtk::Widget {
        self.root.clone().upcast()
    }

    fn refresh(&self, config: &Config) {
        self.config.replace(Some(config.clone()));
        self.show();
    }
}

impl Connections {
    fn new(access: Access) -> Rc<Self> {
        let services = [Service::Discord, Service::HomeAssistant].map(ServiceCard::new);
        let version = gtk::Label::builder()
            .label(concat!("LedgeDeck ", env!("CARGO_PKG_VERSION")))
            .css_classes(["version"])
            .hexpand(true)
            .xalign(0.0)
            .build();
        let log = gtk::Button::builder().label(fl!("deck-log-show")).build();
        let restart = gtk::Button::new();
        let foot = gtk::Box::builder().css_classes(["foot"]).build();
        foot.append(&version);
        foot.append(&log);
        foot.append(&restart);
        let column = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .css_classes(["connections"])
            .build();
        for service in &services {
            column.append(&service.root);
        }
        column.append(&foot);
        let clamp = adw::Clamp::builder()
            .child(&column)
            .maximum_size(WIDTH)
            // Below its maximum it would follow what the cards say.
            .tightening_threshold(WIDTH)
            .build();
        let root = gtk::ScrolledWindow::builder()
            .child(&clamp)
            .hscrollbar_policy(gtk::PolicyType::Never)
            .build();

        let area = Rc::new_cyclic(|this| Self {
            root,
            access,
            services,
            log,
            restart,
            programs: Rc::default(),
            watch: RefCell::default(),
            config: RefCell::default(),
            login: RefCell::default(),
            is_opening: Cell::default(),
            this: this.clone(),
        });
        area.connect();
        area.show();
        area
    }

    fn connect(&self) {
        for card in &self.services {
            let (this, service) = (self.this.clone(), card.service);
            card.button.connect_clicked(move |_| {
                if let Some(area) = this.upgrade() {
                    area.sign_in(service);
                }
            });
        }
        let programs = self.programs.clone();
        self.log
            .connect_clicked(move |button| log::open(button, programs.clone()));
        let this = self.this.clone();
        self.restart.connect_clicked(move |_| {
            if let Some(area) = this.upgrade() {
                area.restart_deck();
            }
        });
        let this = self.this.clone();
        // Only when the window closes.
        self.root.connect_unrealize(move |_| {
            if let Some(area) = this.upgrade() {
                area.watch.take();
                if let Some(login) = area.login.take() {
                    login.end();
                }
            }
        });
        let this = self.this.clone();
        match ui::session_bus() {
            Ok(bus) => {
                let watch = Watch::new(&bus, move |_| {
                    if let Some(area) = this.upgrade() {
                        area.show();
                    }
                });
                self.watch.replace(Some(watch));
            }
            Err(error) => {
                let error = format!("{error:#}");
                tracing::warn!("{}", fl!("deck-unknown", error = error));
            }
        }
    }

    fn show(&self) {
        let watch = self.watch.borrow();
        let deck = watch.as_ref().map_or(Deck::Silent, Watch::now);
        let config = self.config.borrow();
        for service in &self.services {
            let home = config.as_ref().and_then(|config| config.home.as_ref());
            let address = home.and_then(|home| home.url.as_deref());
            let address = address.and_then(|address| brief_address(address).ok());
            let id = config.as_ref().map(|config| &config.discord_client_id);
            let (is_set_up, address) = match service.service {
                Service::Discord => (id.is_some_and(Option::is_some), None),
                Service::HomeAssistant => (address.is_some(), address.as_deref()),
            };
            // Without a valid file only the deck knows how it stands.
            let is_set_up = is_set_up || config.is_none();
            service.show(card(service.service, deck, is_set_up, address));
        }
        let (label, is_urgent) = deck_button(deck);
        self.restart.set_label(&label);
        ui::set_class(&self.restart, "suggested-action", is_urgent);
    }

    fn sign_in(&self, service: Service) {
        if self.is_opening.replace(true) {
            return;
        }
        let this = self.this.clone();
        glib::spawn_future_local(async move {
            let Some(area) = this.upgrade() else {
                return;
            };
            // The login writes into the same file.
            match area.access.finish().await {
                Ok(()) => area.open(service),
                Err(reason) => area.access.toast(&reason),
            }
            area.is_opening.set(false);
        });
    }

    fn open(&self, service: Service) {
        self.access.begin_login();
        let access = self.access.clone();
        let path = access.path();
        // Of Home Assistant, once it is stored.
        let address = Arc::new(OnceLock::new());
        let stored = address.clone();
        let start = move || {
            let path = path.clone();
            let stored = stored.clone();
            let backup = Some(access.backup());
            match service {
                Service::Discord => {
                    let services = Services {
                        runtime_dir: glib::user_runtime_dir(),
                        store: Keyring::interactive(),
                        endpoint: TokenEndpoint::discord(),
                    };
                    Attempt::start(
                        async move |window| {
                            window.backup = backup;
                            discord::setup::run(&services, &path, window).await
                        },
                        ui::discord_login,
                    )
                }
                Service::HomeAssistant => Attempt::start(
                    async move |window| {
                        window.backup = backup;
                        let keyring = Keyring::interactive();
                        let address = hass::setup::run(&keyring, &path, window).await?;
                        let _ = stored.set(address.clone());
                        Ok(address)
                    },
                    ui::home_assistant_login,
                ),
            }
        };
        let access = self.access.clone();
        let ended = move |end| match end {
            End::Stored => access.end_login(address.get().map(String::as_str)),
            End::Cancelled => access.cancel_login(),
            End::Failed(reason) => {
                access.cancel_login();
                access.toast(&fl!("login-failed-because", reason = reason));
            }
        };
        let login = Login::open(&self.root, service, start, ended);
        self.login.replace(Some(login));
    }

    fn restart_deck(&self) {
        self.restart.set_sensitive(false);
        let this = self.this.clone();
        glib::spawn_future_local(async move {
            let Some(area) = this.upgrade() else {
                return;
            };
            let result = area.programs.restart().await;
            area.restart.set_sensitive(true);
            let (heading, text) = match result {
                Restart::Done => return area.access.toast(&fl!("deck-starting")),
                Restart::NotInstalled => {
                    (fl!("deck-not-installed"), fl!("deck-not-installed-hint"))
                }
                Restart::Failed(reason) => (fl!("deck-not-starting"), reason),
            };
            let dialog = adw::AlertDialog::new(Some(&heading), Some(&text));
            dialog.add_response("close", &fl!("button-close"));
            dialog.present(Some(&area.root));
        });
    }
}

struct ServiceCard {
    service: Service,
    root: gtk::Box,
    mark: gtk::Stack,
    icon: gtk::Image,
    state: gtk::Label,
    reason: gtk::Label,
    button: gtk::Button,
}

impl ServiceCard {
    fn new(service: Service) -> Self {
        let data: &'static [u8] = match service {
            Service::Discord => include_bytes!("../../data/icons/headphones.svg"),
            Service::HomeAssistant => include_bytes!("../../data/icons/house.svg"),
        };
        let symbol = gtk::Image::builder()
            .paintable(&svg(data))
            .css_classes(["symbol"])
            .valign(gtk::Align::Center)
            .build();
        let label = |class: &str| {
            gtk::Label::builder()
                .css_classes([class])
                .xalign(0.0)
                .wrap(true)
                .wrap_mode(gtk::pango::WrapMode::WordChar)
                .build()
        };
        let name = label("name");
        name.set_label(service.name());
        let icon = gtk::Image::new();
        let mark = gtk::Stack::builder().css_classes(["mark"]).build();
        mark.add_named(&icon, Some("icon"));
        mark.add_named(&adw::Spinner::new(), Some("busy"));
        let state = label("state");
        let line = gtk::Box::builder().css_classes(["line"]).build();
        line.append(&mark);
        line.append(&state);
        let reason = label("detail");
        let texts = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .css_classes(["texts"])
            .hexpand(true)
            .valign(gtk::Align::Center)
            .build();
        texts.append(&name);
        texts.append(&line);
        texts.append(&reason);
        let button = gtk::Button::builder().valign(gtk::Align::Center).build();
        let root = gtk::Box::builder()
            .css_classes(["card", "service"])
            .accessible_role(gtk::AccessibleRole::Group)
            .build();
        root.append(&symbol);
        root.append(&texts);
        root.append(&button);
        root.update_property(&[gtk::accessible::Property::Label(service.name())]);
        Self {
            service,
            root,
            mark,
            icon,
            state,
            reason,
            button,
        }
    }

    fn show(&self, card: Card) {
        let (class, icon) = match card.mark {
            Mark::Good => ("good", "object-select-symbolic"),
            Mark::Busy => ("busy", ""),
            Mark::New => ("new", "list-add-symbolic"),
            Mark::Off => ("off", "system-shutdown-symbolic"),
            Mark::Unknown => ("unknown", "dialog-question-symbolic"),
            Mark::Warning => ("warning", "network-offline-symbolic"),
            Mark::Login => ("login", "dialog-password-symbolic"),
        };
        for other in ["good", "busy", "new", "off", "unknown", "warning", "login"] {
            ui::set_class(&self.root, other, other == class);
        }
        if card.mark == Mark::Busy {
            self.mark.set_visible_child_name("busy");
        } else {
            self.icon.set_icon_name(Some(icon));
            self.mark.set_visible_child_name("icon");
        }
        self.state.set_label(&card.state);
        self.reason
            .set_label(card.reason.as_deref().unwrap_or_default());
        self.reason.set_visible(card.reason.is_some());
        self.button.set_label(&card.button);
        ui::set_class(&self.button, "suggested-action", card.is_urgent);
        ui::set_class(&self.button, "flat", !card.is_urgent);
        let label = format!("{}: {}", self.service.name(), card.button);
        self.button
            .update_property(&[gtk::accessible::Property::Label(&label)]);
    }
}
