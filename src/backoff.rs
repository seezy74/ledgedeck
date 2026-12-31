use std::time::Duration;

const FIRST: Duration = Duration::from_secs(1);
const LONGEST: Duration = Duration::from_secs(30);

/// Delays between reconnect attempts: 1, 2, 4 … at most 30 seconds.
#[derive(Debug)]
pub struct Backoff {
    delay: Duration,
}

impl Backoff {
    pub fn new() -> Self {
        Self { delay: FIRST }
    }

    #[expect(
        clippy::should_implement_trait,
        reason = "an endless delay source, not an iterator"
    )]
    pub fn next(&mut self) -> Duration {
        let current = self.delay;
        self.delay = (current * 2).min(LONGEST);
        current
    }

    pub fn reset(&mut self) {
        self.delay = FIRST;
    }
}

impl Default for Backoff {
    fn default() -> Self {
        Self::new()
    }
}
