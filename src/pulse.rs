//! A sign of life from a thread. The backend and the user interface watch each
//! other: if the backend hangs, nothing it has reported may stay on the deck,
//! and if either does so for good, only a new start helps.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::{Duration, Instant};

use crate::DECK_FAILED;

/// How often a thread beats, and how often the other one checks that.
pub const INTERVAL: Duration = Duration::from_secs(1);
/// A thread that has not given a sign of life for this long hangs.
pub const LIMIT: Duration = Duration::from_secs(5);
/// A thread that has not done so for this long will not come back.
const FINAL: Duration = Duration::from_secs(30);
/// This many checks in a row have to find the thread hanging. They would fit
/// into the time from [`LIMIT`] to [`FINAL`] even if each came a bit late.
const WITNESSED: u32 = 20;

/// Clones share the beat. The clock stands still while the computer sleeps, so
/// that waking up is no sign of a hanging thread.
#[derive(Debug, Clone)]
pub struct Pulse {
    born: Instant,
    /// Milliseconds from `born` to the latest beat.
    latest: Arc<AtomicU64>,
}

impl Pulse {
    /// The creation counts as the first beat.
    pub fn new() -> Self {
        Self {
            born: Instant::now(),
            latest: Arc::default(),
        }
    }

    /// Beats for as long as the thread gets round to it. Never ends.
    pub async fn run(&self) {
        loop {
            self.beat();
            tokio::time::sleep(INTERVAL).await;
        }
    }

    pub fn beat(&self) {
        let now = self.born.elapsed().as_millis();
        self.latest
            .store(u64::try_from(now).unwrap_or(u64::MAX), Relaxed);
    }

    /// Ends once the thread that should beat has to be given up.
    pub async fn stopped(&self) {
        let mut patience = Patience::default();
        while !patience.is_over(self.age()) {
            tokio::time::sleep(INTERVAL).await;
        }
    }

    /// How long ago the latest beat was.
    pub fn age(&self) -> Duration {
        let latest = Duration::from_millis(self.latest.load(Relaxed));
        self.born.elapsed().saturating_sub(latest)
    }
}

impl Default for Pulse {
    fn default() -> Self {
        Self::new()
    }
}

/// Decides when a hanging thread is given up. Wants to be asked once every
/// [`INTERVAL`].
#[derive(Debug, Default)]
pub struct Patience {
    /// Checks in a row that have found the thread hanging.
    witnessed: u32,
}

impl Patience {
    /// `age` is that of the latest beat. It does not suffice: if the whole
    /// program has stood still, whoever wakes up first would give up the other.
    pub fn is_over(&mut self, age: Duration) -> bool {
        if age <= LIMIT {
            self.witnessed = 0;
            return false;
        }
        self.witnessed = self.witnessed.saturating_add(1);
        age > FINAL && self.witnessed >= WITNESSED
    }
}

/// Ends the program at once, so that the service starts it again. `message` says
/// that and why.
pub fn give_up(message: &str) -> ! {
    tracing::error!("{message}");
    // Not `std::process::exit`: exit handlers may wait for the hanging thread.
    // SAFETY: `_exit` has no preconditions.
    unsafe { libc::_exit(DECK_FAILED.into()) }
}

#[cfg(test)]
mod tests {
    use std::process::Command;
    use std::{env, thread};

    use super::*;

    #[tokio::test]
    async fn the_beat_stops_with_the_thread_and_comes_back() {
        let pulse = Pulse::new();
        let watched = pulse.clone();
        thread::sleep(Duration::from_millis(60));
        assert!(watched.age() >= Duration::from_millis(60));
        tokio::select! {
            () = pulse.run() => panic!("no more beats"),
            () = async {
                tokio::time::sleep(Duration::from_millis(10)).await;
                assert!(watched.age() < Duration::from_millis(60));
                // Blocks the whole runtime, not only this part of it.
                thread::sleep(INTERVAL + Duration::from_millis(200));
                assert!(watched.age() > INTERVAL);
                tokio::time::sleep(Duration::from_millis(50)).await;
                assert!(watched.age() < INTERVAL);
            } => {}
        }
    }

    fn seconds(count: u64) -> Duration {
        Duration::from_secs(count)
    }

    /// The first of these checks, one a second, that gives up.
    fn over(ages: impl IntoIterator<Item = u64>) -> Option<usize> {
        let mut patience = Patience::default();
        ages.into_iter()
            .position(|age| patience.is_over(seconds(age)))
    }

    #[test]
    fn a_thread_is_given_up_after_more_than_30_seconds() {
        assert_eq!(over(0..=30), None);
        assert_eq!(over(0..=3600), Some(31));
        // Coming back in time starts everything anew.
        assert_eq!(over((0..=30).chain(0..=30).chain(0..=30)), None);
        assert_eq!(over([0; 3600]), None);
        // Checks that come a little late find it all the same.
        assert_eq!(over((0..=100).map(|check| check * 5 / 4)), Some(25));
    }

    /// The clock normally stands still meanwhile. If it did not, or if only the
    /// program was stopped, the other thread must get the chance to beat again.
    #[test]
    fn a_pause_of_the_whole_program_is_no_hanging_thread() {
        const NIGHT: u64 = 8 * 3600;
        assert_eq!(over([0, 0, NIGHT, 0, 0]), None);
        assert_eq!(over([0, 0, NIGHT, NIGHT + 1, NIGHT + 2, 0, 0]), None);
        assert_eq!(over([[0, NIGHT]; 100].concat()), None);
        // It hangs after waking up as well.
        assert!(over(NIGHT..NIGHT + 100).is_some());
    }

    const CHILD: &str = "LEDGEDECK_TEST_GIVE_UP";

    /// Only does something in the process that the next test starts.
    #[test]
    fn child_that_gives_up() {
        extern "C" fn hang() {
            thread::sleep(Duration::from_secs(20));
        }
        if env::var_os(CHILD).is_some() {
            // SAFETY: the handler is a plain function that lives for ever.
            unsafe { libc::atexit(hang) };
            give_up("Test");
        }
    }

    /// 1 would be the end of the session for the service, see data/ledgedeck.service.
    #[test]
    fn giving_up_is_a_failure_and_waits_for_no_exit_handler() {
        let begin = Instant::now();
        let status = Command::new(env::current_exe().unwrap())
            .args(["--exact", "pulse::tests::child_that_gives_up"])
            .env(CHILD, "1")
            .output()
            .unwrap()
            .status;
        assert_eq!(status.code(), Some(3));
        assert!(begin.elapsed() < Duration::from_secs(15));
    }
}
