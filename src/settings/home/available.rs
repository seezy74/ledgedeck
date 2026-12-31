//! What Home Assistant has: a list to search and to choose from.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use adw::prelude::*;
use gtk::accessible::Property;
use gtk::pango::EllipsizeMode;
use gtk::{gdk, gio, glib};
use libadwaita as adw;

use super::devices::{Devices, Filter, Room, kind_name};
use super::kind_symbol;
use super::source::Problem;
use crate::config::Home;
use crate::fl;
use crate::hass::Kind;
use crate::settings::window::{CONNECTIONS, SHOW_AREA};
use crate::ui::set_class;

const ROOMS: i32 = 132;
const KINDS: [Option<Kind>; 4] = [
    None,
    Some(Kind::Light),
    Some(Kind::Climate),
    Some(Kind::Sensor),
];

/// The pages below the filters.
const LIST: &str = "list";
const NOTHING: &str = "nothing";
const LOADING: &str = "loading";
const PROBLEM: &str = "problem";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// A device that is not on the deck was chosen.
    Add(String),
    /// One that is there already was chosen.
    Show(String),
    Reload,
}

pub struct Available {
    root: gtk::Box,
    count: gtk::Label,
    reload: gtk::Button,
    filters: gtk::Box,
    search: gtk::SearchEntry,
    rooms: gtk::DropDown,
    kinds: adw::ToggleGroup,
    pages: gtk::Stack,
    view: gtk::ListView,
    selection: gtk::SingleSelection,
    /// The numbers of the devices that are in the list.
    model: gio::ListStore,
    /// For each device its number, so that searching makes nothing new.
    numbers: RefCell<Vec<glib::BoxedAnyObject>>,
    found: RefCell<Vec<usize>>,
    /// The rows that can be seen, or nearly.
    bound: RefCell<Vec<gtk::ListItem>>,
    problem: adw::StatusPage,
    problem_button: gtk::Button,
    incomplete: gtk::Label,
    devices: RefCell<Option<Rc<Devices>>>,
    /// The chosen one of the rooms. Stays when there is no list for a while.
    room: RefCell<Room>,
    /// The ID that was selected when the last list was given up.
    last_selected: RefCell<Option<String>>,
    home: RefCell<Home>,
    /// The filters are being filled and do not say what the user wants.
    is_filling: Cell<bool>,
    handle: Box<dyn Fn(Event)>,
    this: Weak<Self>,
}

/// The parts of a row.
struct Cells {
    symbol: adw::Bin,
    name: gtk::Label,
    detail: gtk::Label,
    state: gtk::Image,
}

impl Available {
    pub fn new(handle: impl Fn(Event) + 'static) -> Rc<Self> {
        let title = gtk::Label::builder()
            .label(fl!("devices-available"))
            .css_classes(["heading"])
            .build();
        let count = gtk::Label::builder()
            .css_classes(["count"])
            .hexpand(true)
            .xalign(0.0)
            .build();
        let reload = gtk::Button::builder()
            .icon_name("view-refresh-symbolic")
            .css_classes(["flat"])
            .tooltip_text(fl!("devices-reload"))
            .build();
        reload.update_property(&[Property::Label(&fl!("devices-reload"))]);
        let head = gtk::Box::builder().css_classes(["head"]).build();
        head.append(&title);
        head.append(&count);
        head.append(&reload);

        let search = gtk::SearchEntry::builder()
            .placeholder_text(fl!("devices-search-hint"))
            .hexpand(true)
            .search_delay(0)
            .build();
        search.update_property(&[Property::Label(&fl!("devices-search"))]);
        let rooms = gtk::DropDown::from_strings(&[&Room::All.label()]);
        // The search field keeps its width with a short name.
        rooms.set_width_request(ROOMS);
        rooms.update_property(&[Property::Label(&fl!("device-area"))]);
        let first = gtk::Box::builder().css_classes(["field"]).build();
        first.append(&search);
        first.append(&rooms);
        let kinds = adw::ToggleGroup::builder().homogeneous(true).build();
        for kind in KINDS {
            let label = match kind {
                None => fl!("devices-all"),
                Some(Kind::Light) => fl!("list-lights"),
                Some(Kind::Climate) => fl!("list-climate"),
                Some(Kind::Sensor) => fl!("list-sensors"),
            };
            kinds.add(adw::Toggle::builder().label(label).build());
        }
        let filters = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .css_classes(["filters"])
            .build();
        filters.append(&first);
        filters.append(&kinds);

        let model = gio::ListStore::new::<glib::BoxedAnyObject>();
        let selection = gtk::SingleSelection::new(Some(model.clone()));
        let view = gtk::ListView::builder()
            .model(&selection)
            .tab_behavior(gtk::ListTabBehavior::Item)
            .css_classes(["available"])
            .build();
        view.update_property(&[Property::Label(&fl!("devices-available-list"))]);
        let scroller = gtk::ScrolledWindow::builder()
            .child(&view)
            .hscrollbar_policy(gtk::PolicyType::Never)
            .build();
        let nothing = adw::StatusPage::builder()
            .icon_name("edit-find-symbolic")
            .title(fl!("devices-nothing"))
            .description(fl!("devices-nothing-hint"))
            .css_classes(["compact"])
            .build();
        let loading = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .css_classes(["loading"])
            .valign(gtk::Align::Center)
            .build();
        loading.append(&adw::Spinner::builder().height_request(32).build());
        loading.append(&gtk::Label::new(Some(&fl!("devices-loading"))));
        let problem_button = gtk::Button::builder()
            .halign(gtk::Align::Center)
            .css_classes(["pill"])
            .build();
        let problem = adw::StatusPage::builder()
            .child(&problem_button)
            .css_classes(["compact"])
            .build();
        let pages = gtk::Stack::builder().vexpand(true).build();
        pages.add_named(&loading, Some(LOADING));
        pages.add_named(&scroller, Some(LIST));
        pages.add_named(&nothing, Some(NOTHING));
        pages.add_named(&problem, Some(PROBLEM));
        let incomplete = gtk::Label::builder()
            .label(fl!("devices-incomplete"))
            .css_classes(["hint"])
            .xalign(0.0)
            .wrap(true)
            .visible(false)
            .build();

        let root = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .css_classes(["column"])
            .build();
        root.append(&head);
        root.append(&filters);
        root.append(&pages);
        root.append(&incomplete);
        let available = Rc::new_cyclic(|this| Self {
            root,
            count,
            reload,
            filters,
            search,
            rooms,
            kinds,
            pages,
            view,
            selection,
            model,
            numbers: RefCell::default(),
            found: RefCell::default(),
            bound: RefCell::default(),
            problem,
            problem_button,
            incomplete,
            devices: RefCell::default(),
            room: RefCell::default(),
            last_selected: RefCell::default(),
            home: RefCell::default(),
            is_filling: Cell::default(),
            handle: Box::new(handle),
            this: this.clone(),
        });
        available.connect();
        available
    }

    pub fn widget(&self) -> &gtk::Box {
        &self.root
    }

    fn connect(&self) {
        self.view.set_factory(Some(&self.factory()));
        let this = self.this.clone();
        self.reload.connect_clicked(move |_| {
            if let Some(available) = this.upgrade() {
                available.tell(Event::Reload);
            }
        });
        let this = self.this.clone();
        self.problem_button.connect_clicked(move |button| {
            // Otherwise it opens another area.
            if let Some(available) = this.upgrade()
                && button.action_name().is_none()
            {
                available.tell(Event::Reload);
            }
        });
        let refill = {
            let this = self.this.clone();
            move || {
                if let Some(available) = this.upgrade()
                    && !available.is_filling.get()
                    && available.fill()
                {
                    available.select(0);
                }
            }
        };
        let changed = refill.clone();
        self.search.connect_search_changed(move |_| changed());
        let changed = refill.clone();
        let this = self.this.clone();
        self.rooms.connect_selected_notify(move |rooms| {
            if let Some(available) = this.upgrade() {
                available.choose_room(rooms.selected());
                changed();
            }
        });
        self.kinds.connect_active_notify(move |_| refill());

        let this = self.this.clone();
        self.search.connect_activate(move |_| {
            if let Some(available) = this.upgrade() {
                available.choose(available.selection.selected());
            }
        });
        self.search
            .connect_stop_search(|search| search.set_text(""));
        let this = self.this.clone();
        self.view.connect_activate(move |_, position| {
            if let Some(available) = this.upgrade() {
                available.choose(position);
            }
        });
        // The arrow keys move the selection while the text stays where it is
        // typed, and typing in the list goes on searching.
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let this = self.this.clone();
        keys.connect_key_pressed(move |_, key, _, modifiers| {
            let is_down = match key {
                gdk::Key::Down | gdk::Key::KP_Down => true,
                gdk::Key::Up | gdk::Key::KP_Up => false,
                _ => return glib::Propagation::Proceed,
            };
            if modifiers.contains(gdk::ModifierType::ALT_MASK) {
                return glib::Propagation::Proceed;
            }
            if let Some(available) = this.upgrade() {
                let last = available.model.n_items().saturating_sub(1);
                let selected = available.selection.selected();
                available.select(if is_down {
                    selected.saturating_add(1).min(last)
                } else {
                    selected.saturating_sub(1)
                });
            }
            glib::Propagation::Stop
        });
        self.search.add_controller(keys);
        self.search.set_key_capture_widget(Some(&self.view));
    }

    fn tell(&self, event: Event) {
        (self.handle)(event);
    }

    pub fn focus(&self) {
        self.search.grab_focus();
    }

    /// Shows which devices are on the deck, and what they are called there.
    pub fn show_home(&self, home: Option<&Home>) {
        let mut home = home.cloned().unwrap_or_default();
        // The others say nothing about the deck.
        home.names.retain(|id, _| home.entities.contains(id));
        self.reload.set_sensitive(home.url.is_some());
        if *self.home.borrow() == home {
            return;
        }
        self.home.replace(home);
        // Another name on the deck may fit the search now.
        self.fill();
        for item in &*self.bound.borrow() {
            self.bind(item);
        }
    }

    /// While Home Assistant is being asked. The list stays if it `is_valid` still.
    pub fn show_loading(&self, is_valid: bool) {
        self.reload.set_sensitive(false);
        if !is_valid || self.devices.borrow().is_none() || self.is_on(PROBLEM) {
            self.drop_devices();
            self.show_page(LOADING);
        }
    }

    pub fn show_devices(&self, devices: Rc<Devices>) {
        self.reload.set_sensitive(true);
        self.incomplete.set_visible(!devices.is_complete);
        self.drop_devices();
        let room = devices.position_of_room(&self.room.borrow());
        let choices = devices.room_choices();
        self.room.replace(choices[room].clone());
        let labels: Vec<String> = choices.iter().map(Room::label).collect();
        let labels: Vec<&str> = labels.iter().map(String::as_str).collect();
        self.is_filling.set(true);
        self.rooms.set_model(Some(&gtk::StringList::new(&labels)));
        self.rooms.set_selected(room as u32);
        self.is_filling.set(false);

        let numbers = 0..devices.available.len();
        self.numbers
            .replace(numbers.map(glib::BoxedAnyObject::new).collect());
        self.devices.replace(Some(devices.clone()));
        self.model.remove_all();
        self.found.take();
        self.fill();
        let last = self.last_selected.take();
        let selected = devices.position_of(&self.found.borrow(), last.as_deref());
        self.select(selected as u32);
    }

    /// Forgets the list, but not which device was selected in it.
    fn drop_devices(&self) {
        if let Some(devices) = self.devices.take() {
            let selected = self.selection.selected() as usize;
            let device = self.found.borrow().get(selected).copied();
            let id = device.map(|device| devices.available[device].listed.id.clone());
            self.last_selected.replace(id);
        }
    }

    fn choose_room(&self, position: u32) {
        let devices = self.devices.borrow();
        let choices = devices.as_ref().map(|devices| devices.room_choices());
        let room = choices.and_then(|choices| choices.into_iter().nth(position as usize));
        if let Some(room) = room.filter(|_| !self.is_filling.get()) {
            self.room.replace(room);
        }
    }

    pub fn show_problem(&self, problem: &Problem, can_reload: bool) {
        self.reload.set_sensitive(can_reload);
        self.incomplete.set_visible(false);
        self.drop_devices();
        let (icon, title, text, button) = match problem {
            Problem::NotSetUp => (
                "network-transmit-receive-symbolic",
                fl!("link-new"),
                fl!("devices-not-set-up"),
                Some(fl!("devices-set-up")),
            ),
            Problem::OtherAddress(address) => (
                "dialog-password-symbolic",
                fl!("link-other-address"),
                fl!("link-other-address-hint", address = address),
                Some(fl!("link-sign-in-again")),
            ),
            Problem::TokenRejected => (
                "dialog-password-symbolic",
                fl!("devices-rejected-title"),
                fl!("devices-rejected"),
                Some(fl!("link-sign-in-again")),
            ),
            Problem::Unreachable => (
                "network-offline-symbolic",
                fl!("home-unavailable"),
                fl!("devices-unavailable"),
                None,
            ),
            Problem::Other(reason) => (
                "dialog-warning-symbolic",
                fl!("devices-not-loaded"),
                reason.clone(),
                None,
            ),
        };
        self.problem.set_icon_name(Some(icon));
        self.problem.set_title(&title);
        self.problem
            .set_description(Some(&glib::markup_escape_text(&text)));
        // The target first: an action without the one it needs is a mistake.
        let target = button.as_ref().map(|_| CONNECTIONS.to_variant());
        let action = button.as_ref().map(|_| SHOW_AREA);
        let button_label = button.unwrap_or_else(|| fl!("try-again"));
        self.problem_button.set_label(&button_label);
        self.problem_button.set_action_name(None);
        self.problem_button.set_action_target_value(target.as_ref());
        self.problem_button.set_action_name(action);
        self.show_page(PROBLEM);
    }

    fn is_on(&self, page: &str) -> bool {
        self.pages.visible_child_name().as_deref() == Some(page)
    }

    fn show_page(&self, page: &str) {
        let has_devices = page == LIST || page == NOTHING;
        self.filters.set_visible(has_devices);
        if !has_devices {
            self.count.set_label("");
        }
        self.pages.set_visible_child_name(page);
    }

    /// Lets the list show what fits. `false` if that is what it shows already.
    fn fill(&self) -> bool {
        let devices = self.devices.borrow().clone();
        let Some(devices) = devices else {
            return false;
        };
        let kind = KINDS.get(self.kinds.active() as usize);
        let filter = Filter {
            kind: kind.copied().flatten(),
            room: self.room.borrow().clone(),
        };
        let query = self.search.text();
        let found = devices.search(&query, &filter, &self.home.borrow().names);
        let all = devices.available.len();
        self.count.set_label(&if found.len() == all {
            fl!("devices-count", count = all)
        } else {
            fl!("devices-found", count = found.len(), all = all)
        });
        self.show_page(if found.is_empty() { NOTHING } else { LIST });
        if *self.found.borrow() == found {
            return false;
        }
        let numbers = self.numbers.borrow();
        let new: Vec<_> = found.iter().map(|index| numbers[*index].clone()).collect();
        self.found.replace(found);
        // Only the rows that can be seen are ever filled.
        self.model.splice(0, self.model.n_items(), &new);
        true
    }

    fn select(&self, position: u32) {
        if position < self.model.n_items() {
            self.view
                .scroll_to(position, gtk::ListScrollFlags::SELECT, None);
        }
    }

    fn choose(&self, position: u32) {
        let device = self.found.borrow().get(position as usize).copied();
        let devices = self.devices.borrow().clone();
        if let (Some(device), Some(devices)) = (device, devices) {
            let id = devices.available[device].listed.id.clone();
            let is_chosen = self.home.borrow().entities.contains(&id);
            self.tell(if is_chosen {
                Event::Show(id)
            } else {
                Event::Add(id)
            });
        }
    }

    fn factory(&self) -> gtk::SignalListItemFactory {
        let factory = gtk::SignalListItemFactory::new();
        let this = self.this.clone();
        factory.connect_setup(move |_, item| {
            let Some(item) = item.downcast_ref::<gtk::ListItem>() else {
                return;
            };
            let row = new_row();
            // One click is enough. The list itself would select whatever is below
            // the pointer then, and Enter would take that.
            let click = gtk::GestureClick::new();
            let (this, clicked) = (this.clone(), item.downgrade());
            click.connect_released(move |_, count, _, _| {
                if let (Some(available), Some(item)) = (this.upgrade(), clicked.upgrade())
                    && count == 1
                {
                    available.choose(item.position());
                }
            });
            row.add_controller(click);
            item.set_child(Some(&row));
        });
        let this = self.this.clone();
        factory.connect_bind(move |_, item| {
            if let (Some(available), Some(item)) =
                (this.upgrade(), item.downcast_ref::<gtk::ListItem>())
            {
                available.bind(item);
                available.bound.borrow_mut().push(item.clone());
            }
        });
        let this = self.this.clone();
        factory.connect_unbind(move |_, item| {
            if let Some(available) = this.upgrade() {
                available.bound.borrow_mut().retain(|other| other != item);
            }
        });
        factory
    }

    fn bind(&self, item: &gtk::ListItem) {
        let number = item.item().and_downcast::<glib::BoxedAnyObject>();
        let devices = self.devices.borrow();
        let (Some(number), Some(devices), Some(cells)) =
            (number, devices.as_ref(), item.child().and_then(cells))
        else {
            return;
        };
        let Some(device) = devices.available.get(*number.borrow::<usize>()) else {
            return;
        };
        let home = self.home.borrow();
        let listed = &device.listed;
        let is_chosen = home.entities.contains(&listed.id);
        let detail = match home.names.get(&listed.id) {
            Some(name) => fl!("device-other-name", detail = &device.detail, name = name),
            None => device.detail.clone(),
        };
        cells.symbol.set_child(Some(&kind_symbol(listed.kind)));
        cells.name.set_label(&listed.name);
        cells.detail.set_label(&detail);
        cells.state.set_icon_name(Some(if is_chosen {
            "object-select-symbolic"
        } else {
            "list-add-symbolic"
        }));
        if let Some(row) = item.child() {
            set_class(&row, "chosen", is_chosen);
            row.set_tooltip_text(Some(&listed.id));
        }
        let (name, kind) = (&listed.name, kind_name(listed.kind));
        let label = if is_chosen {
            fl!(
                "device-label-chosen",
                name = name,
                kind = kind,
                detail = detail
            )
        } else {
            fl!("device-label", name = name, kind = kind, detail = detail)
        };
        item.set_accessible_label(&label);
    }
}

fn new_row() -> gtk::Box {
    let label = |class: &str| {
        gtk::Label::builder()
            .css_classes([class])
            .xalign(0.0)
            .ellipsize(EllipsizeMode::End)
            .build()
    };
    let texts = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .valign(gtk::Align::Center)
        .hexpand(true)
        .build();
    texts.append(&label("name"));
    texts.append(&label("detail"));
    let row = gtk::Box::builder().css_classes(["device"]).build();
    row.append(&adw::Bin::new());
    row.append(&texts);
    row.append(&gtk::Image::builder().css_classes(["state"]).build());
    row
}

/// The parts of a row by [`new_row`].
fn cells(row: gtk::Widget) -> Option<Cells> {
    let symbol = row.first_child()?;
    let texts = symbol.next_sibling()?;
    Some(Cells {
        name: texts.first_child()?.downcast().ok()?,
        detail: texts.last_child()?.downcast().ok()?,
        state: row.last_child()?.downcast().ok()?,
        symbol: symbol.downcast().ok()?,
    })
}
