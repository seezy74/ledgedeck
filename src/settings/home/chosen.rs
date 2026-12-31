//! The devices on the deck, in its order: their names, and where the visible
//! part ends.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::{Rc, Weak};
use std::time::Duration;

use adw::prelude::*;
use gtk::accessible::Property;
use gtk::pango::EllipsizeMode;
use gtk::{gdk, glib, graphene};
use libadwaita as adw;

use super::devices::{Description, Devices, describe, kind_name};
use super::kind_symbol;
use super::rules::{self, Way, gap_at};
use crate::config::Home;
use crate::fl;
use crate::hass::{self, Kind};
use crate::settings::area::{Access, Input};
use crate::settings::keys::rules::Gap;
use crate::settings::title::{Title, named};
use crate::ui::home::layout;
use crate::ui::set_class;

/// Near the edges a dragged device moves the list, at most this many pixels per
/// second.
const EDGE: f64 = 48.0;
const SPEED: f64 = 900.0;
/// How long a device is marked that has just come or was looked for.
const MARKED: Duration = Duration::from_millis(1200);

/// What the user wants. Names go to the configuration directly.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    Move(String, Way),
    /// Into the gap between two rows.
    Drop(String, Gap),
    Remove(String),
}

/// A device on its way to another place.
#[derive(Debug, Clone, PartialEq, Eq, glib::Boxed)]
#[boxed_type(name = "LedgeDeckDeviceDrag")]
struct DeviceDrag(String);

struct Row {
    id: String,
    kind: Kind,
    /// What it is called now.
    name: RefCell<String>,
    root: gtk::ListBoxRow,
    entry: gtk::Entry,
    input: Input,
    detail: gtk::Label,
    bracket: gtk::Box,
}

pub struct Chosen {
    root: gtk::Box,
    count: gtk::Label,
    list: gtk::ListBox,
    scroller: gtk::ScrolledWindow,
    access: Access,
    /// In the order of the deck.
    rows: RefCell<Vec<Row>>,
    /// The number of each row, for sorting.
    order: Rc<RefCell<HashMap<gtk::ListBoxRow, usize>>>,
    /// The first device that needs a swipe, if there is one.
    hidden_from: Rc<Cell<Option<usize>>>,
    dragged: RefCell<Option<String>>,
    /// The height at which something is being dragged over the visible part.
    pointer: Cell<Option<f64>>,
    is_scrolling: Cell<bool>,
    handle: Box<dyn Fn(Event)>,
    this: Weak<Self>,
}

impl Chosen {
    pub fn new(access: &Access, handle: impl Fn(Event) + 'static) -> Rc<Self> {
        let title = gtk::Label::builder()
            .label(fl!("devices-on-deck"))
            .css_classes(["heading"])
            .build();
        let count = gtk::Label::builder().css_classes(["count"]).build();
        let head = gtk::Box::builder().css_classes(["head"]).build();
        head.append(&title);
        head.append(&count);

        let list = gtk::ListBox::builder()
            .css_classes(["on-deck"])
            .selection_mode(gtk::SelectionMode::None)
            // A click only leads to the row, where Delete is for the device.
            .activate_on_single_click(false)
            // Tab leads from row to entry and button, and then out of the list.
            .tab_behavior(gtk::ListTabBehavior::Item)
            .build();
        list.update_property(&[Property::Label(&fl!("devices-on-deck-list"))]);
        let nothing = gtk::Label::builder()
            .label(fl!("devices-none"))
            .css_classes(["dim-label", "nothing"])
            .justify(gtk::Justification::Center)
            .wrap(true)
            .build();
        list.set_placeholder(Some(&nothing));
        let scroller = gtk::ScrolledWindow::builder()
            .child(&list)
            .hscrollbar_policy(gtk::PolicyType::Never)
            .css_classes(["card"])
            .vexpand(true)
            // A marked row ends where the card is round.
            .overflow(gtk::Overflow::Hidden)
            .build();
        let keys = gtk::Label::builder()
            .label(shortcuts())
            .css_classes(["hint"])
            .xalign(0.0)
            .wrap(true)
            .build();
        let root = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .css_classes(["column"])
            .build();
        root.append(&head);
        root.append(&scroller);
        root.append(&keys);

        let order: Rc<RefCell<HashMap<gtk::ListBoxRow, usize>>> = Rc::default();
        let numbers = order.clone();
        list.set_sort_func(move |a, b| {
            let numbers = numbers.borrow();
            numbers.get(a).cmp(&numbers.get(b)).into()
        });
        let hidden_from: Rc<Cell<Option<usize>>> = Rc::default();
        let (numbers, first) = (order.clone(), hidden_from.clone());
        list.set_header_func(move |row, _| {
            let number = numbers.borrow().get(row).copied();
            if number.is_none() || number != first.get() {
                row.set_header(gtk::Widget::NONE);
            } else if row.header().is_none() {
                row.set_header(Some(&line()));
            }
        });

        let chosen = Rc::new_cyclic(|this| Self {
            root,
            count,
            list,
            scroller,
            access: access.clone(),
            rows: RefCell::default(),
            order,
            hidden_from,
            dragged: RefCell::default(),
            pointer: Cell::default(),
            is_scrolling: Cell::default(),
            handle: Box::new(handle),
            this: this.clone(),
        });
        chosen.scroller.add_controller(chosen.drop_target());
        // With Enter or two clicks beside the name.
        let this = chosen.this.clone();
        chosen.list.connect_row_activated(move |_, row| {
            if let Some(chosen) = this.upgrade() {
                chosen.edit(row);
            }
        });
        chosen
    }

    pub fn widget(&self) -> &gtk::Box {
        &self.root
    }

    pub fn show(&self, home: Option<&Home>, devices: Option<&Devices>) {
        let nothing = Home::default();
        let home = home.unwrap_or(&nothing);
        let entities = hass::entities(home);
        let is_gone = |row: &&Row| {
            let is_typing = row.entry.focus_child().is_some();
            is_typing && entities.iter().all(|(_, id)| *id != row.id)
        };
        let gone = self
            .rows
            .borrow()
            .iter()
            .find(is_gone)
            .map(|row| named!("gone-device", &row.name.borrow()));
        if let Some(gone) = gone {
            self.access.leave_gone(&self.root, gone);
        }
        let mut rows = self.rows.borrow_mut();
        let mut old: HashMap<String, Row> =
            rows.drain(..).map(|row| (row.id.clone(), row)).collect();
        let mut new = Vec::new();
        for (kind, id) in &entities {
            match old.remove(id) {
                Some(row) => rows.push(row),
                None => {
                    let row = self.new_row(*kind, id);
                    new.push(row.root.clone());
                    rows.push(row);
                }
            }
        }
        let numbers = rows.iter().enumerate();
        let order = numbers.map(|(index, row)| (row.root.clone(), index));
        self.order.replace(order.collect());
        for row in old.values() {
            self.list.remove(&row.root);
        }
        for row in new {
            self.list.append(&row);
        }

        let kinds: Vec<Kind> = entities.iter().map(|(kind, _)| *kind).collect();
        let visible = layout::visible(&kinds);
        self.hidden_from
            .set((visible < kinds.len()).then_some(visible));
        for (row, (_, id)) in rows.iter().zip(&entities) {
            let name = home.names.get(id).map_or("", String::as_str);
            row.show(name, &describe(devices, home, id));
        }
        for pair in layout::rows(&kinds) {
            let is_pair = pair.len() == 2;
            for (row, is_first) in rows[pair].iter().zip([true, false]) {
                row.show_pair(is_pair.then_some(is_first));
            }
        }
        let count = rows.len();
        drop(rows);
        // The rows stay in the list, so whoever is typing in one goes on.
        self.list.invalidate_sort();
        self.list.invalidate_headers();
        self.count.set_label(&match count {
            0 => String::new(),
            _ => fl!("devices-count", count = count),
        });
    }

    /// Scrolls to a device, and marks it for a moment if it may be unexpected.
    pub fn reveal(&self, id: &str, mark: bool) {
        let rows = self.rows.borrow();
        let Some(row) = rows.iter().find(|row| row.id == id) else {
            return;
        };
        let row = row.root.clone();
        if mark {
            row.add_css_class("found");
            let marked = row.clone();
            glib::timeout_add_local_once(MARKED, move || marked.remove_css_class("found"));
        }
        // It gets its place only with the next frame.
        let is_next = Cell::new(false);
        self.scroller.add_tick_callback(move |scroller, _| {
            if !is_next.replace(true) {
                return glib::ControlFlow::Continue;
            }
            let viewport = scroller.child().and_downcast::<gtk::Viewport>();
            if let Some(viewport) = viewport
                && row.is_ancestor(&viewport)
            {
                viewport.scroll_to(&row, None);
            }
            glib::ControlFlow::Break
        });
    }

    /// The row with this number, or the last one. `false` if there is none.
    pub fn focus(&self, index: usize) -> bool {
        let rows = self.rows.borrow();
        let row = rows.get(index).or(rows.last()).map(|row| row.root.clone());
        drop(rows);
        row.is_some_and(|row| row.grab_focus())
    }

    fn tell(&self, event: Event) {
        (self.handle)(event);
    }

    fn edit(&self, row: &gtk::ListBoxRow) {
        let rows = self.rows.borrow();
        let entry = rows.iter().find(|other| other.root == *row);
        let entry = entry.map(|row| row.entry.clone());
        drop(rows);
        if let Some(entry) = entry {
            entry.grab_focus();
        }
    }

    fn new_row(&self, kind: Kind, id: &str) -> Row {
        let bracket = gtk::Box::builder().css_classes(["bracket"]).build();
        let handle = gtk::Image::builder()
            .icon_name("list-drag-handle-symbolic")
            .css_classes(["handle"])
            .tooltip_text(fl!("device-drag"))
            .build();
        let entry = gtk::Entry::builder().css_classes(["name"]).build();
        entry.update_property(&[Property::Label(&fl!("device-name"))]);
        let edited = id.to_owned();
        let edit = move |config: &mut _, text: &str| rules::rename(config, &edited, text);
        let input = Input::new(&self.access, &entry, Title::DeviceRenamed, edit);
        let detail = gtk::Label::builder()
            .css_classes(["detail"])
            .xalign(0.0)
            .ellipsize(EllipsizeMode::End)
            .build();
        let texts = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .valign(gtk::Align::Center)
            .hexpand(true)
            .build();
        texts.append(&entry);
        texts.append(&detail);
        let remove = gtk::Button::builder()
            .icon_name("window-close-symbolic")
            .css_classes(["flat", "circular"])
            .tooltip_text(fl!("device-remove-hint"))
            .valign(gtk::Align::Center)
            .build();
        remove.update_property(&[Property::Label(&fl!("device-remove"))]);

        let content = gtk::Box::builder().css_classes(["device"]).build();
        content.append(&bracket);
        content.append(&handle);
        content.append(&kind_symbol(kind));
        content.append(&texts);
        content.append(&remove);
        let root = gtk::ListBoxRow::builder().child(&content).build();
        // The list shows the tooltips of the row beside those of its parts.
        texts.set_tooltip_text(Some(id));

        let this = self.this.clone();
        let removed = id.to_owned();
        remove.connect_clicked(move |_| {
            if let Some(chosen) = this.upgrade() {
                chosen.tell(Event::Remove(removed.clone()));
            }
        });
        let left = root.clone();
        entry.connect_activate(move |_| {
            left.grab_focus();
        });
        root.add_controller(self.keys(id, &root));
        root.add_controller(self.drag_source(id));
        Row {
            id: id.to_owned(),
            kind,
            name: RefCell::default(),
            root,
            entry,
            input,
            detail,
            bracket,
        }
    }

    fn keys(&self, id: &str, row: &gtk::ListBoxRow) -> gtk::EventControllerKey {
        use gdk::{Key, ModifierType};
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let (this, id, row) = (self.this.clone(), id.to_owned(), row.downgrade());
        keys.connect_key_pressed(move |_, key, _, modifiers| {
            let (Some(chosen), Some(row)) = (this.upgrade(), row.upgrade()) else {
                return glib::Propagation::Proceed;
            };
            let relevant =
                ModifierType::ALT_MASK | ModifierType::CONTROL_MASK | ModifierType::SHIFT_MASK;
            let modifiers = modifiers & relevant;
            if modifiers == ModifierType::ALT_MASK {
                let way = match key {
                    Key::Up | Key::KP_Up => Way::Up,
                    Key::Down | Key::KP_Down => Way::Down,
                    Key::Home | Key::KP_Home => Way::Top,
                    Key::End | Key::KP_End => Way::Bottom,
                    _ => return glib::Propagation::Proceed,
                };
                chosen.tell(Event::Move(id.clone(), way));
                return glib::Propagation::Stop;
            }
            if !modifiers.is_empty() {
                return glib::Propagation::Proceed;
            }
            // The other keys are for the name while that is being edited.
            match key {
                Key::Delete | Key::KP_Delete if row.is_focus() => {
                    chosen.tell(Event::Remove(id.clone()));
                }
                Key::F2 => chosen.edit(&row),
                Key::Escape if !row.is_focus() => {
                    row.grab_focus();
                }
                _ => return glib::Propagation::Proceed,
            }
            glib::Propagation::Stop
        });
        keys
    }

    fn drag_source(&self, id: &str) -> gtk::DragSource {
        let drag = gtk::DragSource::builder()
            .actions(gdk::DragAction::MOVE)
            .build();
        let value = DeviceDrag(id.to_owned()).to_value();
        drag.connect_prepare(move |_, _, _| Some(gdk::ContentProvider::for_value(&value)));
        let (this, id) = (self.this.clone(), id.to_owned());
        drag.connect_drag_begin(move |_, drag| {
            if let Some(chosen) = this.upgrade() {
                chosen.set_dragged(Some(&id));
                chosen.show_at_pointer(&id, drag);
            }
        });
        let this = self.this.clone();
        drag.connect_drag_end(move |_, _, _| {
            if let Some(chosen) = this.upgrade() {
                chosen.set_dragged(None);
                chosen.leave();
            }
        });
        drag
    }

    /// Only its symbol and name, so that the list below can still be read.
    fn show_at_pointer(&self, id: &str, drag: &gdk::Drag) {
        let rows = self.rows.borrow();
        let Some(row) = rows.iter().find(|row| row.id == id) else {
            return;
        };
        let content = gtk::Box::builder().css_classes(["dragged-device"]).build();
        content.append(&kind_symbol(row.kind));
        content.append(&gtk::Label::new(Some(&row.name.borrow())));
        gtk::DragIcon::for_drag(drag).set_child(Some(&content));
        // Beside the pointer, and not below it.
        drag.set_hotspot(-10, 16);
    }

    fn set_dragged(&self, id: Option<&str>) {
        self.dragged.replace(id.map(str::to_owned));
        for row in &*self.rows.borrow() {
            set_class(&row.root, "dragged", Some(row.id.as_str()) == id);
        }
    }

    /// On what can be seen of the list, so that the pointer stays where it is
    /// while the list moves below it.
    fn drop_target(&self) -> gtk::DropTarget {
        let target = gtk::DropTarget::new(DeviceDrag::static_type(), gdk::DragAction::MOVE);
        let this = self.this.clone();
        target.connect_motion(move |_, _, y| {
            if let Some(chosen) = this.upgrade() {
                chosen.hover(y);
            }
            gdk::DragAction::MOVE
        });
        let this = self.this.clone();
        target.connect_leave(move |_| {
            if let Some(chosen) = this.upgrade() {
                chosen.leave();
            }
        });
        let this = self.this.clone();
        target.connect_drop(move |_, value, _, y| {
            let (Some(chosen), Ok(drag)) = (this.upgrade(), value.get::<DeviceDrag>()) else {
                return false;
            };
            let gap = chosen.gap(y);
            chosen.leave();
            if let Some(gap) = gap {
                chosen.tell(Event::Drop(drag.0, gap));
            }
            true
        });
        target
    }

    /// Marks where the dragged device would go, and moves the list if there is
    /// more in that direction.
    fn hover(&self, y: f64) {
        self.pointer.set(Some(y));
        self.mark(self.gap(y));
        if self.pull() == 0.0 || self.is_scrolling.replace(true) {
            return;
        }
        let this = self.this.clone();
        let last = Cell::new(None::<i64>);
        self.scroller.add_tick_callback(move |_, clock| {
            let now = clock.frame_time();
            let passed = last.replace(Some(now)).map_or(0, |last| now - last);
            let goes_on = this
                .upgrade()
                .is_some_and(|chosen| chosen.scroll(passed as f64 / 1e6));
            if goes_on {
                glib::ControlFlow::Continue
            } else {
                glib::ControlFlow::Break
            }
        });
    }

    /// In which direction and how fast the list moves.
    fn pull(&self) -> f64 {
        let height = f64::from(self.scroller.height());
        self.pointer
            .get()
            .map_or(0.0, |y| rules::edge_speed(y, height, EDGE))
    }

    /// Moves on for this many seconds. `false` at the end.
    fn scroll(&self, seconds: f64) -> bool {
        let pull = self.pull();
        if pull == 0.0 {
            self.is_scrolling.set(false);
            return false;
        }
        let place = self.scroller.vadjustment();
        place.set_value(place.value() + pull * SPEED * seconds);
        if let Some(y) = self.pointer.get() {
            self.mark(self.gap(y));
        }
        true
    }

    fn leave(&self) {
        self.pointer.set(None);
        self.mark(None);
    }

    /// The gap at this height of the visible part.
    fn gap(&self, y: f64) -> Option<Gap> {
        let point = graphene::Point::new(0.0, y as f32);
        let y = self.scroller.compute_point(&self.list, &point)?.y();
        let rows = self.rows.borrow();
        let bounds = rows.iter().map(|row| row.root.compute_bounds(&self.list));
        let middles = bounds.map(|bounds| bounds.map(|bounds| f64::from(bounds.center().y())));
        gap_at(f64::from(y), &middles.collect::<Option<Vec<_>>>()?)
    }

    fn mark(&self, gap: Option<Gap>) {
        let rows = self.rows.borrow();
        let dragged = self.dragged.borrow();
        let from = rows
            .iter()
            .position(|row| Some(&row.id) == dragged.as_ref());
        // Not where it would stay in its place.
        let gap = gap.filter(|gap| gap.landing(from).is_some());
        for (index, row) in rows.iter().enumerate() {
            let is_here = |is_behind| {
                gap == Some(Gap {
                    neighbour: index,
                    is_behind,
                })
            };
            set_class(&row.root, "insert-before", is_here(false));
            set_class(&row.root, "insert-behind", is_here(true));
        }
    }
}

impl Row {
    /// `name` is the one the deck has of its own, if any.
    fn show(&self, name: &str, description: &Description) {
        self.input.show(name);
        self.entry.set_placeholder_text(Some(&description.name));
        self.detail.set_label(&description.detail);
        set_class(&self.detail, "missing", description.is_missing);
        let name = if name.is_empty() {
            &description.name
        } else {
            name
        };
        let (kind, detail) = (kind_name(self.kind), &description.detail);
        let label = fl!("device-label", name = name, kind = kind, detail = detail);
        self.name.replace(name.to_owned());
        self.root.update_property(&[Property::Label(&label)]);
    }

    /// Whether it is the first or the second one of a pair.
    fn show_pair(&self, is_first: Option<bool>) {
        set_class(&self.bracket, "first", is_first == Some(true));
        set_class(&self.bracket, "second", is_first == Some(false));
        let text = is_first.map(|_| fl!("devices-pair"));
        self.bracket.set_tooltip_text(text.as_deref());
        match text {
            Some(text) => self.root.update_property(&[Property::Description(&text)]),
            None => self
                .root
                .reset_property(gtk::AccessibleProperty::Description),
        }
    }
}

/// What the keyboard can do with a device. Breaks only between two shortcuts.
fn shortcuts() -> String {
    let text = fl!("devices-hint");
    let shortcuts = text.split("   ").map(|text| text.replace(' ', "\u{a0}"));
    shortcuts.collect::<Vec<_>>().join("   ")
}

/// Above the first device that is not visible at first.
fn line() -> gtk::Box {
    let rule = || {
        gtk::Separator::builder()
            .hexpand(true)
            .valign(gtk::Align::Center)
            .build()
    };
    let line = gtk::Box::builder().css_classes(["swipe"]).build();
    line.append(&rule());
    line.append(&gtk::Label::new(Some(&fl!("devices-swipe"))));
    line.append(&rule());
    line
}
