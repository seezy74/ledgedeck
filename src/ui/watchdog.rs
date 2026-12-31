//! Decides whether the states on the deck can still be believed. A hanging
//! backend reports nothing, so its last "muted" would stay for ever.

use std::time::Duration;

use crate::pulse::{LIMIT, Patience};
use crate::state::{Event, Integration};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Trust {
    Full,
    /// The backend hangs.
    None,
    /// It is back, but what the integration says may still be old.
    Waiting,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    /// Nothing that has been reported counts any more.
    Lost,
    /// All integrations have to be asked for a fresh report.
    Back,
    /// It will not come back.
    Final,
}

pub struct Watchdog {
    hanging: bool,
    patience: Patience,
    discord: Trust,
    hass: Trust,
}

impl Watchdog {
    pub fn new() -> Self {
        Self {
            hanging: false,
            patience: Patience::default(),
            discord: Trust::Full,
            hass: Trust::Full,
        }
    }

    /// To be called once every [`INTERVAL`](crate::pulse::INTERVAL). `age` is
    /// that of the latest sign of life. Only changes are returned.
    pub fn check(&mut self, age: Duration) -> Option<Verdict> {
        if self.patience.is_over(age) {
            return Some(Verdict::Final);
        }
        let hangs = age > LIMIT;
        if hangs == self.hanging {
            return None;
        }
        self.hanging = hangs;
        let (trust, verdict) = if hangs {
            (Trust::None, Verdict::Lost)
        } else {
            (Trust::Waiting, Verdict::Back)
        };
        self.discord = trust;
        self.hass = trust;
        Some(verdict)
    }

    /// Whether the user interface may show what this says.
    pub fn admits(&mut self, event: &Event) -> bool {
        match event {
            Event::Discord(_) => self.discord == Trust::Full,
            Event::HassLink(_) | Event::HassNoLogin(_) | Event::Entity(_) => {
                self.hass == Trust::Full
            }
            Event::Anew(integration) => {
                let trust = match integration {
                    Integration::Discord => &mut self.discord,
                    Integration::Hass => &mut self.hass,
                };
                if *trust == Trust::Waiting {
                    *trust = Trust::Full;
                }
                true
            }
            _ => true,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::discord::{DiscordState, Voice};
    use crate::hass::EntityState;
    use crate::state::Link;

    /// The clock and the latest beat, both in milliseconds.
    struct Time {
        watchdog: Watchdog,
        now: u64,
        beat: u64,
    }

    impl Time {
        fn new() -> Self {
            Self {
                watchdog: Watchdog::new(),
                now: 0,
                beat: 0,
            }
        }

        fn check(&mut self) -> Option<Verdict> {
            let age = Duration::from_millis(self.now - self.beat);
            self.watchdog.check(age)
        }

        /// A check every second.
        fn pass(&mut self, seconds: u64, beating: bool) -> Vec<(u64, Verdict)> {
            let mut seen = Vec::new();
            for _ in 0..seconds {
                self.now += 1000;
                if beating {
                    self.beat = self.now - 700;
                }
                seen.extend(self.check().map(|verdict| (self.now, verdict)));
            }
            seen
        }
    }

    fn muted() -> Event {
        Event::Discord(DiscordState {
            link: Link::Online,
            voice: Some(Voice {
                mute: true,
                deaf: false,
            }),
            pending: false,
            error: false,
        })
    }

    fn home() -> [Event; 2] {
        let sensor = EntityState::Sensor {
            id: "sensor.a".into(),
            name: "A".into(),
            value: None,
            unit: None,
        };
        [Event::Entity(sensor), Event::HassLink(Link::Online)]
    }

    fn admits_home(watchdog: &mut Watchdog) -> bool {
        let [entity, link] = home().map(|event| watchdog.admits(&event));
        assert_eq!(entity, link);
        entity
    }

    #[test]
    fn a_beating_backend_is_believed() {
        let mut time = Time::new();
        assert_eq!(time.pass(3600, true), []);
        assert!(time.watchdog.admits(&muted()));
        assert!(admits_home(&mut time.watchdog));
        // A little late is no reason either.
        assert_eq!(time.pass(4, false), []);
        assert_eq!(time.pass(60, true), []);
    }

    #[test]
    fn more_than_five_seconds_without_a_beat_are_reported_once() {
        let mut watchdog = Watchdog::new();
        assert_eq!(watchdog.check(Duration::from_millis(5000)), None);
        let late = Duration::from_millis(5001);
        assert_eq!(watchdog.check(late), Some(Verdict::Lost));
        let mut time = Time::new();
        time.pass(10, true);
        assert_eq!(time.pass(29, false), [(15_000, Verdict::Lost)]);
        assert!(!time.watchdog.admits(&muted()));
        assert!(!admits_home(&mut time.watchdog));
        // The latest beat was at 9.3 seconds.
        assert_eq!(time.pass(1, false), [(40_000, Verdict::Final)]);
    }

    #[test]
    fn a_backend_that_comes_back_in_time_is_not_given_up() {
        let mut time = Time::new();
        for _ in 0..10 {
            time.pass(10, true);
            let expected = [Verdict::Lost, Verdict::Back];
            let seen = [time.pass(29, false), time.pass(1, true)].concat();
            assert_eq!(
                seen.into_iter().map(|(_, v)| v).collect::<Vec<_>>(),
                expected
            );
        }
    }

    /// What is still in the queue may be from before.
    #[test]
    fn after_the_return_each_integration_counts_from_its_fresh_report_on() {
        let mut time = Time::new();
        time.pass(10, false);
        assert_eq!(time.pass(10, true), [(11_000, Verdict::Back)]);
        let watchdog = &mut time.watchdog;
        assert!(!watchdog.admits(&muted()));
        assert!(!admits_home(watchdog));
        watchdog.admits(&Event::Anew(Integration::Hass));
        assert!(admits_home(watchdog));
        assert!(!watchdog.admits(&muted()));
        watchdog.admits(&Event::Anew(Integration::Discord));
        assert!(watchdog.admits(&muted()));
        assert!(admits_home(watchdog));
    }

    #[test]
    fn an_answer_that_arrives_during_the_next_hang_does_not_count() {
        let mut time = Time::new();
        time.pass(10, false);
        time.pass(1, true);
        assert_eq!(time.pass(10, false).len(), 1);
        time.watchdog.admits(&Event::Anew(Integration::Discord));
        assert!(!time.watchdog.admits(&muted()));
        assert_eq!(time.pass(1, true).len(), 1);
        assert!(!time.watchdog.admits(&muted()));
        time.watchdog.admits(&Event::Anew(Integration::Discord));
        assert!(time.watchdog.admits(&muted()));
    }

    /// The clock normally stands still meanwhile. If it did not, the deck would
    /// have to find its way back as well, whoever wakes up first.
    #[test]
    fn a_suspended_computer_leaves_nothing_stuck() {
        const NIGHT: u64 = 8 * 3600 * 1000;
        for beat_first in [false, true] {
            let mut time = Time::new();
            time.pass(10, true);
            time.now += NIGHT;
            if beat_first {
                time.beat = time.now;
            }
            let lost = time.check() == Some(Verdict::Lost);
            assert_eq!(lost, !beat_first);
            let back = time.pass(10, true).len();
            assert_eq!(back, usize::from(lost));
            for integration in [Integration::Discord, Integration::Hass] {
                time.watchdog.admits(&Event::Anew(integration));
            }
            assert!(time.watchdog.admits(&muted()));
            assert!(admits_home(&mut time.watchdog));
            assert_eq!(time.pass(60, true), []);
        }
    }

    #[test]
    fn everything_else_is_shown_in_any_case() {
        let mut watchdog = Watchdog::new();
        watchdog.check(Duration::from_secs(60));
        assert!(watchdog.admits(&Event::Volume(None)));
        assert!(watchdog.admits(&Event::Media(None)));
    }
}
