//! The area "Keys": the pages of the deck, their keys and what they do.
//!
//! [`rules`] and [`choices`] decide, [`tabs`], [`grid`] and [`editor`] only show
//! the result and tell what the user wants. This file is between them.

mod add;
pub mod apps;
mod choices;
pub mod command;
mod editor;
mod field;
mod grid;
mod icons;
mod path;
pub(super) mod rules;
mod slot;
mod tabs;

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use adw::prelude::*;
use gtk::accessible::Property;
use gtk::{gio, glib};
use libadwaita as adw;

use self::apps::Apps;
use self::editor::Editor;
use self::grid::{Board, KeyDrag, Shown};
use self::rules::{Choice, Direction, Gap, Origin, Place};
use self::tabs::Tabs;
use super::area::{Access, Area};
use super::title::{Title, named};
use crate::config::{Config, Key, MAX_KEYS, Page};
use crate::fl;

/// Installing a program changes several files.
const SETTLED: std::time::Duration = std::time::Duration::from_millis(500);

const EDITOR: i32 = 284;
/// Up to this width of the area the editor is a little narrower.
const NARROW: i32 = 860;
const NARROW_EDITOR: i32 = 260;
/// What the area needs. The smallest window has more.
const MIN_WIDTH: i32 = 680;
const MIN_HEIGHT: i32 = 300;

pub fn build(access: Access) -> Rc<dyn Area> {
    Keys::new(access)
}

struct Keys {
    root: gtk::Widget,
    access: Access,
    tabs: Rc<Tabs>,
    board: Board,
    /// How many keys the page has.
    count: gtk::Label,
    editor: Editor,
    theme: gtk::IconTheme,
    apps: RefCell<Rc<Apps>>,
    /// Tells when programs come and go, as long as it exists.
    _monitor: gio::AppInfoMonitor,
    /// The selected key, or the place where a new one would come.
    place: Rc<Cell<Place>>,
    /// What was shown last, to see what has changed since.
    shown: RefCell<Option<Config>>,
    /// The next change is one of this area, which knows what to select.
    is_own: Cell<bool>,
    this: Weak<Self>,
}

impl Area for Keys {
    fn widget(&self) -> gtk::Widget {
        self.root.clone()
    }

    fn refresh(&self, config: &Config) {
        let old = self.shown.replace(Some(config.clone()));
        if let Some(old) = old {
            let is_editing = self.editor.has_focus();
            let origin = if self.is_own.get() || self.access.is_typing() {
                Origin::Here
            } else {
                Origin::Elsewhere { is_editing }
            };
            let (place, is_same) = rules::selection(&old, config, self.place.get(), origin);
            if is_editing && !is_same {
                // What is being typed is not for the key that is shown now.
                let key = rules::key(&old, self.place.get());
                let gone = named!("gone-key", key.map_or("", |key| &key.label));
                if !self.access.leave_gone(&self.root, gone) {
                    self.board.focus_selected();
                }
            }
            self.place.set(place);
        }
        self.show(config);
    }
}

impl Keys {
    fn new(access: Access) -> Rc<Self> {
        let monitor = gio::AppInfoMonitor::get();
        let keys = Rc::new_cyclic(|this: &Weak<Self>| {
            let theme = icons::theme();
            let place = Rc::new(Cell::new(Place::default()));
            let tell = |handle: fn(&Self, tabs::Event)| {
                let this = this.clone();
                move |event| {
                    if let Some(keys) = this.upgrade() {
                        handle(&keys, event);
                    }
                }
            };
            let tabs = Tabs::new(&access, tell(Self::on_page));
            let handle = this.clone();
            let board = Board::new(theme.clone(), move |event| {
                if let Some(keys) = handle.upgrade() {
                    keys.on_key(event);
                }
            });
            let handle = this.clone();
            let editor = Editor::new(&access, theme.clone(), place.clone(), move |event| {
                if let Some(keys) = handle.upgrade() {
                    keys.on_editor(event);
                }
            });
            let count = gtk::Label::builder().xalign(0.0).build();
            let root = layout(&tabs, &board, &count, &editor);
            Self {
                root,
                access,
                tabs,
                board,
                count,
                editor,
                theme,
                apps: RefCell::new(Rc::new(Apps::installed())),
                _monitor: monitor.clone(),
                place,
                shown: RefCell::default(),
                is_own: Cell::new(false),
                this: this.clone(),
            }
        });
        let this = keys.this.clone();
        let is_waiting = Rc::new(Cell::new(false));
        monitor.connect_changed(move |_| {
            if is_waiting.replace(true) {
                return;
            }
            let (this, is_waiting) = (this.clone(), is_waiting.clone());
            glib::timeout_add_local_once(SETTLED, move || {
                is_waiting.set(false);
                if let Some(keys) = this.upgrade() {
                    keys.apps.replace(Rc::new(Apps::installed()));
                    keys.show_again();
                }
            });
        });
        keys
    }

    fn apps(&self) -> Rc<Apps> {
        self.apps.borrow().clone()
    }

    /// Shows the selected page and key, or the nearest that exist.
    fn show(&self, config: &Config) {
        let mut place = self.place.get();
        place.page = place.page.min(config.pages.len().saturating_sub(1));
        let Some(page) = config.pages.get(place.page) else {
            return;
        };
        let last = page.keys.len().min(MAX_KEYS - 1);
        place.key = place.key.min(last);
        self.place.set(place);

        let apps = self.apps();
        let describe = |key: &Key| choices::describe(&key.action, &apps);
        let shown: Vec<_> = page
            .keys
            .iter()
            .map(|key| Shown {
                key,
                problem: describe(key).problem,
            })
            .collect();
        self.tabs.show(&config.pages, place.page);
        self.board.show_page(place.page, &shown, place.key);
        let name = named!("keys-of-page", &page.name);
        self.board.update_property(&[Property::Label(&name)]);
        let count = fl!("keys-count", count = page.keys.len(), most = MAX_KEYS);
        self.count.set_label(&count);
        match page.keys.get(place.key) {
            Some(key) => self.editor.show(Some((key, &describe(key)))),
            None => self.editor.show(None),
        }
    }

    fn show_again(&self) {
        self.show(&self.access.config());
    }

    fn select(&self, place: Place) {
        self.place.set(place);
        self.show_again();
    }

    /// The first key of this page, if it is another one.
    fn show_page(&self, page: usize) {
        if page != self.place.get().page {
            self.select(Place { page, key: 0 });
        }
    }

    /// Changes the configuration by one of the rules. If that is not possible,
    /// the user is told why.
    fn change<T>(
        &self,
        rule: impl FnOnce(&mut Config) -> Result<T, String>,
        title: impl FnOnce(&T) -> Title,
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
        let is_done = self.access.change(title(&result), |old| *old = config);
        self.is_own.set(false);
        is_done.then_some(result)
    }

    fn selected(&self) -> Option<Key> {
        rules::key(&self.access.config(), self.place.get()).cloned()
    }

    fn on_key(&self, event: grid::Event) {
        let place = self.place.get();
        match event {
            grid::Event::Select(key) => self.select(Place { key, ..place }),
            grid::Event::Edit => self.editor.focus_name(),
            grid::Event::Add => self.add(),
            grid::Event::Move(direction) => self.move_by(direction),
            grid::Event::MoveToPage(by) => {
                // At the edge there is no further page.
                let pages = self.access.config().pages.len();
                let page = place.page.checked_add_signed(by);
                if let Some(page) = page.filter(|page| *page < pages) {
                    self.move_to_end(place, page);
                }
            }
            grid::Event::Duplicate => self.duplicate(),
            grid::Event::Delete => self.delete(),
            grid::Event::Drop(drag, gap) => self.drop(&drag, gap),
        }
    }

    fn on_page(&self, event: tabs::Event) {
        match event {
            tabs::Event::Show(page) => self.show_page(page),
            tabs::Event::Add => {
                let title = |_: &usize| Title::PageAdded;
                if let Some(page) = self.change(|config| Ok(rules::add_page(config)), title) {
                    self.select(Place { page, key: 0 });
                    self.tabs.rename();
                }
            }
            tabs::Event::Move(from, to) => {
                let name = self.page_name(from);
                let title = |_: &()| Title::PageMoved(name);
                let rule = |config: &mut Config| rules::move_page(config, from, to);
                if self.change(rule, title).is_some() {
                    self.select(Place { page: to, key: 0 });
                    self.tabs.focus();
                }
            }
            tabs::Event::Delete(page) => {
                let deleted = |page: &Page| Title::PageDeleted(page.name.clone());
                let title = |(page, _): &(_, usize)| deleted(page);
                let rule = |config: &mut Config| rules::delete_page(config, page);
                if let Some((page, next)) = self.change(rule, title) {
                    self.select(Place { page: next, key: 0 });
                    self.tabs.focus();
                    self.access.toast_undo(&deleted(&page).text());
                }
            }
            tabs::Event::Drop(drag, page) => {
                if self.is_still_there(&drag) {
                    self.move_to_end(drag.from, page);
                }
            }
            tabs::Event::Leave => self.board.focus_selected(),
        }
    }

    fn on_editor(&self, event: editor::Event) {
        let place = self.place.get();
        match event {
            editor::Event::ChooseIcon => self.choose_icon(),
            editor::Event::ChooseAction => {
                if let Some(key) = self.selected() {
                    self.choose_action(&key);
                }
            }
            editor::Event::Hold(hold) => {
                let config = self.access.config();
                // Also comes when another key is shown.
                if rules::key(&config, place).is_some_and(|key| key.hold != hold) {
                    let rule = |config: &mut Config| {
                        config.pages[place.page].keys[place.key].hold = hold;
                        Ok(())
                    };
                    let title = if hold { Title::KeyHold } else { Title::KeyTap };
                    self.change(rule, |()| title);
                }
            }
            editor::Event::Duplicate => {
                self.duplicate();
                self.board.focus_selected();
            }
            editor::Event::Delete => {
                self.delete();
                self.board.focus_selected();
            }
        }
    }

    fn page_name(&self, page: usize) -> String {
        let config = self.access.config();
        let name = config.pages.get(page).map(|page| page.name.clone());
        name.unwrap_or_default()
    }

    fn add(&self) {
        let (seen, page) = (self.access.config(), self.place.get().page);
        let this = self.this.clone();
        add::choose(&self.root, self.apps(), &self.theme, None, move |choice| {
            if let Some(keys) = this.upgrade() {
                let title = Title::KeyAdded(choice.label.clone());
                let rule = |config: &mut Config| rules::add_key_since(config, &seen, page, choice);
                if let Some(place) = keys.change(rule, |_| title) {
                    keys.select(place);
                    keys.board.focus_selected();
                }
            }
        });
    }

    fn choose_action(&self, key: &Key) {
        let (seen, place) = (self.access.config(), self.place.get());
        let this = self.this.clone();
        let done = move |mut choice: Choice| {
            if let Some(keys) = this.upgrade() {
                let apps = keys.apps();
                keys.change_key(&seen, place, Title::KeyChanged, |key| {
                    choices::keep_arguments(&mut choice, &key.action, &apps);
                    rules::change_action(key, choice);
                });
            }
        };
        add::choose(
            &self.root,
            self.apps(),
            &self.theme,
            Some(&key.action),
            done,
        );
    }

    fn choose_icon(&self) {
        let Some(key) = self.selected() else {
            return;
        };
        let (seen, place) = (self.access.config(), self.place.get());
        let this = self.this.clone();
        let done = move |icon| {
            if let Some(keys) = this.upgrade() {
                keys.change_key(&seen, place, Title::KeyIcon, |key| key.icon = icon);
            }
        };
        icons::choose(&self.root, &self.apps(), &self.theme, &key.icon, done);
    }

    /// Changes a key that was chosen a while ago, when the configuration was still
    /// `seen`. `title` is for its name.
    fn change_key(
        &self,
        seen: &Config,
        place: Place,
        title: fn(String) -> Title,
        change: impl FnOnce(&mut Key),
    ) {
        let name = rules::key(seen, place).map(|key| key.label.clone());
        let title = |_: &Place| title(name.unwrap_or_default());
        let rule = |config: &mut Config| rules::change_key_since(config, seen, place, change);
        if let Some(place) = self.change(rule, title) {
            self.select(place);
        }
    }

    fn duplicate(&self) {
        let place = self.place.get();
        let name = self.selected().map(|key| key.label);
        let title = |_: &Place| Title::KeyDuplicated(name.unwrap_or_default());
        let rule = |config: &mut Config| rules::duplicate_key(config, place);
        if let Some(place) = self.change(rule, title) {
            self.select(place);
        }
    }

    fn delete(&self) {
        let place = self.place.get();
        let deleted = |key: &Key| Title::KeyDeleted(key.label.clone());
        let title = |(key, _): &(Key, _)| deleted(key);
        let rule = |config: &mut Config| rules::delete_key(config, place);
        if let Some((key, next)) = self.change(rule, title) {
            self.select(Place {
                key: next.unwrap_or_default(),
                ..place
            });
            self.access.toast_undo(&deleted(&key).text());
        }
    }

    fn move_by(&self, direction: Direction) {
        let place = self.place.get();
        let config = self.access.config();
        let count = config
            .pages
            .get(place.page)
            .map_or(0, |page| page.keys.len());
        let key = rules::step(count, place.key, direction);
        if key != place.key {
            self.move_key(place, Place { key, ..place });
        }
    }

    fn move_to_end(&self, from: Place, page: usize) {
        if from.page != page {
            let key = MAX_KEYS;
            self.move_key(from, Place { page, key });
        }
    }

    fn move_key(&self, from: Place, to: Place) {
        let key = rules::key(&self.access.config(), from).cloned();
        let name = key.map(|key| key.label).unwrap_or_default();
        let title = |_: &Place| Title::KeyMoved(name);
        let rule = |config: &mut Config| rules::move_key(config, from, to);
        if let Some(place) = self.change(rule, title) {
            self.select(place);
            self.board.focus_selected();
        }
    }

    fn is_still_there(&self, drag: &KeyDrag) -> bool {
        rules::key(&self.access.config(), drag.from) == Some(&drag.key)
    }

    fn drop(&self, drag: &KeyDrag, gap: Gap) {
        let page = self.place.get().page;
        let from = (drag.from.page == page).then_some(drag.from.key);
        if let Some(key) = gap.landing(from)
            && self.is_still_there(drag)
        {
            self.move_key(drag.from, Place { page, key });
        }
    }
}

/// What the keyboard can do with a key, below the grid: one line or two.
fn shortcuts() -> String {
    [fl!("keys-hint-move"), fl!("keys-hint-edit")]
        .map(|text| text.replace(' ', "\u{a0}"))
        .join("   ")
}

fn layout(tabs: &Tabs, board: &Board, count: &gtk::Label, editor: &Editor) -> gtk::Widget {
    let keys = gtk::Label::builder()
        .label(shortcuts())
        .xalign(1.0)
        .hexpand(true)
        .wrap(true)
        .build();
    let footer = gtk::Box::builder().css_classes(["below"]).build();
    footer.append(count);
    footer.append(&keys);
    let page = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .css_classes(["page-of-keys"])
        .hexpand(true)
        .build();
    page.append(tabs.widget());
    page.append(board);
    page.append(&footer);
    let editor = gtk::ScrolledWindow::builder()
        .child(editor.widget())
        .hscrollbar_policy(gtk::PolicyType::Never)
        .width_request(EDITOR)
        .build();
    let content = gtk::Box::builder().css_classes(["keys"]).build();
    content.append(&page);
    content.append(&editor);

    // In a small window the keys need the room more.
    let narrow = adw::Breakpoint::new(adw::BreakpointCondition::new_length(
        adw::BreakpointConditionLengthType::MaxWidth,
        f64::from(NARROW),
        adw::LengthUnit::Px,
    ));
    narrow.add_setter(&editor, "width-request", Some(&NARROW_EDITOR.to_value()));
    // The line needs all the width then.
    let vertical = gtk::Orientation::Vertical;
    narrow.add_setter(&footer, "orientation", Some(&vertical.to_value()));
    narrow.add_setter(&keys, "xalign", Some(&0f32.to_value()));
    let bin = adw::BreakpointBin::builder()
        .child(&content)
        .width_request(MIN_WIDTH)
        .height_request(MIN_HEIGHT)
        .build();
    bin.add_breakpoint(narrow);
    bin.upcast()
}
