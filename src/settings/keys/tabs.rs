//! The pages above the grid: choosing, naming, sorting and deleting them, and
//! taking keys that are dropped on them.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::time::Duration;

use gtk::accessible::{Property, State};
use gtk::prelude::*;
use gtk::{gdk, gio, glib};

use super::grid::KeyDrag;
use super::rules::{Gap, check_name, follow_page};
use crate::config::{MAX_KEYS, Page};
use crate::fl;
use crate::settings::area::{Access, Input};
use crate::settings::title::{Title, named};
use crate::ui::set_class;

/// How long a key has to be held over a page to open it.
const OPEN: Duration = Duration::from_millis(500);
/// What the menu does, as actions of the group `page`.
const RENAME: &str = "rename";
const LEFT: &str = "left";
const RIGHT: &str = "right";
const DELETE: &str = "delete";

/// What the user wants.
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    Show(usize),
    Add,
    /// So that the page has the second number afterwards.
    Move(usize, usize),
    Delete(usize),
    /// To the end of this page.
    Drop(KeyDrag, usize),
    /// Down to the keys.
    Leave,
}

/// A page on its way to another place.
#[derive(Debug, Clone, PartialEq, glib::Boxed)]
#[boxed_type(name = "LedgeDeckPageDrag")]
struct PageDrag {
    from: usize,
    name: String,
}

pub struct Tabs {
    root: gtk::Box,
    strip: gtk::Box,
    viewport: gtk::Viewport,
    tabs: RefCell<Vec<Tab>>,
    current: Cell<usize>,
    actions: gio::SimpleActionGroup,
    menu: gio::Menu,
    /// The button with the menu, and the menu that is open at a tab.
    more: gtk::MenuButton,
    menu_at_tab: glib::WeakRef<gtk::PopoverMenu>,
    renaming: Renaming,
    /// Opens the page that a key is held over.
    timer: RefCell<Option<glib::SourceId>>,
    access: Access,
    handle: Box<dyn Fn(Event)>,
    this: Weak<Self>,
}

struct Tab {
    root: gtk::Box,
    label: gtk::Label,
    page: Page,
}

/// The field for the name of a page. What is typed counts at once, like
/// everywhere else.
struct Renaming {
    popover: gtk::Popover,
    entry: gtk::Entry,
    input: Input,
    /// `None` while it is closed.
    page: Rc<Cell<Option<usize>>>,
}

impl Renaming {
    fn new(access: &Access) -> Self {
        let entry = gtk::Entry::builder().width_chars(24).build();
        entry.update_property(&[Property::Label(&fl!("page-name"))]);
        let page: Rc<Cell<Option<usize>>> = Rc::default();
        let number = page.clone();
        let input = Input::new(access, &entry, Title::PageRenamed, move |config, text| {
            let page = number.get().and_then(|page| config.pages.get_mut(page));
            let page = page.ok_or_else(|| fl!("page-gone"))?;
            page.name = check_name(text)?;
            Ok(())
        });
        let title = gtk::Label::builder()
            .label(fl!("page-name"))
            .css_classes(["caption-heading"])
            .xalign(0.0)
            .build();
        let content = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .css_classes(["rename"])
            .build();
        content.append(&title);
        content.append(&entry);
        let popover = gtk::Popover::builder().child(&content).build();
        let done = popover.clone();
        entry.connect_activate(move |_| done.popdown());
        Self {
            popover,
            entry,
            input,
            page,
        }
    }
}

impl Tabs {
    pub fn new(access: &Access, handle: impl Fn(Event) + 'static) -> Rc<Self> {
        let strip = gtk::Box::builder()
            .css_classes(["tabs"])
            .accessible_role(gtk::AccessibleRole::TabList)
            .build();
        strip.update_property(&[Property::Label(&fl!("page-list"))]);
        let viewport = gtk::Viewport::builder()
            .child(&strip)
            .scroll_to_focus(true)
            .build();
        let scroller = gtk::ScrolledWindow::builder()
            .child(&viewport)
            .hscrollbar_policy(gtk::PolicyType::External)
            .vscrollbar_policy(gtk::PolicyType::Never)
            .propagate_natural_width(true)
            .build();
        let add = gtk::Button::builder()
            .icon_name("list-add-symbolic")
            .css_classes(["flat"])
            .tooltip_text(fl!("page-add"))
            .valign(gtk::Align::Center)
            .build();
        add.update_property(&[Property::Label(&fl!("page-add"))]);
        let menu = menu();
        let more = gtk::MenuButton::builder()
            .icon_name("view-more-symbolic")
            .menu_model(&menu)
            .css_classes(["flat"])
            .tooltip_text(fl!("page-edit-hint"))
            .hexpand(true)
            .halign(gtk::Align::End)
            .valign(gtk::Align::Center)
            .build();
        more.update_property(&[Property::Label(&fl!("page-edit"))]);
        let root = gtk::Box::builder().css_classes(["pages"]).build();
        root.append(&scroller);
        root.append(&add);
        root.append(&more);

        let tabs = Rc::new_cyclic(|this| Self {
            root,
            strip,
            viewport,
            tabs: RefCell::default(),
            current: Cell::new(0),
            actions: gio::SimpleActionGroup::new(),
            menu,
            more,
            menu_at_tab: glib::WeakRef::new(),
            renaming: Renaming::new(access),
            timer: RefCell::default(),
            access: access.clone(),
            handle: Box::new(handle),
            this: this.clone(),
        });
        tabs.connect(&add);
        tabs
    }

    pub fn widget(&self) -> &gtk::Box {
        &self.root
    }

    pub fn show(&self, pages: &[Page], current: usize) {
        self.close_outdated(pages, current);
        let has_moved = self.current.replace(current) != current;
        while self.tabs.borrow().len() > pages.len() {
            let tab = self.tabs.borrow_mut().pop().expect("more than none");
            let popover = &self.renaming.popover;
            if popover.is_ancestor(&tab.root) {
                popover.popdown();
                popover.unparent();
            }
            self.strip.remove(&tab.root);
        }
        for (index, page) in pages.iter().enumerate() {
            if self.tabs.borrow().len() == index {
                let tab = self.new_tab(index);
                self.strip.append(&tab.root);
                self.tabs.borrow_mut().push(tab);
            }
            self.tabs.borrow_mut()[index].show(page, index == current);
        }
        let tabs = self.tabs.borrow();
        let tab = &tabs[current];
        // Not if it is in the field for the name, where somebody is typing.
        let has_focus = tabs.iter().any(|tab| tab.root.is_focus());
        // The focus must have somewhere to go before it loses its place.
        tab.root.set_focusable(true);
        if has_focus {
            tab.root.grab_focus();
        }
        for (index, tab) in tabs.iter().enumerate() {
            tab.root.set_focusable(index == current);
        }
        if has_moved {
            let (viewport, tab) = (self.viewport.clone(), tab.root.clone());
            // A new one has no place yet.
            glib::idle_add_local_once(move || {
                if tab.is_ancestor(&viewport) {
                    viewport.scroll_to(&tab, None);
                }
            });
        }
        let renamed = self.renaming.page.get();
        if let Some(page) = renamed.and_then(|page| pages.get(page)) {
            self.renaming.input.show(&page.name);
        }
        for (action, is_possible) in [
            (RENAME, true),
            (LEFT, current > 0),
            (RIGHT, current + 1 < pages.len()),
            (DELETE, pages.len() > 1),
        ] {
            let action = self.actions.lookup_action(action);
            if let Some(action) = action.and_downcast::<gio::SimpleAction>() {
                action.set_enabled(is_possible);
            }
        }
    }

    /// What is open for one page must not go on with another one that has come to
    /// its place.
    fn close_outdated(&self, pages: &[Page], current: usize) {
        if self.access.is_typing() {
            return;
        }
        let tabs = self.tabs.borrow();
        let before: Vec<Page> = tabs.iter().map(|tab| tab.page.clone()).collect();
        drop(tabs);
        let is_still_there = |page| follow_page(&before, pages, page) == Some(page);
        let renamed = self.renaming.page.get();
        if let Some(page) = renamed.filter(|page| !is_still_there(*page)) {
            self.renaming.popover.popdown();
            let name = before.get(page).map_or("", |page| &page.name);
            self.access
                .leave_gone(&self.root, named!("gone-page", name));
        }
        let shown = self.current.get();
        if shown != current || !is_still_there(shown) {
            self.more.popdown();
            if let Some(menu) = self.menu_at_tab.upgrade() {
                menu.popdown();
            }
        }
    }

    pub fn focus(&self) {
        if let Some(tab) = self.tabs.borrow().get(self.current.get()) {
            tab.root.grab_focus();
        }
    }

    /// Lets the user name the current page.
    pub fn rename(&self) {
        let tabs = self.tabs.borrow();
        let Some(tab) = tabs.get(self.current.get()) else {
            return;
        };
        let Renaming {
            popover,
            entry,
            input,
            page,
        } = &self.renaming;
        if popover.parent().as_ref() != Some(tab.root.upcast_ref()) {
            if popover.parent().is_some() {
                popover.unparent();
            }
            popover.set_parent(&tab.root);
        }
        page.set(Some(self.current.get()));
        input.show(&tab.page.name);
        popover.popup();
        entry.grab_focus();
    }

    fn tell(&self, event: Event) {
        (self.handle)(event);
    }

    fn connect(&self, add: &gtk::Button) {
        let this = self.this.clone();
        add.connect_clicked(move |_| {
            if let Some(tabs) = this.upgrade() {
                tabs.tell(Event::Add);
            }
        });
        for name in [RENAME, LEFT, RIGHT, DELETE] {
            let action = gio::SimpleAction::new(name, None);
            let this = self.this.clone();
            action.connect_activate(move |_, _| {
                if let Some(tabs) = this.upgrade() {
                    tabs.act(name);
                }
            });
            self.actions.add_action(&action);
        }
        self.root.insert_action_group("page", Some(&self.actions));

        let keys = gtk::EventControllerKey::new();
        let this = self.this.clone();
        keys.connect_key_pressed(move |_, key, _, modifiers| {
            let is_handled = this
                .upgrade()
                .is_some_and(|tabs| tabs.press(key, modifiers));
            if is_handled {
                glib::Propagation::Stop
            } else {
                glib::Propagation::Proceed
            }
        });
        self.strip.add_controller(keys);
        self.strip.add_controller(self.drop_page());

        let this = self.this.clone();
        self.renaming.popover.connect_closed(move |_| {
            // An invalid text is not worth keeping where nobody sees it.
            if let Some(tabs) = this.upgrade() {
                let page = tabs.renaming.page.take();
                let all = tabs.tabs.borrow();
                if let Some(tab) = page.and_then(|page| all.get(page)) {
                    tabs.renaming.input.show(&tab.page.name);
                }
            }
        });
    }

    fn act(&self, action: &str) {
        let current = self.current.get();
        match action {
            RENAME => self.rename(),
            LEFT if current > 0 => self.tell(Event::Move(current, current - 1)),
            RIGHT if current + 1 < self.tabs.borrow().len() => {
                self.tell(Event::Move(current, current + 1));
            }
            DELETE => self.tell(Event::Delete(current)),
            _ => {}
        }
    }

    fn press(&self, key: gdk::Key, modifiers: gdk::ModifierType) -> bool {
        use gdk::{Key, ModifierType};
        // Not for what is typed in the field for the name.
        if self.renaming.popover.is_visible() {
            return false;
        }
        let relevant =
            ModifierType::ALT_MASK | ModifierType::CONTROL_MASK | ModifierType::SHIFT_MASK;
        let modifiers = modifiers & relevant;
        let (current, last) = (self.current.get(), self.tabs.borrow().len() - 1);
        match (modifiers, key) {
            (ModifierType::ALT_MASK, Key::Left | Key::KP_Left) => self.act(LEFT),
            (ModifierType::ALT_MASK, Key::Right | Key::KP_Right) => self.act(RIGHT),
            (ModifierType::SHIFT_MASK, Key::F10) => self.pop_up_menu(),
            (modifiers, key) if modifiers.is_empty() => match key {
                Key::Left | Key::KP_Left => self.tell(Event::Show(current.saturating_sub(1))),
                Key::Right | Key::KP_Right => self.tell(Event::Show((current + 1).min(last))),
                Key::Home | Key::KP_Home => self.tell(Event::Show(0)),
                Key::End | Key::KP_End => self.tell(Event::Show(last)),
                Key::Down | Key::KP_Down | Key::Return | Key::KP_Enter | Key::space => {
                    self.tell(Event::Leave);
                }
                Key::F2 => self.rename(),
                Key::Delete | Key::KP_Delete => self.act(DELETE),
                Key::Menu => self.pop_up_menu(),
                _ => return false,
            },
            _ => return false,
        }
        true
    }

    fn pop_up_menu(&self) {
        let tabs = self.tabs.borrow();
        let Some(tab) = tabs.get(self.current.get()) else {
            return;
        };
        let menu = gtk::PopoverMenu::from_model(Some(&self.menu));
        menu.set_parent(&tab.root);
        menu.connect_closed(|menu| {
            let menu = menu.clone();
            // Only after the chosen action has run.
            glib::idle_add_local_once(move || menu.unparent());
        });
        self.menu_at_tab.set(Some(&menu));
        menu.popup();
    }

    fn new_tab(&self, index: usize) -> Tab {
        let label = gtk::Label::new(None);
        let root = gtk::Box::builder()
            .css_classes(["tab"])
            .accessible_role(gtk::AccessibleRole::Tab)
            .build();
        root.append(&label);

        let click = gtk::GestureClick::builder().button(0).build();
        let this = self.this.clone();
        click.connect_pressed(move |click, count, _, _| {
            let Some(tabs) = this.upgrade() else {
                return;
            };
            let button = click.current_button();
            if button != gdk::BUTTON_PRIMARY && button != gdk::BUTTON_SECONDARY {
                return;
            }
            tabs.tell(Event::Show(index));
            tabs.focus();
            if button == gdk::BUTTON_SECONDARY {
                tabs.pop_up_menu();
            } else if count == 2 {
                tabs.rename();
            }
        });
        root.add_controller(click);

        let drag = gtk::DragSource::builder()
            .actions(gdk::DragAction::MOVE)
            .build();
        let this = self.this.clone();
        drag.connect_prepare(move |drag, x, y| {
            let tabs = this.upgrade()?;
            let tabs = tabs.tabs.borrow();
            let tab = tabs.get(index)?;
            let picture = gtk::WidgetPaintable::new(Some(&tab.root)).current_image();
            drag.set_icon(Some(&picture), x as i32, y as i32);
            let value = PageDrag {
                from: index,
                name: tab.page.name.clone(),
            };
            Some(gdk::ContentProvider::for_value(&value.to_value()))
        });
        root.add_controller(drag);
        root.add_controller(self.drop_key(index));
        Tab {
            root,
            label,
            page: Page {
                name: String::new(),
                keys: Vec::new(),
            },
        }
    }

    /// Opens the page after a moment, or takes the key.
    fn drop_key(&self, index: usize) -> gtk::DropTarget {
        let target = gtk::DropTarget::new(KeyDrag::static_type(), gdk::DragAction::MOVE);
        target.set_preload(true);
        let this = self.this.clone();
        target.connect_enter(move |_, _, _| {
            if let Some(tabs) = this.upgrade() {
                tabs.open_later(index);
            }
            gdk::DragAction::MOVE
        });
        let this = self.this.clone();
        target.connect_motion(move |target, _, _| {
            let drag = target.value().and_then(|value| value.get::<KeyDrag>().ok());
            let from = drag.map(|drag| drag.from.page);
            match this.upgrade() {
                Some(tabs) if tabs.hover_key(index, from) => gdk::DragAction::MOVE,
                _ => gdk::DragAction::empty(),
            }
        });
        let this = self.this.clone();
        target.connect_leave(move |_| {
            if let Some(tabs) = this.upgrade() {
                tabs.leave_key(index);
            }
        });
        let this = self.this.clone();
        target.connect_drop(move |_, value, _, _| {
            let (Some(tabs), Ok(drag)) = (this.upgrade(), value.get::<KeyDrag>()) else {
                return false;
            };
            tabs.leave_key(index);
            tabs.tell(Event::Drop(drag, index));
            true
        });
        target
    }

    fn open_later(&self, index: usize) {
        let this = self.this.clone();
        let timer = glib::timeout_add_local_once(OPEN, move || {
            if let Some(tabs) = this.upgrade() {
                tabs.timer.take();
                tabs.tell(Event::Show(index));
            }
        });
        self.set_timer(Some(timer));
    }

    /// Whether this page takes a key from the page `from`.
    fn hover_key(&self, index: usize, from: Option<usize>) -> bool {
        let tabs = self.tabs.borrow();
        let Some(tab) = tabs.get(index) else {
            return false;
        };
        let takes_it = from != Some(index) && tab.page.keys.len() < MAX_KEYS;
        set_class(&tab.root, "drop", takes_it);
        takes_it
    }

    fn leave_key(&self, index: usize) {
        self.set_timer(None);
        if let Some(tab) = self.tabs.borrow().get(index) {
            set_class(&tab.root, "drop", false);
        }
    }

    fn set_timer(&self, timer: Option<glib::SourceId>) {
        if let Some(earlier) = self.timer.replace(timer) {
            earlier.remove();
        }
    }

    /// Pages that are dropped between others.
    fn drop_page(&self) -> gtk::DropTarget {
        let target = gtk::DropTarget::new(PageDrag::static_type(), gdk::DragAction::MOVE);
        target.set_preload(true);
        let this = self.this.clone();
        target.connect_motion(move |target, x, _| {
            let drag = target
                .value()
                .and_then(|value| value.get::<PageDrag>().ok());
            if let (Some(tabs), Some(drag)) = (this.upgrade(), drag) {
                let gap = tabs.gap(x);
                tabs.mark(gap.filter(|gap| gap.landing(Some(drag.from)).is_some()));
            }
            gdk::DragAction::MOVE
        });
        let this = self.this.clone();
        target.connect_leave(move |_| {
            if let Some(tabs) = this.upgrade() {
                tabs.mark(None);
            }
        });
        let this = self.this.clone();
        target.connect_drop(move |_, value, x, _| {
            let (Some(tabs), Ok(drag)) = (this.upgrade(), value.get::<PageDrag>()) else {
                return false;
            };
            tabs.take_page(&drag, x);
            true
        });
        target
    }

    fn take_page(&self, drag: &PageDrag, x: f64) {
        self.mark(None);
        // The file may have changed since.
        let is_same = |tab: &Tab| tab.page.name == drag.name;
        let is_there = self.tabs.borrow().get(drag.from).is_some_and(is_same);
        let landing = self.gap(x).and_then(|gap| gap.landing(Some(drag.from)));
        if let Some(to) = landing.filter(|_| is_there) {
            self.tell(Event::Move(drag.from, to));
        }
    }

    /// Beside the tab that is nearest to this point.
    fn gap(&self, x: f64) -> Option<Gap> {
        let tabs = self.tabs.borrow();
        let bounds = |tab: &Tab| tab.root.compute_bounds(&self.strip);
        let middle = |tab: &Tab| bounds(tab).map(|bounds| f64::from(bounds.center().x()));
        let before = tabs
            .iter()
            .position(|tab| middle(tab).is_some_and(|middle| x < middle));
        Some(match before {
            Some(neighbour) => Gap {
                neighbour,
                is_behind: false,
            },
            None => Gap {
                neighbour: tabs.len().checked_sub(1)?,
                is_behind: true,
            },
        })
    }

    fn mark(&self, gap: Option<Gap>) {
        for (index, tab) in self.tabs.borrow().iter().enumerate() {
            let is_here = |is_behind| {
                gap == Some(Gap {
                    neighbour: index,
                    is_behind,
                })
            };
            set_class(&tab.root, "insert-before", is_here(false));
            set_class(&tab.root, "insert-behind", is_here(true));
        }
    }
}

impl Tab {
    fn show(&mut self, page: &Page, is_current: bool) {
        if self.page != *page {
            self.page = page.clone();
            let name = page.name.trim();
            if name.is_empty() {
                self.label.set_label(&fl!("page-unnamed"));
            } else {
                self.label.set_label(name);
            }
        }
        set_class(&self.root, "selected", is_current);
        self.root.update_state(&[State::Selected(Some(is_current))]);
        self.root
            .update_property(&[Property::Label(&self.label.label())]);
    }
}

fn menu() -> gio::Menu {
    let menu = gio::Menu::new();
    let (first, last) = (gio::Menu::new(), gio::Menu::new());
    for (section, label, action, keys) in [
        (&first, fl!("page-rename"), RENAME, "F2"),
        (&first, fl!("page-left"), LEFT, "<Alt>Left"),
        (&first, fl!("page-right"), RIGHT, "<Alt>Right"),
        (&last, fl!("button-delete"), DELETE, "Delete"),
    ] {
        let item = gio::MenuItem::new(Some(&label), Some(&format!("page.{action}")));
        // Only shown; the tabs listen for them themselves.
        item.set_attribute_value("accel", Some(&keys.to_variant()));
        section.append_item(&item);
    }
    menu.append_section(None, &first);
    menu.append_section(None, &last);
    menu
}
