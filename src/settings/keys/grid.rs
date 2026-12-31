//! A page as the deck shows it, only smaller: its keys in the same proportions,
//! and what the mouse and the keyboard can do with them.

use gtk::glib;
use gtk::prelude::*;
use gtk::subclass::prelude::*;

use super::rules::{COLUMNS, Direction, Gap, Place, ROWS};
use crate::config::Key;

/// The measures of the deck, see `src/ui/tile.rs` and `src/ui/mod.rs`.
pub const TILE: f64 = 154.0;
const SPACE: f64 = 12.0;
const WIDTH: f64 = COLUMNS as f64 * TILE + (COLUMNS - 1) as f64 * SPACE;
const HEIGHT: f64 = ROWS as f64 * TILE + (ROWS - 1) as f64 * SPACE;
/// The width with which a key can still be recognised and hit.
const SMALLEST: i32 = 330;

/// A key on its way to somewhere else.
#[derive(Debug, Clone, PartialEq, glib::Boxed)]
#[boxed_type(name = "LedgeDeckKeyDrag")]
pub struct KeyDrag {
    pub from: Place,
    /// To notice if there is another one in its place by then.
    pub key: Key,
}

/// What the user wants.
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    /// Of the place after the last key as well, where a new one would come.
    Select(usize),
    /// To edit the selected key.
    Edit,
    Add,
    Move(Direction),
    /// To the page this many further on.
    MoveToPage(isize),
    Duplicate,
    Delete,
    Drop(KeyDrag, Gap),
}

/// A key and why it cannot work, if that is certain.
pub struct Shown<'a> {
    pub key: &'a Key,
    pub problem: Option<String>,
}

glib::wrapper! {
    /// The keys of a page. Exactly one place can have the focus, the selected
    /// one, so that Tab leads past the others.
    pub struct Board(ObjectSubclass<imp::Board>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Board {
    pub fn new(theme: gtk::IconTheme, handle: impl Fn(Event) + 'static) -> Self {
        let board: Self = glib::Object::builder()
            .property("accessible-role", gtk::AccessibleRole::ListBox)
            .build();
        let imp = board.imp();
        imp.theme.set(theme).expect("set once");
        imp.handler
            .set(Box::new(handle))
            .unwrap_or_else(|_| unreachable!("set once"));
        board
    }

    /// Shows a page. `selected` is a key or the place after the last one.
    pub fn show_page(&self, page: usize, keys: &[Shown], selected: usize) {
        self.imp().show_page(page, keys, selected);
    }

    pub fn focus_selected(&self) {
        let imp = self.imp();
        imp.slots.borrow()[imp.selected.get()].grab_focus();
    }
}

mod imp {
    use std::cell::{Cell, OnceCell, RefCell};

    use gtk::accessible::State;
    use gtk::{gdk, graphene, gsk};

    use super::*;
    use crate::settings::keys::rules::{gap_at, step};
    use crate::settings::keys::slot::{Content, Slot};
    use crate::ui::set_class;

    #[derive(Default)]
    pub struct Board {
        pub theme: OnceCell<gtk::IconTheme>,
        pub handler: OnceCell<Box<dyn Fn(Event)>>,
        /// One for each place, whether there is a key or not.
        pub slots: RefCell<Vec<Slot>>,
        page: Cell<usize>,
        /// How many keys there are.
        count: Cell<usize>,
        pub selected: Cell<usize>,
        dragged: Cell<Option<Place>>,
        /// Where the dragged key would go.
        mark: Cell<Option<Gap>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Board {
        const NAME: &'static str = "LedgeDeckBoard";
        type Type = super::Board;
        type ParentType = gtk::Widget;

        fn class_init(class: &mut Self::Class) {
            class.set_css_name("board");
        }
    }

    impl ObjectImpl for Board {
        fn constructed(&self) {
            self.parent_constructed();
            let board = self.obj();
            let slots: Vec<_> = (0..COLUMNS * ROWS).map(|_| Slot::default()).collect();
            for (index, slot) in slots.iter().enumerate() {
                slot.set_parent(&*board);
                self.connect_slot(index, slot);
            }
            self.slots.replace(slots);
            board.add_controller(self.keys());
            board.add_controller(self.drop_target());
        }

        fn dispose(&self) {
            for slot in self.slots.take() {
                slot.unparent();
            }
        }
    }

    impl WidgetImpl for Board {
        fn request_mode(&self) -> gtk::SizeRequestMode {
            gtk::SizeRequestMode::HeightForWidth
        }

        fn measure(&self, orientation: gtk::Orientation, for_size: i32) -> (i32, i32, i32, i32) {
            if orientation == gtk::Orientation::Horizontal {
                return (SMALLEST, WIDTH as i32, -1, -1);
            }
            let height = |width: i32| (scale(width) * HEIGHT).round() as i32;
            if for_size < 0 {
                return (height(SMALLEST), HEIGHT as i32, -1, -1);
            }
            (height(for_size), height(for_size), -1, -1)
        }

        fn size_allocate(&self, width: i32, _height: i32, _baseline: i32) {
            let scale = scale(width);
            let (tile, pitch) = (scale * TILE, scale * (TILE + SPACE));
            for (index, slot) in self.slots.borrow().iter().enumerate() {
                let edge = |number: usize| (number as f64 * pitch).round() as i32;
                let (left, top) = (edge(index % COLUMNS), edge(index / COLUMNS));
                let size = tile.round() as i32;
                // GTK wants to be asked before it gives a size.
                slot.measure(gtk::Orientation::Horizontal, -1);
                slot.size_allocate(&gtk::Allocation::new(left, top, size, size), -1);
            }
        }

        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            self.parent_snapshot(snapshot);
            let board = self.obj();
            let Some(gap) = self.mark.get() else {
                return;
            };
            let scale = scale(board.width());
            let (tile, space) = (scale * TILE, scale * SPACE);
            let (column, row) = (gap.neighbour % COLUMNS, gap.neighbour / COLUMNS);
            let edge = |number: usize| number as f64 * (tile + space);
            let middle = if gap.is_behind {
                edge(column) + tile + space / 2.0
            } else {
                edge(column) - space / 2.0
            };
            let bar =
                graphene::Rect::new((middle - 2.0) as f32, edge(row) as f32, 4.0, tile as f32);
            let bar = gsk::RoundedRect::from_rect(bar, 2.0);
            snapshot.push_rounded_clip(&bar);
            snapshot.append_color(&board.color(), bar.bounds());
            snapshot.pop();
        }
    }

    /// Of the board compared to a page of the deck.
    fn scale(width: i32) -> f64 {
        f64::from(width).min(WIDTH) / WIDTH
    }

    impl Board {
        fn tell(&self, event: Event) {
            if let Some(handler) = self.handler.get() {
                handler(event);
            }
        }

        /// The number of places to go to with the keyboard.
        fn places(&self) -> usize {
            (self.count.get() + 1).min(COLUMNS * ROWS)
        }

        fn is_on_key(&self) -> bool {
            self.selected.get() < self.count.get()
        }

        pub fn show_page(&self, page: usize, keys: &[Shown], selected: usize) {
            self.page.set(page);
            self.count.set(keys.len());
            let selected = selected.min(self.places() - 1);
            self.selected.set(selected);
            let theme = self.theme.get().expect("set at the start");
            let slots = self.slots.borrow();
            for (index, slot) in slots.iter().enumerate() {
                let content = match keys.get(index) {
                    Some(shown) => Content::Key {
                        key: shown.key.clone(),
                        problem: shown.problem.clone(),
                    },
                    None if index == keys.len() => Content::Add,
                    None => Content::Empty,
                };
                slot.show_content(content, theme);
                let is_key = index < keys.len();
                set_class(slot, "selected", is_key && index == selected);
                slot.update_state(&[State::Selected(Some(index == selected))]);
            }
            self.show_dragged(&slots);
            // The focus must have somewhere to go before it loses its place.
            slots[selected].set_focusable(true);
            if self.obj().focus_child().is_some() {
                slots[selected].grab_focus();
            }
            for (index, slot) in slots.iter().enumerate() {
                slot.set_focusable(index == selected);
            }
        }

        fn show_dragged(&self, slots: &[Slot]) {
            for (key, slot) in slots.iter().enumerate() {
                let page = self.page.get();
                let is_dragged = self.dragged.get() == Some(Place { page, key });
                set_class(slot, "dragged", is_dragged);
            }
        }

        fn set_dragged(&self, dragged: Option<Place>) {
            self.dragged.set(dragged);
            self.show_dragged(&self.slots.borrow());
        }

        fn set_mark(&self, mark: Option<Gap>) {
            if self.mark.replace(mark) != mark {
                self.obj().queue_draw();
            }
        }

        fn connect_slot(&self, index: usize, slot: &Slot) {
            let click = gtk::GestureClick::new();
            let board = self.downgrade();
            click.connect_pressed(move |_, _, _, _| {
                if let Some(board) = board.upgrade()
                    && index < board.count.get()
                {
                    board.tell(Event::Select(index));
                    board.obj().focus_selected();
                }
            });
            let board = self.downgrade();
            click.connect_released(move |_, _, _, _| {
                if let Some(board) = board.upgrade()
                    && index == board.count.get()
                {
                    board.tell(Event::Select(index));
                    board.obj().focus_selected();
                    board.tell(Event::Add);
                }
            });
            slot.add_controller(click);

            let drag = gtk::DragSource::builder()
                .actions(gdk::DragAction::MOVE)
                .build();
            let board = self.downgrade();
            let source = slot.downgrade();
            drag.connect_prepare(move |drag, x, y| {
                let (board, slot) = (board.upgrade()?, source.upgrade()?);
                let Content::Key { key, .. } = slot.content() else {
                    return None;
                };
                let page = board.page.get();
                let from = Place { page, key: index };
                let picture = gtk::WidgetPaintable::new(Some(&slot)).current_image();
                drag.set_icon(Some(&picture), x as i32, y as i32);
                board.set_dragged(Some(from));
                let value = KeyDrag { from, key }.to_value();
                Some(gdk::ContentProvider::for_value(&value))
            });
            let board = self.downgrade();
            drag.connect_drag_end(move |_, _, _| {
                if let Some(board) = board.upgrade() {
                    board.set_dragged(None);
                    board.set_mark(None);
                }
            });
            slot.add_controller(drag);
        }

        fn keys(&self) -> gtk::EventControllerKey {
            let keys = gtk::EventControllerKey::new();
            let board = self.downgrade();
            keys.connect_key_pressed(move |_, key, _, modifiers| {
                let event = board
                    .upgrade()
                    .and_then(|board| Some((board.event(key, modifiers)?, board)));
                match event {
                    Some((event, board)) => {
                        board.tell(event);
                        glib::Propagation::Stop
                    }
                    None => glib::Propagation::Proceed,
                }
            });
            keys
        }

        fn event(&self, key: gdk::Key, modifiers: gdk::ModifierType) -> Option<Event> {
            use gdk::{Key, ModifierType};
            let relevant =
                ModifierType::ALT_MASK | ModifierType::CONTROL_MASK | ModifierType::SHIFT_MASK;
            let modifiers = modifiers & relevant;
            let direction = match key {
                Key::Left | Key::KP_Left => Some(Direction::Left),
                Key::Right | Key::KP_Right => Some(Direction::Right),
                Key::Up | Key::KP_Up => Some(Direction::Up),
                Key::Down | Key::KP_Down => Some(Direction::Down),
                _ => None,
            };
            let selected = self.selected.get();
            if modifiers.is_empty() {
                if let Some(direction) = direction {
                    let next = step(self.places(), selected, direction);
                    return Some(Event::Select(next));
                }
                match key {
                    Key::Home | Key::KP_Home => return Some(Event::Select(0)),
                    Key::End | Key::KP_End => return Some(Event::Select(self.places() - 1)),
                    Key::Return | Key::KP_Enter | Key::space if !self.is_on_key() => {
                        return Some(Event::Add);
                    }
                    _ => {}
                }
            }
            if !self.is_on_key() {
                return None;
            }
            match (modifiers, key) {
                (ModifierType::ALT_MASK, Key::Page_Up | Key::KP_Page_Up) => {
                    Some(Event::MoveToPage(-1))
                }
                (ModifierType::ALT_MASK, Key::Page_Down | Key::KP_Page_Down) => {
                    Some(Event::MoveToPage(1))
                }
                (ModifierType::ALT_MASK, _) => direction.map(Event::Move),
                (ModifierType::CONTROL_MASK, Key::d) => Some(Event::Duplicate),
                (modifiers, key) if modifiers.is_empty() => match key {
                    Key::Delete | Key::KP_Delete => Some(Event::Delete),
                    Key::Return | Key::KP_Enter | Key::space | Key::F2 => Some(Event::Edit),
                    _ => None,
                },
                _ => None,
            }
        }

        fn drop_target(&self) -> gtk::DropTarget {
            let target = gtk::DropTarget::new(KeyDrag::static_type(), gdk::DragAction::MOVE);
            target.set_preload(true);
            let board = self.downgrade();
            target.connect_motion(move |target, x, y| {
                let drag = target.value().and_then(|value| value.get::<KeyDrag>().ok());
                let from = drag.map(|drag| drag.from);
                match board.upgrade() {
                    Some(board) if board.hover(from, x, y) => gdk::DragAction::MOVE,
                    _ => gdk::DragAction::empty(),
                }
            });
            let board = self.downgrade();
            target.connect_leave(move |_| {
                if let Some(board) = board.upgrade() {
                    board.set_mark(None);
                }
            });
            let board = self.downgrade();
            target.connect_drop(move |_, value, x, y| {
                let (Some(board), Ok(drag)) = (board.upgrade(), value.get::<KeyDrag>()) else {
                    return false;
                };
                board.take(drag, x, y);
                true
            });
            target
        }

        /// Marks where a dragged key would go. `false` if there is no room for it.
        fn hover(&self, from: Option<Place>, x: f64, y: f64) -> bool {
            let from = from.filter(|from| from.page == self.page.get());
            let is_full = from.is_none() && self.count.get() == COLUMNS * ROWS;
            let gap = self.gap(x, y).filter(|_| !is_full);
            let from = from.map(|from| from.key);
            self.set_mark(gap.filter(|gap| gap.landing(from).is_some()));
            !is_full
        }

        fn take(&self, drag: KeyDrag, x: f64, y: f64) {
            self.set_mark(None);
            let first = Gap {
                neighbour: 0,
                is_behind: false,
            };
            let gap = self.gap(x, y).unwrap_or(first);
            self.tell(Event::Drop(drag, gap));
        }

        /// `None` if the page is empty.
        fn gap(&self, x: f64, y: f64) -> Option<Gap> {
            let scale = scale(self.obj().width());
            gap_at(x, y, scale * TILE, scale * SPACE, self.count.get())
        }
    }
}
