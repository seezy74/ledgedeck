//! The middle zone: pages of keys, page dots and the message about a broken
//! configuration.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gtk::pango::EllipsizeMode;
use gtk::prelude::*;

use super::gesture::{Kind, Outcome};
use super::tile::{SIZE, Tile};
use super::touch::{PRESSED, TouchInput};
use super::{GAP, clear, debug};
use crate::config::{Action, ConfigError, Page};
use crate::fl;
use crate::state::{Command, KeyAction};

const COLUMNS: usize = 6;
const ROWS: i32 = 3;
/// Milliseconds.
const TURN: u32 = 180;

#[derive(Clone)]
pub struct Pages(Rc<Inner>);

struct Inner {
    root: gtk::Box,
    stack: gtk::Stack,
    dots: gtk::Box,
    notice: gtk::Box,
    reason: gtk::Label,
    touch: TouchInput,
    hide_deck: Box<dyn Fn()>,
    pages: RefCell<Vec<Page>>,
    current: Cell<usize>,
    /// Counts the sets of pages, so that a late failure of a replaced key does
    /// not mark the one now in its place.
    revision: Cell<u64>,
}

impl Pages {
    pub fn new(touch: TouchInput, hide_deck: impl Fn() + 'static) -> Self {
        let stack = gtk::Stack::builder()
            .transition_type(gtk::StackTransitionType::SlideLeftRight)
            .vexpand(false)
            .height_request(ROWS * SIZE + (ROWS - 1) * GAP)
            .build();

        let dots = gtk::Box::builder()
            .css_classes(["dots"])
            .hexpand(true)
            .halign(gtk::Align::Center)
            .valign(gtk::Align::Center)
            .build();
        let reason = gtk::Label::builder()
            .ellipsize(EllipsizeMode::End)
            .single_line_mode(true)
            // Keeps a long text from asking for more room than there is.
            .max_width_chars(1)
            .xalign(0.0)
            .hexpand(true)
            .build();
        let notice = gtk::Box::builder()
            .css_classes(["notice"])
            .hexpand(true)
            .visible(false)
            .build();
        notice.append(&gtk::Image::from_icon_name("dialog-warning-symbolic"));
        notice.append(&reason);
        // Side by side, so that the message ends before the dots begin.
        let footer = gtk::Box::builder()
            .css_classes(["footer"])
            .vexpand(true)
            .build();
        footer.append(&notice);
        footer.append(&dots);

        let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
        root.append(&stack);
        root.append(&footer);

        let pages = Self(Rc::new(Inner {
            root,
            stack,
            dots,
            notice,
            reason,
            touch,
            hide_deck: Box::new(hide_deck),
            pages: RefCell::default(),
            current: Cell::default(),
            revision: Cell::default(),
        }));
        let inner = Rc::downgrade(&pages.0);
        let turn = move |outcome| {
            if let (Outcome::SwipePage(by), Some(inner)) = (outcome, inner.upgrade()) {
                inner.turn(by);
            }
            None
        };
        pages.0.touch.add_target(&pages.0.root, Kind::Page, turn);
        pages
    }

    pub fn widget(&self) -> &gtk::Box {
        &self.0.root
    }

    pub fn is_empty(&self) -> bool {
        self.0.pages.borrow().is_empty()
    }

    /// Shows these pages, staying on the current one if it still exists.
    pub fn set_pages(&self, pages: Vec<Page>) {
        let inner = &self.0;
        if *inner.pages.borrow() == pages {
            return;
        }
        // The finger may be on a key that is about to change its meaning.
        inner.touch.cancel();
        while let Some(page) = inner.stack.first_child() {
            inner.stack.remove(&page);
        }
        clear(&inner.dots);
        inner.revision.set(inner.revision.get() + 1);
        for (index, page) in pages.iter().enumerate() {
            let grid = Inner::grid(inner, index, page);
            inner.stack.add_named(&grid, Some(&index.to_string()));
            inner
                .dots
                .append(&gtk::Box::builder().css_classes(["dot"]).build());
        }
        inner.dots.set_visible(pages.len() > 1);
        let last = pages.len().saturating_sub(1);
        inner.pages.replace(pages);
        inner.show(inner.current.get().min(last), false);
    }

    /// Marks the key whose action failed, unless it is gone by now.
    pub fn show_failure(&self, revision: u64, page: usize, key: usize) {
        let inner = &self.0;
        if revision != inner.revision.get() {
            return;
        }
        let tile = inner
            .stack
            .child_by_name(&page.to_string())
            .and_downcast::<gtk::Grid>()
            .and_then(|grid| grid.child_at((key % COLUMNS) as i32, (key / COLUMNS) as i32))
            .and_downcast::<Tile>();
        if let Some(tile) = tile {
            tile.show_failure();
        }
    }

    /// Tells what is wrong with the configuration until it is right again.
    pub fn set_error(&self, error: Option<&ConfigError>) {
        let inner = &self.0;
        if let Some(error) = error {
            let text = fl!("config-notice", error = error.to_string());
            inner.reason.set_label(&text);
        }
        inner.notice.set_visible(error.is_some());
        // Alone they are in the middle.
        inner.dots.set_hexpand(error.is_none());
    }

    /// Goes to a page by its index, without animation.
    pub fn show(&self, index: usize) {
        self.0.show(index, false);
    }
}

impl Inner {
    fn grid(self: &Rc<Self>, page_index: usize, page: &Page) -> gtk::Grid {
        let grid = gtk::Grid::builder()
            .row_spacing(GAP)
            .column_spacing(GAP)
            .halign(gtk::Align::Start)
            .valign(gtk::Align::Start)
            .build();
        let revision = self.revision.get();
        for (index, key) in page.keys.iter().enumerate() {
            let tile = Tile::new(key);
            let (row, column) = (index / COLUMNS, index % COLUMNS);
            grid.attach(&tile, column as i32, row as i32, 1, 1);

            let inner = Rc::downgrade(self);
            let action = key.action.clone();
            let react = move |outcome| {
                if !matches!(outcome, Outcome::Tap | Outcome::Hold) {
                    return None;
                }
                if action == Action::HideDeck {
                    if let Some(inner) = inner.upgrade() {
                        (inner.hide_deck)();
                    }
                    return None;
                }
                Some(Command::Run(KeyAction {
                    revision,
                    page: page_index,
                    key: index,
                    action: action.clone(),
                }))
            };
            self.touch
                .add_target(&tile, Kind::Key { hold: key.hold }, react);
            if debug::pressed_key() == Some(index) {
                tile.add_css_class(PRESSED);
            }
        }
        grid
    }

    fn turn(&self, by: i8) {
        if let Some(index) = self.current.get().checked_add_signed(by.into()) {
            self.show(index, true);
        }
    }

    fn show(&self, index: usize, animated: bool) {
        let Some(page) = self.stack.child_by_name(&index.to_string()) else {
            return;
        };
        self.stack
            .set_transition_duration(if animated { TURN } else { 0 });
        self.stack.set_visible_child(&page);
        self.current.set(index);

        let mut dot = self.dots.first_child();
        for position in 0.. {
            let Some(current) = dot else { break };
            if position == index {
                current.add_css_class("current");
            } else {
                current.remove_css_class("current");
            }
            dot = current.next_sibling();
        }
    }
}
