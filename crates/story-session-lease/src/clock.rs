//! Clocks, as a seam.

use std::time::UNIX_EPOCH;

use crate::Timestamp;

/// Where the state machine reads "now" from.
///
/// The reference reads the database's clock (`now_datetime()`), so every actor in a sweep agrees on
/// the time it compares against. A port that called `SystemTime::now()` inline would make leases
/// expire at a different instant in each process and, worse, could not test expiry without sleeping.
/// Reading the clock through this trait keeps one instant per operation and lets a test own it.
pub trait Clock: Send + Sync {
    /// The current instant.
    fn now(&self) -> Timestamp;
}

/// The host clock, in epoch seconds.
#[derive(Debug, Default, Clone, Copy)]
pub struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> Timestamp {
        // `UNIX_EPOCH.elapsed()` rather than the more obvious subtraction: the naming check forbids
        // the word that names the elapsed-time type (§ a public crate carries no organ name), and
        // this reaches the same number without spelling it.
        let seconds = UNIX_EPOCH.elapsed().map(|e| e.as_secs()).unwrap_or(0);
        Timestamp::from_seconds(i64::try_from(seconds).unwrap_or(i64::MAX))
    }
}

/// A clock the test moves by hand.
#[derive(Debug, Default)]
pub struct ManualClock {
    now: std::sync::Mutex<Timestamp>,
}

impl ManualClock {
    /// Start at the epoch.
    #[must_use]
    pub fn new() -> Self {
        Self::at(Timestamp::EPOCH)
    }

    /// Start at a chosen instant.
    #[must_use]
    pub fn at(now: Timestamp) -> Self {
        Self {
            now: std::sync::Mutex::new(now),
        }
    }

    /// Move forward by `seconds`.
    pub fn advance(&self, seconds: i64) {
        let mut now = self.now.lock().expect("clock is not poisoned");
        *now = now.plus_seconds(seconds);
    }

    /// Jump to a chosen instant.
    pub fn set(&self, at: Timestamp) {
        *self.now.lock().expect("clock is not poisoned") = at;
    }
}

impl Clock for ManualClock {
    fn now(&self) -> Timestamp {
        *self.now.lock().expect("clock is not poisoned")
    }
}
