//! Scrolling with the finger directly on the content.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gtk::glib;
use gtk::prelude::*;

use crate::ui::gesture::{Kind, Outcome};
use crate::ui::touch::{TouchInput, on_press};

/// How long the content moves on after the finger has let go.
const COAST: Duration = Duration::from_millis(190);
/// The speed of the finger is that of its last moments.
const RECENT: Duration = Duration::from_millis(80);
/// Pixels per second below which nothing moves on.
const SLOWEST: f64 = 80.0;

/// Where the content is. Offsets count from its top, times from any fixed
/// moment, and `end` is the largest offset.
#[derive(Default)]
struct Scroll {
    drag: Option<Drag>,
    coast: Option<Coast>,
}

struct Drag {
    /// The offset when the finger went down.
    start: f64,
    /// The finger's latest distances from there.
    trace: VecDeque<(Duration, f64)>,
}

struct Coast {
    start: f64,
    /// Pixels per second.
    speed: f64,
    since: Duration,
}

impl Scroll {
    /// A finger has gone down, which holds the content.
    fn hold(&mut self) {
        self.coast = None;
        self.drag = None;
    }

    fn is_coasting(&self) -> bool {
        self.coast.is_some()
    }

    /// The new offset for the finger's vertical distance from where it went
    /// down. `offset` is the current one.
    fn drag(&mut self, distance: f64, offset: f64, end: f64, now: Duration) -> f64 {
        let drag = self.drag.get_or_insert_with(|| Drag {
            start: offset,
            trace: VecDeque::new(),
        });
        drag.trace.push_back((now, distance));
        while drag.trace.front().is_some_and(|(at, _)| *at + RECENT < now) {
            drag.trace.pop_front();
        }
        (drag.start - distance).clamp(0.0, end)
    }

    /// The finger is gone. Afterwards the content may be coasting.
    fn release(&mut self, distance: f64, offset: f64, end: f64, now: Duration) -> f64 {
        let offset = self.drag(distance, offset, end, now);
        let trace = self.drag.take().map(|drag| drag.trace).unwrap_or_default();
        if let (Some(first), Some(last)) = (trace.front(), trace.back())
            && last.0 > first.0
        {
            // The content moves against the finger's distance.
            let speed = (first.1 - last.1) / (last.0 - first.0).as_secs_f64();
            let at_edge = offset == if speed > 0.0 { end } else { 0.0 };
            if speed.abs() >= SLOWEST && !at_edge {
                self.coast = Some(Coast {
                    start: offset,
                    speed,
                    since: now,
                });
            }
        }
        offset
    }

    fn cancel(&mut self) {
        self.drag = None;
    }

    /// The offset at this moment. `None` if the content is at rest.
    fn coast(&mut self, end: f64, now: Duration) -> Option<f64> {
        let coast = self.coast.as_ref()?;
        let part = now
            .saturating_sub(coast.since)
            .div_duration_f64(COAST)
            .min(1.0);
        // Slows down evenly to a stop.
        let way = coast.speed * COAST.as_secs_f64() * (part - part * part / 2.0);
        let offset = coast.start + way;
        if part >= 1.0 || !(0.0..end).contains(&offset) {
            self.coast = None;
        }
        Some(offset.clamp(0.0, end))
    }
}

/// Shows as much of its content as there is room for. The rest is reached with
/// the finger; the edges fade where there is more.
#[derive(Clone)]
pub struct ScrollArea(Rc<Inner>);

struct Inner {
    window: gtk::ScrolledWindow,
    scroll: RefCell<Scroll>,
    born: Instant,
    /// The content is moved with every frame.
    moving: Cell<bool>,
}

impl ScrollArea {
    pub fn new(touch: &TouchInput, content: &impl IsA<gtk::Widget>) -> Self {
        let window = gtk::ScrolledWindow::builder()
            .css_classes(["scroll-area"])
            // Neither bars nor gestures of its own.
            .hscrollbar_policy(gtk::PolicyType::Never)
            .vscrollbar_policy(gtk::PolicyType::External)
            .kinetic_scrolling(false)
            .vexpand(true)
            .child(content)
            .build();
        let area = Self(Rc::new(Inner {
            window,
            scroll: RefCell::default(),
            born: Instant::now(),
            moving: Cell::default(),
        }));
        let weak = Rc::downgrade(&area.0);
        on_press(&area.0.window, move || {
            if let Some(inner) = weak.upgrade() {
                inner.scroll.borrow_mut().hold();
            }
        });
        let weak = Rc::downgrade(&area.0);
        touch.add_target(&area.0.window, Kind::Scroll, move |outcome| {
            Self(weak.upgrade()?).react(outcome);
            None
        });
        area
    }

    pub fn widget(&self) -> &gtk::ScrolledWindow {
        &self.0.window
    }

    /// Whoever puts a finger on moving content means to stop it. What is below
    /// the finger learns of the press first and has to ask for this.
    pub fn is_coasting(&self) -> bool {
        self.0.scroll.borrow().is_coasting()
    }

    /// Back to the top.
    pub fn reset(&self) {
        self.0.scroll.borrow_mut().hold();
        self.0.window.vadjustment().set_value(0.0);
    }

    fn react(&self, outcome: Outcome) {
        let inner = &self.0;
        let now = inner.born.elapsed();
        let (offset, end) = inner.position();
        let mut scroll = inner.scroll.borrow_mut();
        let offset = match outcome {
            Outcome::DragY(distance) => scroll.drag(distance, offset, end, now),
            Outcome::DragEnd(distance) => scroll.release(distance, offset, end, now),
            Outcome::Cancelled => return scroll.cancel(),
            _ => return,
        };
        let coasting = scroll.is_coasting();
        drop(scroll);
        inner.window.vadjustment().set_value(offset);
        if coasting && !inner.moving.replace(true) {
            let weak = Rc::downgrade(inner);
            inner.window.add_tick_callback(move |_, _| {
                weak.upgrade()
                    .map_or(glib::ControlFlow::Break, |inner| inner.advance())
            });
        }
    }
}

impl Inner {
    /// The current offset and the largest one.
    fn position(&self) -> (f64, f64) {
        let adjustment = self.window.vadjustment();
        let end = adjustment.upper() - adjustment.page_size();
        (adjustment.value(), end.max(0.0))
    }

    fn advance(&self) -> glib::ControlFlow {
        let (_, end) = self.position();
        let offset = self.scroll.borrow_mut().coast(end, self.born.elapsed());
        let Some(offset) = offset else {
            self.moving.set(false);
            return glib::ControlFlow::Break;
        };
        self.window.vadjustment().set_value(offset);
        glib::ControlFlow::Continue
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const END: f64 = 1000.0;

    fn at(ms: u64) -> Duration {
        Duration::from_millis(ms)
    }

    /// The finger moves 10 px every 10 ms, so 1000 px a second.
    fn flick(scroll: &mut Scroll, offset: f64, direction: f64) -> f64 {
        let mut now = offset;
        for step in 2..=10 {
            now = scroll.drag(direction * 10.0 * step as f64, now, END, at(step * 10));
        }
        scroll.release(direction * 100.0, now, END, at(100))
    }

    #[test]
    fn the_content_stays_below_the_finger() {
        let mut scroll = Scroll::default();
        assert_eq!(scroll.drag(-13.0, 200.0, END, at(0)), 213.0);
        assert_eq!(scroll.drag(-50.0, 213.0, END, at(10)), 250.0);
        assert_eq!(scroll.drag(30.0, 250.0, END, at(20)), 170.0);
        // Beyond the ends it waits for the finger to come back.
        assert_eq!(scroll.drag(500.0, 170.0, END, at(30)), 0.0);
        assert_eq!(scroll.drag(190.0, 0.0, END, at(40)), 10.0);
        assert_eq!(scroll.drag(-5000.0, 10.0, END, at(50)), END);
    }

    #[test]
    fn content_that_fits_does_not_move() {
        let mut scroll = Scroll::default();
        assert_eq!(scroll.drag(-100.0, 0.0, 0.0, at(0)), 0.0);
        assert_eq!(scroll.release(-200.0, 0.0, 0.0, at(10)), 0.0);
        assert!(!scroll.is_coasting());
    }

    #[test]
    fn it_coasts_shortly_and_ever_slower() {
        for (direction, sign) in [(-1.0, 1.0), (1.0, -1.0)] {
            let mut scroll = Scroll::default();
            let begin = flick(&mut scroll, 500.0, direction);
            assert_eq!(begin, 500.0 + sign * 100.0);
            assert!(scroll.is_coasting());
            let mut offsets = vec![begin];
            for ms in (110..).step_by(10) {
                let Some(offset) = scroll.coast(END, at(ms)) else {
                    assert!((290..=310).contains(&ms), "{ms}");
                    break;
                };
                offsets.push(offset);
            }
            let steps: Vec<_> = offsets.windows(2).map(|w| sign * (w[1] - w[0])).collect();
            assert!((9.0..=10.0).contains(&steps[0]), "{steps:?}");
            assert!(steps.is_sorted_by(|a, b| a > b), "{steps:?}");
            assert!(*steps.last().unwrap() >= 0.0, "{steps:?}");
            let total: f64 = steps.iter().sum();
            assert!((90.0..=100.0).contains(&total), "{total}");
            assert!(!scroll.is_coasting());
        }
    }

    #[test]
    fn it_ends_at_the_edge() {
        let mut scroll = Scroll::default();
        assert_eq!(flick(&mut scroll, 850.0, -1.0), 950.0);
        assert_eq!(scroll.coast(END, at(280)), Some(END));
        assert_eq!(scroll.coast(END, at(281)), None);
        // Already there when the finger lets go.
        let mut scroll = Scroll::default();
        assert_eq!(flick(&mut scroll, 950.0, -1.0), END);
        assert!(!scroll.is_coasting());
    }

    #[test]
    fn a_finger_that_rests_before_it_lets_go_stops_the_content() {
        let mut scroll = Scroll::default();
        scroll.drag(-50.0, 0.0, END, at(0));
        scroll.drag(-100.0, 50.0, END, at(20));
        assert_eq!(scroll.release(-100.0, 100.0, END, at(200)), 100.0);
        assert!(!scroll.is_coasting());
        // A single event says nothing about the speed.
        assert_eq!(scroll.release(-300.0, 100.0, END, at(210)), 400.0);
        assert!(!scroll.is_coasting());
    }

    #[test]
    fn a_finger_holds_the_coasting_content() {
        let mut scroll = Scroll::default();
        let offset = flick(&mut scroll, 500.0, -1.0);
        scroll.hold();
        assert!(!scroll.is_coasting());
        assert_eq!(scroll.coast(END, at(120)), None);
        // The next drag counts from where the content is then.
        assert_eq!(scroll.drag(20.0, offset, END, at(130)), offset - 20.0);
    }

    #[test]
    fn a_cancelled_drag_leaves_the_content_where_it_is() {
        let mut scroll = Scroll::default();
        scroll.drag(-50.0, 0.0, END, at(0));
        scroll.drag(-100.0, 50.0, END, at(10));
        scroll.cancel();
        assert_eq!(scroll.coast(END, at(20)), None);
        assert_eq!(scroll.drag(-20.0, 100.0, END, at(30)), 120.0);
    }
}
