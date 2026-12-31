//! Telling taps, holds, drags and swipes apart. Knows nothing about GTK.

use std::time::Duration;

/// Moving further than this (logical pixels) is no longer a tap.
const TAP_RADIUS: f64 = 12.0;
/// Horizontal distance that turns a page.
const SWIPE_DISTANCE: f64 = 48.0;
/// How long a key with `hold = true` has to be held.
pub const HOLD: Duration = Duration::from_millis(800);

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Outcome {
    None,
    Tap,
    Hold,
    /// Horizontal distance from where the finger went down.
    DragX(f64),
    /// Vertical distance from where the finger went down.
    DragY(f64),
    /// The finger has been lifted after dragging, at this distance.
    DragEnd(f64),
    /// 1 is the next page, -1 the previous one.
    SwipePage(i8),
    /// The touch was not, or is no longer, meant for this target.
    Cancelled,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Kind {
    Key {
        hold: bool,
    },
    Slider,
    Page,
    /// Contains other targets and moves vertically with the finger.
    Scroll,
}

/// Follows one finger on one target.
#[derive(Debug)]
pub struct Gesture {
    kind: Kind,
    start: Option<Start>,
}

#[derive(Debug)]
struct Start {
    x: f64,
    y: f64,
    t: Duration,
    phase: Phase,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Phase {
    Pressed,
    Dragging,
    /// Nothing more comes of this touch.
    Done,
}

impl Gesture {
    pub fn new(kind: Kind) -> Self {
        Self { kind, start: None }
    }

    pub fn down(&mut self, x: f64, y: f64, t: Duration) {
        let phase = Phase::Pressed;
        self.start = Some(Start { x, y, t, phase });
    }

    /// Also to be called without movement once [`HOLD`] has passed.
    pub fn motion(&mut self, x: f64, y: f64, t: Duration) -> Outcome {
        let Some(start) = &mut self.start else {
            return Outcome::None;
        };
        let (dx, dy) = (x - start.x, y - start.y);
        if start.phase == Phase::Pressed && dx.hypot(dy) > TAP_RADIUS {
            let sideways = dx.abs() >= dy.abs();
            let drags = match self.kind {
                Kind::Key { .. } => false,
                Kind::Slider | Kind::Page => sideways,
                Kind::Scroll => !sideways,
            };
            if !drags {
                start.phase = Phase::Done;
                return Outcome::Cancelled;
            }
            start.phase = Phase::Dragging;
        }
        match (self.kind, start.phase) {
            (Kind::Key { hold: true }, Phase::Pressed) if t.saturating_sub(start.t) >= HOLD => {
                start.phase = Phase::Done;
                Outcome::Hold
            }
            (Kind::Slider, Phase::Dragging) => Outcome::DragX(dx),
            (Kind::Scroll, Phase::Dragging) => Outcome::DragY(dy),
            (Kind::Page, Phase::Dragging) if dx.abs() >= SWIPE_DISTANCE => {
                start.phase = Phase::Done;
                Outcome::SwipePage(if dx < 0.0 { 1 } else { -1 })
            }
            _ => Outcome::None,
        }
    }

    pub fn up(&mut self, x: f64, y: f64, t: Duration) -> Outcome {
        let last = self.motion(x, y, t);
        let Some(start) = self.start.take() else {
            return Outcome::None;
        };
        match (self.kind, start.phase) {
            (Kind::Key { hold: false } | Kind::Slider, Phase::Pressed) => Outcome::Tap,
            (Kind::Key { hold: true }, Phase::Pressed) => Outcome::Cancelled,
            (Kind::Slider, Phase::Dragging) => Outcome::DragEnd(x - start.x),
            (Kind::Scroll, Phase::Dragging) => Outcome::DragEnd(y - start.y),
            _ => last,
        }
    }

    pub fn cancel(&mut self) -> Outcome {
        match self.start.take() {
            Some(start) if start.phase != Phase::Done => Outcome::Cancelled,
            _ => Outcome::None,
        }
    }
}

/// Follows the first finger on all targets below it and ignores every other
/// finger. `S` identifies a finger, `T` a target. Times count from `down`.
#[derive(Debug)]
pub struct Touch<S, T> {
    active: Option<Active<S, T>>,
}

#[derive(Debug)]
struct Active<S, T> {
    finger: S,
    at: (f64, f64),
    gestures: Vec<(T, Gesture)>,
}

impl<S, T> Default for Touch<S, T> {
    fn default() -> Self {
        Self { active: None }
    }
}

impl<S: PartialEq, T: Clone> Touch<S, T> {
    /// Returns whether this finger is followed from now on.
    pub fn down(
        &mut self,
        finger: S,
        targets: impl IntoIterator<Item = (T, Kind)>,
        x: f64,
        y: f64,
    ) -> bool {
        if self.active.is_some() {
            return false;
        }
        let gestures = targets
            .into_iter()
            .map(|(target, kind)| {
                let mut gesture = Gesture::new(kind);
                gesture.down(x, y, Duration::ZERO);
                (target, gesture)
            })
            .collect();
        let at = (x, y);
        self.active = Some(Active {
            finger,
            at,
            gestures,
        });
        true
    }

    pub fn motion(&mut self, finger: &S, x: f64, y: f64, t: Duration) -> Vec<(T, Outcome)> {
        match &mut self.active {
            Some(active) if active.finger == *finger => {
                active.at = (x, y);
                active.feed(|gesture| gesture.motion(x, y, t))
            }
            _ => Vec::new(),
        }
    }

    /// Time has passed without the finger moving.
    pub fn held(&mut self, t: Duration) -> Vec<(T, Outcome)> {
        match &mut self.active {
            Some(active) => {
                let (x, y) = active.at;
                active.feed(|gesture| gesture.motion(x, y, t))
            }
            None => Vec::new(),
        }
    }

    pub fn up(&mut self, finger: &S, x: f64, y: f64, t: Duration) -> Vec<(T, Outcome)> {
        self.active
            .take_if(|active| active.finger == *finger)
            .map(|mut active| active.feed(|gesture| gesture.up(x, y, t)))
            .unwrap_or_default()
    }

    pub fn cancel(&mut self) -> Vec<(T, Outcome)> {
        self.active
            .take()
            .map(|mut active| active.feed(Gesture::cancel))
            .unwrap_or_default()
    }

    pub fn is_active(&self, finger: &S) -> bool {
        self.active.as_ref().is_some_and(|a| a.finger == *finger)
    }

    pub fn is_following(&self) -> bool {
        self.active.is_some()
    }

    /// The targets below the finger that is followed.
    pub fn targets(&self) -> impl Iterator<Item = &T> {
        let gestures = self.active.iter().flat_map(|active| &active.gestures);
        gestures.map(|(target, _)| target)
    }
}

impl<S, T: Clone> Active<S, T> {
    fn feed(&mut self, mut step: impl FnMut(&mut Gesture) -> Outcome) -> Vec<(T, Outcome)> {
        let mut outcomes: Vec<_> = self
            .gestures
            .iter_mut()
            .map(|(target, gesture)| (target.clone(), step(gesture)))
            .collect();
        if outcomes
            .iter()
            .any(|(_, outcome)| *outcome == Outcome::Hold)
        {
            // The finger is still down but must not turn the page as well.
            for ((_, gesture), (_, outcome)) in self.gestures.iter_mut().zip(&mut outcomes) {
                if *outcome == Outcome::None {
                    *outcome = gesture.cancel();
                }
            }
        }
        outcomes.retain(|(_, outcome)| *outcome != Outcome::None);
        outcomes
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TAP: Kind = Kind::Key { hold: false };
    const HOLD: Kind = Kind::Key { hold: true };

    fn ms(ms: u64) -> Duration {
        Duration::from_millis(ms)
    }

    fn pressed(kind: Kind) -> Gesture {
        let mut gesture = Gesture::new(kind);
        gesture.down(100.0, 100.0, ms(0));
        gesture
    }

    #[test]
    fn a_tap_may_move_12_px_but_not_13() {
        for (x, y, expected) in [
            (112.0, 100.0, Outcome::Tap),
            (100.0, 88.0, Outcome::Tap),
            (113.0, 100.0, Outcome::Cancelled),
            (100.0, 113.0, Outcome::Cancelled),
            (110.0, 110.0, Outcome::Cancelled),
        ] {
            assert_eq!(pressed(TAP).up(x, y, ms(50)), expected, "{x} {y}");
        }
    }

    #[test]
    fn returning_to_the_start_does_not_revive_a_tap() {
        let mut gesture = pressed(TAP);
        assert_eq!(gesture.motion(113.0, 100.0, ms(10)), Outcome::Cancelled);
        assert_eq!(gesture.motion(100.0, 100.0, ms(20)), Outcome::None);
        assert_eq!(gesture.up(100.0, 100.0, ms(30)), Outcome::None);
    }

    #[test]
    fn hold_fires_once_after_800_ms_while_the_finger_is_down() {
        let mut gesture = pressed(HOLD);
        assert_eq!(gesture.motion(100.0, 100.0, ms(790)), Outcome::None);
        assert_eq!(gesture.motion(100.0, 100.0, ms(800)), Outcome::Hold);
        assert_eq!(gesture.motion(100.0, 100.0, ms(900)), Outcome::None);
        assert_eq!(gesture.up(100.0, 100.0, ms(950)), Outcome::None);
    }

    #[test]
    fn a_hold_key_ignores_a_short_tap_and_a_moved_finger() {
        assert_eq!(pressed(HOLD).up(100.0, 100.0, ms(790)), Outcome::Cancelled);
        let mut gesture = pressed(HOLD);
        assert_eq!(gesture.motion(113.0, 100.0, ms(300)), Outcome::Cancelled);
        assert_eq!(gesture.motion(100.0, 100.0, ms(900)), Outcome::None);
    }

    #[test]
    fn a_plain_key_can_be_pressed_for_long() {
        let mut gesture = pressed(TAP);
        assert_eq!(gesture.motion(100.0, 100.0, ms(2000)), Outcome::None);
        assert_eq!(gesture.up(100.0, 100.0, ms(2100)), Outcome::Tap);
    }

    #[test]
    fn nothing_happens_after_cancel() {
        for kind in [TAP, HOLD, Kind::Slider, Kind::Page, Kind::Scroll] {
            let mut gesture = pressed(kind);
            assert_eq!(gesture.cancel(), Outcome::Cancelled);
            assert_eq!(gesture.motion(200.0, 100.0, ms(900)), Outcome::None);
            assert_eq!(gesture.up(100.0, 100.0, ms(901)), Outcome::None);
            assert_eq!(gesture.cancel(), Outcome::None);
        }
    }

    #[test]
    fn a_slider_reports_the_distance_from_the_start() {
        let mut gesture = pressed(Kind::Slider);
        assert_eq!(gesture.motion(112.0, 100.0, ms(10)), Outcome::None);
        assert_eq!(gesture.motion(113.0, 100.0, ms(20)), Outcome::DragX(13.0));
        assert_eq!(gesture.motion(80.0, 160.0, ms(30)), Outcome::DragX(-20.0));
        // Lifting the finger is told apart from moving it.
        assert_eq!(gesture.up(105.0, 100.0, ms(40)), Outcome::DragEnd(5.0));
        assert_eq!(
            pressed(Kind::Slider).up(160.0, 100.0, ms(40)),
            Outcome::DragEnd(60.0)
        );
    }

    #[test]
    fn a_slider_can_be_tapped() {
        assert_eq!(pressed(Kind::Slider).up(105.0, 105.0, ms(40)), Outcome::Tap);
    }

    #[test]
    fn a_vertical_movement_never_drags_a_slider() {
        let mut gesture = pressed(Kind::Slider);
        assert_eq!(gesture.motion(105.0, 120.0, ms(10)), Outcome::Cancelled);
        assert_eq!(gesture.motion(300.0, 120.0, ms(20)), Outcome::None);
        assert_eq!(gesture.up(300.0, 120.0, ms(30)), Outcome::None);
    }

    #[test]
    fn a_page_is_swiped_once_per_touch_against_the_finger() {
        let mut gesture = pressed(Kind::Page);
        assert_eq!(gesture.motion(70.0, 100.0, ms(10)), Outcome::None);
        assert_eq!(gesture.motion(50.0, 105.0, ms(20)), Outcome::SwipePage(1));
        assert_eq!(gesture.motion(300.0, 105.0, ms(30)), Outcome::None);
        assert_eq!(gesture.up(300.0, 105.0, ms(40)), Outcome::None);
        // A flick can end before any motion was reported.
        assert_eq!(
            pressed(Kind::Page).up(200.0, 100.0, ms(40)),
            Outcome::SwipePage(-1)
        );
    }

    #[test]
    fn a_page_ignores_taps_and_vertical_movement() {
        assert_eq!(pressed(Kind::Page).up(100.0, 100.0, ms(40)), Outcome::None);
        let mut gesture = pressed(Kind::Page);
        assert_eq!(gesture.motion(105.0, 120.0, ms(10)), Outcome::Cancelled);
        assert_eq!(gesture.motion(300.0, 120.0, ms(20)), Outcome::None);
    }

    #[test]
    fn a_scroll_area_reports_the_vertical_distance() {
        let mut gesture = pressed(Kind::Scroll);
        assert_eq!(gesture.motion(100.0, 112.0, ms(10)), Outcome::None);
        assert_eq!(gesture.motion(105.0, 113.0, ms(20)), Outcome::DragY(13.0));
        assert_eq!(gesture.motion(300.0, 60.0, ms(30)), Outcome::DragY(-40.0));
        assert_eq!(gesture.up(300.0, 50.0, ms(40)), Outcome::DragEnd(-50.0));
        assert_eq!(pressed(Kind::Scroll).up(100.0, 100.0, ms(9)), Outcome::None);
    }

    /// Dimming and scrolling exclude each other, whatever the finger does later.
    #[test]
    fn the_first_12_px_decide_between_a_slider_and_the_area_around_it() {
        let touched = || {
            let mut touch = Touch::default();
            let targets = [("light", Kind::Slider), ("zone", Kind::Scroll)];
            touch.down(1, targets, 100.0, 100.0);
            touch
        };
        for degrees in 0..360 {
            let (sin, cos) = f64::from(degrees).to_radians().sin_cos();
            let (x, y) = (100.0 + 13.0 * cos, 100.0 + 13.0 * sin);
            let mut touch = touched();
            let first = touch.motion(&1, x, y, ms(10));
            let sideways = (x - 100.0).abs() >= (y - 100.0).abs();
            let expected = if sideways {
                [
                    ("light", Outcome::DragX(x - 100.0)),
                    ("zone", Outcome::Cancelled),
                ]
            } else {
                [
                    ("light", Outcome::Cancelled),
                    ("zone", Outcome::DragY(y - 100.0)),
                ]
            };
            assert_eq!(first, expected, "{degrees}");
            // Across the other direction and back to the start.
            let (target, middle, end) = if sideways {
                ("light", Outcome::DragX(5.0), Outcome::DragEnd(0.0))
            } else {
                ("zone", Outcome::DragY(90.0), Outcome::DragEnd(0.0))
            };
            assert_eq!(touch.motion(&1, 105.0, 190.0, ms(20)), [(target, middle)]);
            assert_eq!(touch.up(&1, 100.0, 100.0, ms(30)), [(target, end)]);
        }
    }

    #[test]
    fn scrolling_never_taps_what_is_below_the_finger() {
        for kind in [TAP, HOLD, Kind::Slider] {
            let mut touch = Touch::default();
            touch.down(1, [("tile", kind), ("zone", Kind::Scroll)], 100.0, 100.0);
            let expected = [("tile", Outcome::Cancelled), ("zone", Outcome::DragY(20.0))];
            assert_eq!(touch.motion(&1, 100.0, 120.0, ms(10)), expected);
            let end = [("zone", Outcome::DragEnd(0.0))];
            assert_eq!(touch.up(&1, 100.0, 100.0, ms(20)), end);
        }
    }

    /// A key inside a page, touched by finger 1.
    fn touched(kind: Kind) -> Touch<u32, &'static str> {
        let mut touch = Touch::default();
        assert!(touch.down(1, [("key", kind), ("page", Kind::Page)], 100.0, 100.0));
        touch
    }

    #[test]
    fn a_swipe_that_starts_on_a_key_only_changes_the_page() {
        let mut touch = touched(TAP);
        assert_eq!(
            touch.motion(&1, 40.0, 100.0, ms(50)),
            [("key", Outcome::Cancelled), ("page", Outcome::SwipePage(1))]
        );
        assert_eq!(touch.up(&1, 40.0, 100.0, ms(60)), []);
    }

    #[test]
    fn a_second_finger_neither_acts_nor_disturbs_the_first() {
        let mut touch = touched(TAP);
        assert!(!touch.down(2, [("other", TAP)], 300.0, 100.0));
        assert_eq!(touch.motion(&2, 900.0, 100.0, ms(10)), []);
        assert_eq!(touch.up(&2, 300.0, 100.0, ms(20)), []);
        assert_eq!(touch.up(&1, 100.0, 100.0, ms(30)), [("key", Outcome::Tap)]);
        assert!(touch.down(3, [("key", TAP)], 0.0, 0.0));
    }

    #[test]
    fn after_a_hold_the_same_touch_does_nothing_more() {
        let mut touch = touched(HOLD);
        assert_eq!(touch.held(ms(799)), []);
        assert_eq!(
            touch.held(ms(800)),
            [("key", Outcome::Hold), ("page", Outcome::Cancelled)]
        );
        assert_eq!(touch.motion(&1, 0.0, 100.0, ms(900)), []);
        assert_eq!(touch.up(&1, 0.0, 100.0, ms(950)), []);
    }

    #[test]
    fn a_hold_is_measured_where_the_finger_is_now() {
        let mut touch = touched(HOLD);
        assert_eq!(touch.motion(&1, 108.0, 100.0, ms(100)), []);
        assert_eq!(touch.held(ms(800))[0], ("key", Outcome::Hold));
    }

    #[test]
    fn a_cancelled_touch_triggers_nothing() {
        let mut touch = touched(TAP);
        assert_eq!(
            touch.cancel(),
            [("key", Outcome::Cancelled), ("page", Outcome::Cancelled)]
        );
        assert_eq!(touch.up(&1, 100.0, 100.0, ms(10)), []);
        assert_eq!(touch.cancel(), []);
    }
}
