//! The clock seam, and the test clock this crate ships.
//!
//! Nothing here reads a system clock. Every method that needs to know what time it is takes a
//! [`Clock`] from the caller, which is what lets a test hold the clock still, step it by one
//! nanosecond, and assert that a cooldown is still in force at the last instant before it elapses.
//!
//! An [`Instant`] is time since an origin the clock chose, held as a [`Duration`]. It is
//! deliberately not a civil timestamp: this crate never renders a date, never orders two different
//! clocks, and the only arithmetic it performs is "add this cooldown" and "how far is it from here
//! to there". A caller whose clock counts from process start, from the Unix epoch, or from
//! something else entirely can hand over the same shape.

use std::cell::Cell;
use std::time::Duration;

/// An instant on the caller's clock, as time since an origin that clock chose.
///
/// The ordering is the clock's ordering: `a < b` means `a` is earlier than `b` on that clock. An
/// instant is only comparable with another instant from the same clock, and the crate never mixes
/// two.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct Instant {
    since_origin: Duration,
}

impl Instant {
    /// The origin itself, which is what a clock that has just started reports.
    pub const ZERO: Self = Self {
        since_origin: Duration::ZERO,
    };

    /// An instant `since_origin` after the clock's origin.
    #[must_use]
    pub const fn from_duration(since_origin: Duration) -> Self {
        Self { since_origin }
    }

    /// How far after the origin this instant sits.
    #[must_use]
    pub const fn since_origin(self) -> Duration {
        self.since_origin
    }

    /// This instant moved forward by `by`, or `None` when that would run past what a [`Duration`]
    /// can hold.
    ///
    /// A cooldown whose end is not representable is treated as one that has not elapsed, rather
    /// than as one that ended at the far edge of the range: the refusal to overflow must not read
    /// as permission to act.
    #[must_use]
    pub const fn checked_add(self, by: Duration) -> Option<Self> {
        match self.since_origin.checked_add(by) {
            Some(sum) => Some(Self { since_origin: sum }),
            None => None,
        }
    }
}

/// A clock the caller owns.
///
/// The trait has one method and makes no promise that the clock is monotonic, because a real one is
/// not: a network step, a suspended machine and a hand-set clock all move backwards. The crate's
/// answer to a backwards step is decided where the comparison is made, and documented on
/// [`crate::Hysteresis::is_action_suppressed_by_hysteresis`], rather than asserted here about a
/// clock this crate cannot inspect.
pub trait Clock {
    /// What time it is, by this clock.
    fn now(&self) -> Instant;
}

/// A clock a test moves, to exactly the instants the test chooses.
///
/// It holds its instant in a [`Cell`], so [`TestClock::advance`] and [`TestClock::set`] take
/// `&self`: a test can hold one clock, pass it to several values that each take `&dyn Clock`, and
/// still step it. That makes it `Clone` but not `Sync` - it is a test aid for one thread, which is
/// all a deterministic test needs.
#[derive(Debug, Clone, Default)]
pub struct TestClock {
    current: Cell<Instant>,
}

impl TestClock {
    /// A clock reading `start`.
    #[must_use]
    pub fn new(start: Instant) -> Self {
        Self {
            current: Cell::new(start),
        }
    }

    /// A clock reading `start` after the origin.
    #[must_use]
    pub fn from_duration(start: Duration) -> Self {
        Self::new(Instant::from_duration(start))
    }

    /// Move the clock forward by `by`.
    ///
    /// A step that would carry the clock past what a [`Duration`] can hold stops at the largest
    /// representable instant instead of panicking, which no test reaches and no caller depends on,
    /// but which keeps a test clock from being the only way this crate can panic.
    pub fn advance(&self, by: Duration) {
        let moved = self
            .current
            .get()
            .checked_add(by)
            .unwrap_or_else(|| Instant::from_duration(Duration::MAX));
        self.current.set(moved);
    }

    /// Set the clock to `to`, forwards or backwards. A test uses this to prove what a clock that
    /// stepped back does to a cooldown.
    pub fn set(&self, to: Instant) {
        self.current.set(to);
    }
}

impl Clock for TestClock {
    fn now(&self) -> Instant {
        self.current.get()
    }
}
