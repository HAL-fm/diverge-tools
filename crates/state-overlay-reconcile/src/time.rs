//! Instants, and how far apart two of them are.
//!
//! A backflow entry carries the instant it was written, and the sweep compares that instant against a bound
//! the caller supplies — so the clock is a value here, not a call. There is no `SystemTime::now()` in this
//! crate: a test that flaked on a second boundary would be a test of the machine.

use std::fmt;

/// An instant, to nanosecond precision, in UTC.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
pub struct Timestamp {
    secs: i64,
    nanos: u32,
}

impl Timestamp {
    /// An instant from whole seconds since the Unix epoch.
    #[must_use]
    pub const fn from_secs(secs: i64) -> Self {
        Self { secs, nanos: 0 }
    }

    /// The same instant moved by whole seconds, which may be negative.
    ///
    /// Saturating rather than wrapping: an out-of-range offset is a caller's arithmetic error, and a
    /// timestamp that silently wrapped would put an entry at the wrong end of time.
    #[must_use]
    pub const fn shifted_secs(self, secs: i64) -> Self {
        Self {
            secs: self.secs.saturating_add(secs),
            nanos: self.nanos,
        }
    }

    /// The same instant moved by nanoseconds, which may be negative.
    #[must_use]
    pub const fn shifted_nanos(self, nanos: i64) -> Self {
        let total = self.epoch_nanos().saturating_add(nanos as i128);
        Self::from_epoch_nanos(total)
    }

    /// Whole seconds since the Unix epoch.
    #[must_use]
    pub const fn secs(self) -> i64 {
        self.secs
    }

    /// The sub-second part.
    #[must_use]
    pub const fn nanos(self) -> u32 {
        self.nanos
    }

    /// This instant as nanoseconds since the epoch.
    #[must_use]
    pub const fn epoch_nanos(self) -> i128 {
        self.secs as i128 * 1_000_000_000 + self.nanos as i128
    }

    /// How far `self` is after `earlier`, in nanoseconds. Negative when `self` is earlier.
    #[must_use]
    pub const fn age_nanos(self, earlier: Self) -> i128 {
        self.epoch_nanos() - earlier.epoch_nanos()
    }

    const fn from_epoch_nanos(nanos: i128) -> Self {
        let secs = nanos.div_euclid(1_000_000_000);
        let rem = nanos.rem_euclid(1_000_000_000);
        Self {
            secs: secs as i64,
            nanos: rem as u32,
        }
    }
}

impl fmt::Display for Timestamp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let days = self.secs.div_euclid(86_400);
        let seconds = self.secs.rem_euclid(86_400);
        let (year, month, day) = civil_from_days(days);
        write!(
            f,
            "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}",
            seconds / 3600,
            (seconds % 3600) / 60,
            seconds % 60
        )?;
        if self.nanos != 0 {
            let mut fraction = format!("{:09}", self.nanos);
            while fraction.ends_with('0') {
                fraction.pop();
            }
            write!(f, ".{fraction}")?;
        }
        f.write_str("Z")
    }
}

/// The date a day number falls on (Howard Hinnant's algorithm).
fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let year = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    (if month <= 2 { year + 1 } else { year }, month, day)
}
