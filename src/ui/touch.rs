//! Feeds touch and mouse events into [`gesture`](super::gesture).

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::time::{Duration, Instant};

use gtk::gdk::{self, EventSequence, EventType};
use gtk::glib::{self, WeakRef};
use gtk::prelude::*;

use super::gesture::{HOLD, Kind, Outcome, Touch};
use crate::backend::Backend;
use crate::state::Command;

/// Set on a target while a finger is on it.
pub const PRESSED: &str = "pressed";

/// The one place that sees every touch on the deck. Widgets only say what they
/// are and what an [`Outcome`] means to them.
#[derive(Clone)]
pub struct TouchInput(Rc<Inner>);

struct Inner {
    backend: Backend,
    targets: RefCell<Vec<Rc<Target>>>,
    /// The mouse has no sequence.
    touch: RefCell<Touch<Option<EventSequence>, Rc<Target>>>,
    began: Cell<Began>,
    /// When the latest finger was lifted.
    released: Rc<Cell<Instant>>,
    hold: RefCell<Option<glib::SourceId>>,
}

#[derive(Clone, Copy)]
struct Began {
    /// By the clock of the events, in milliseconds.
    event: u32,
    instant: Instant,
}

/// Older than this no event can be: if the user interface hangs for 30 seconds,
/// the backend ends the program.
const OLDEST: Duration = Duration::from_secs(60);

/// When an event has happened, which can be long before it is handled.
fn moment(event: u32) -> Instant {
    // Milliseconds of the same clock, as Hyprland passes on the kernel's times.
    let clock = glib::monotonic_time() / 1000;
    moment_at(event, clock as u32, Instant::now())
}

/// `clock` is the time of the events at `now`. Both wrap around.
fn moment_at(event: u32, clock: u32, now: Instant) -> Instant {
    let age = Duration::from_millis(clock.wrapping_sub(event).into());
    // Wayland does not say which clock it is. With another one, or with an event
    // from the next millisecond, there is nothing better than now.
    let known = Some(age).filter(|age| *age <= OLDEST);
    known.and_then(|age| now.checked_sub(age)).unwrap_or(now)
}

struct Target {
    widget: WeakRef<gtk::Widget>,
    kind: Kind,
    react: Box<dyn Fn(Outcome) -> Option<Command>>,
}

impl Target {
    fn set_pressed(&self, pressed: bool) {
        if let Some(widget) = self.widget.upgrade()
            && self.kind != Kind::Page
        {
            if pressed {
                widget.add_css_class(PRESSED);
            } else {
                widget.remove_css_class(PRESSED);
            }
        }
    }
}

impl TouchInput {
    pub fn new(backend: Backend) -> Self {
        Self(Rc::new(Inner {
            backend,
            targets: RefCell::default(),
            touch: RefCell::default(),
            began: Cell::new(Began {
                event: 0,
                instant: Instant::now(),
            }),
            released: Rc::new(Cell::new(Instant::now())),
            hold: RefCell::default(),
        }))
    }

    /// When the finger that is followed came down.
    pub fn pressed_at(&self) -> Instant {
        self.0.began.get().instant
    }

    /// Makes a widget react to touches. Targets may be nested, such as a key
    /// inside a page; all of them follow the finger. The returned command runs
    /// once Hyprland's active monitor is restored.
    pub fn add_target(
        &self,
        widget: &impl IsA<gtk::Widget>,
        kind: Kind,
        react: impl Fn(Outcome) -> Option<Command> + 'static,
    ) {
        let mut targets = self.0.targets.borrow_mut();
        targets.retain(|target| target.widget.upgrade().is_some());
        targets.push(Rc::new(Target {
            widget: widget.upcast_ref::<gtk::Widget>().downgrade(),
            kind,
            react: Box::new(react),
        }));
    }

    /// Sends a command outside of a touch event, such as a slider value that
    /// is due while the finger rests. It counts from the latest finished touch.
    pub fn sender(&self) -> Rc<dyn Fn(Command)> {
        let backend = self.0.backend.clone();
        // Not the whole input: that holds the targets, and they hold this.
        let released = self.0.released.clone();
        Rc::new(move |command| backend.send(vec![command], released.get()))
    }

    /// Listens to everything that happens on the window.
    pub fn attach(&self, window: &gtk::Window) {
        let controller = gtk::EventControllerLegacy::new();
        controller.set_propagation_phase(gtk::PropagationPhase::Capture);
        let input = self.clone();
        let source = window.downgrade();
        controller.connect_event(move |_, event| {
            if let Some(window) = source.upgrade() {
                input.0.handle(&window, event);
            }
            glib::Propagation::Proceed
        });
        window.add_controller(controller);
        // Covers an unplugged monitor as well as hiding the deck.
        let input = self.clone();
        window.connect_unmap(move |_| input.cancel());
    }

    /// Ends the current touch without triggering anything.
    pub fn cancel(&self) {
        self.0.cancel();
    }
}

impl Inner {
    fn handle(self: &Rc<Self>, window: &gtk::Window, event: &gdk::Event) {
        let kind = event.event_type();
        if matches!(kind, EventType::ButtonPress | EventType::ButtonRelease) {
            let button = event.downcast_ref::<gdk::ButtonEvent>();
            if button.map(gdk::ButtonEvent::button) != Some(gdk::BUTTON_PRIMARY) {
                return;
            }
        }
        let touch = matches!(
            kind,
            EventType::TouchBegin
                | EventType::TouchUpdate
                | EventType::TouchEnd
                | EventType::TouchCancel
        );
        let finger = touch.then(|| event.event_sequence());
        let (left, top) = window.surface_transform();
        let (x, y) = event.position().unwrap_or_default();
        let (x, y) = (x - left, y - top);

        match kind {
            EventType::TouchBegin | EventType::ButtonPress => {
                self.begin(window, finger, x, y, event.time());
            }
            EventType::TouchUpdate | EventType::MotionNotify => {
                let time = self.time_since_begin(event.time());
                let outcomes = self.touch.borrow_mut().motion(&finger, x, y, time);
                self.react(outcomes, moment(event.time()));
            }
            EventType::TouchEnd | EventType::ButtonRelease => {
                if self.touch.borrow().is_active(&finger) {
                    self.release();
                }
                let at = moment(event.time());
                self.released.set(at);
                let time = self.time_since_begin(event.time());
                let outcomes = self.touch.borrow_mut().up(&finger, x, y, time);
                let commands = commands(outcomes);
                // Every touch switches the active monitor, whatever it was for.
                self.backend.touched(commands, at);
            }
            EventType::TouchCancel => {
                if self.touch.borrow().is_active(&finger) {
                    self.cancel();
                } else {
                    self.backend.touched(Vec::new(), Instant::now());
                }
            }
            _ => {}
        }
    }

    fn begin(
        self: &Rc<Self>,
        window: &gtk::Window,
        finger: Option<EventSequence>,
        x: f64,
        y: f64,
        time: u32,
    ) {
        if self.touch.borrow().is_active(&finger) {
            // Its end got lost. Without this the deck would stay deaf.
            self.cancel();
        }
        let targets = self.targets_at(window, x, y);
        let kinds = targets.iter().map(|target| (target.clone(), target.kind));
        if !self.touch.borrow_mut().down(finger, kinds, x, y) {
            return;
        }
        self.began.set(Began {
            event: time,
            instant: moment(time),
        });
        for target in &targets {
            target.set_pressed(true);
        }
        if targets.iter().any(|t| t.kind == Kind::Key { hold: true }) {
            let inner = Rc::downgrade(self);
            // Low priority: a finger lifted in time wins over a late timer.
            let timer = glib::timeout_add_local_full(HOLD, glib::Priority::LOW, move || {
                if let Some(inner) = Weak::upgrade(&inner) {
                    inner.hold.take();
                    let time = inner.began.get().instant.elapsed();
                    let outcomes = inner.touch.borrow_mut().held(time);
                    // The finger is still there, however late this is.
                    inner.react(outcomes, Instant::now());
                }
                glib::ControlFlow::Break
            });
            self.hold.replace(Some(timer));
        }
    }

    /// Innermost first.
    fn targets_at(&self, window: &gtk::Window, x: f64, y: f64) -> Vec<Rc<Target>> {
        let known = self.targets.borrow();
        let mut found = Vec::new();
        let mut widget = window.pick(x, y, gtk::PickFlags::DEFAULT);
        while let Some(current) = widget {
            found.extend(
                known
                    .iter()
                    .filter(|target| target.widget.upgrade().as_ref() == Some(&current))
                    .cloned(),
            );
            widget = current.parent();
        }
        found
    }

    fn time_since_begin(&self, event: u32) -> Duration {
        let elapsed = event.wrapping_sub(self.began.get().event);
        // Beyond half the range the event is older than the touch.
        let elapsed = if elapsed > u32::MAX / 2 { 0 } else { elapsed };
        Duration::from_millis(elapsed.into())
    }

    /// For outcomes while the finger is still down.
    fn react(&self, outcomes: Vec<(Rc<Target>, Outcome)>, at: Instant) {
        let held = outcomes.iter().any(|(_, o)| *o == Outcome::Hold);
        for (target, outcome) in &outcomes {
            if matches!(outcome, Outcome::Hold | Outcome::Cancelled) {
                target.set_pressed(false);
            }
        }
        let commands = commands(outcomes);
        if held {
            self.backend.touched(commands, at);
        } else if !commands.is_empty() {
            self.backend.send(commands, at);
        }
    }

    fn cancel(&self) {
        if !self.touch.borrow().is_following() {
            return;
        }
        self.release();
        let outcomes = self.touch.borrow_mut().cancel();
        // Whatever the targets answer, a cancelled touch triggers nothing.
        drop(commands(outcomes));
        self.backend.touched(Vec::new(), Instant::now());
    }

    /// The finger is gone: no more timer, no more pressed look.
    fn release(&self) {
        if let Some(timer) = self.hold.take() {
            timer.remove();
        }
        for target in self.touch.borrow().targets() {
            target.set_pressed(false);
        }
    }
}

/// Calls back when a finger goes down on a target, before anything is known
/// about what it will do. Targets inside of others come first.
pub fn on_press(widget: &impl IsA<gtk::Widget>, react: impl Fn() + 'static) {
    let was_pressed = Cell::new(false);
    widget.connect_css_classes_notify(move |widget| {
        // The other classes change as well, also below the finger.
        let pressed = widget.has_css_class(PRESSED);
        if !was_pressed.replace(pressed) && pressed {
            react();
        }
    });
}

/// Tells the targets what happened. Must not run while `touch` is borrowed,
/// because a target may hide the deck and thereby cancel the touch.
fn commands(outcomes: Vec<(Rc<Target>, Outcome)>) -> Vec<Command> {
    outcomes
        .into_iter()
        .filter_map(|(target, outcome)| (target.react)(outcome))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_event_happened_when_its_own_time_says() {
        let now = Instant::now();
        let at = |event, clock| now - moment_at(event, clock, now);
        let ms = Duration::from_millis;
        assert_eq!(at(1000, 1000), ms(0));
        assert_eq!(at(1000, 4000), ms(3000));
        assert_eq!(at(1000, 61_000), ms(60_000));
        // The numbers start over every 49 days.
        assert_eq!(at(u32::MAX - 99, 200), ms(300));
    }

    #[test]
    fn the_time_of_another_clock_counts_as_now() {
        let now = Instant::now();
        for (event, clock) in [(1001, 1000), (0, 5_000_000), (5_000_000, 0), (0, 60_001)] {
            assert_eq!(moment_at(event, clock, now), now, "{event} {clock}");
        }
    }
}
