//! The clock reading a narrative shows.
//!
//! The reference parsed the event's timestamp with `datetime.fromisoformat` after rewriting `Z` to
//! `+00:00`, rendered the local wall clock as `%H:%M:%S UTC`, and fell back to the wall clock when
//! the timestamp was missing. Two things follow, and both are gotchas the story named:
//!
//! * the fallback read the machine's clock, so the same event rendered differently every call. Here
//!   the caller supplies the instant ([`Request::now`](crate::Request::now)) and the crate renders a
//!   fixed marker when it has none; nothing in this module can read a clock;
//! * the label was `UTC` and the value was not: an offset was dropped rather than applied. Here an
//!   offset moves the reading, so `2026-10-31T01:02:03-05:00` renders `06:02:03 UTC`.
//!
//! The accepted subset is the reference's, minus the forms its parser tolerated by accident:
//!
//! | form | example |
//! |---|---|
//! | extended date | `2026-10-31` |
//! | basic date | `20261031` |
//! | any single separator before a time | `2026-10-31T01:02:03`, `...t...`, `... 01:02:03` |
//! | seconds optional | `2026-10-31T01:02` |
//! | fractional seconds, `.` or `,` | `2026-10-31T01:02:03.500` |
//! | zone | `Z`, `+05:30`, `+0530`, `+05`, `-05:00:30` |
//! | hour 24 at exactly midnight | `2026-10-31T24:00:00` |
//!
//! A date with no time is midnight. Anything else -- a date that does not exist, an hour of 24 with
//! minutes or seconds set, a second of 60, a lower-case `z`, a time with no date, a word -- is
//! unreadable and renders the marker `just now`, which is what the reference did with an
//! unparseable value. The accepted subset was checked against the reference over nine hundred
//! generated values, and this table is the whole difference between the two.

use crate::event::Field;

/// What a narrative shows when it has no reading.
pub(crate) const UNKNOWN: &str = "just now";

const SECONDS_PER_DAY: i64 = 86_400;
const SECONDS_PER_HOUR: i64 = 3_600;
const SECONDS_PER_MINUTE: i64 = 60;

/// The reading a narrative shows for an event's timestamp.
///
/// A timestamp that is absent, null or empty text is the one the reference replaced with the wall
/// clock. Here it is replaced with the caller's instant, and with the marker when the caller has
/// none. A timestamp that is text but unreadable is the marker, and a timestamp that is not text is
/// unreadable too -- the reference's parse raised on it and its handler answered `just now`.
pub(crate) fn rendered(timestamp: Field<'_>, now: Option<&str>) -> String {
    let text = match timestamp {
        Field::Text(value) if !value.is_empty() => Some(value),
        Field::Text(_) | Field::Absent | Field::Null => now,
        Field::Integer(_) | Field::Boolean(_) => None,
    };
    match text.and_then(seconds_of_day_utc) {
        Some(seconds) => format_reading(seconds),
        None => UNKNOWN.to_owned(),
    }
}

/// A clock reading, `HH:MM:SS UTC`.
fn format_reading(seconds: i64) -> String {
    let hour = seconds / SECONDS_PER_HOUR;
    let minute = (seconds % SECONDS_PER_HOUR) / SECONDS_PER_MINUTE;
    let second = seconds % SECONDS_PER_MINUTE;
    format!("{hour:02}:{minute:02}:{second:02} UTC")
}

/// A timestamp converted to seconds since midnight UTC, or `None` when it is not readable.
fn seconds_of_day_utc(text: &str) -> Option<i64> {
    let mut span = Span::new(text);

    let year = span.fixed(4)?;
    let (month, day) = if span.eat(b'-') {
        let month = span.fixed(2)?;
        if !span.eat(b'-') {
            return None;
        }
        (month, span.fixed(2)?)
    } else {
        (span.fixed(2)?, span.fixed(2)?)
    };
    if !valid_date(year, month, day) {
        return None;
    }
    if span.done() {
        return Some(0);
    }

    // The date and the time must be separated: an 8-digit date followed by more digits is neither
    // form.
    if span.peek()?.is_ascii_digit() {
        return None;
    }
    span.bump()?;

    let hour = span.fixed(2)?;
    let (minute, second) = if span.eat(b':') {
        let minute = span.fixed(2)?;
        let second = if span.eat(b':') { span.fixed(2)? } else { 0 };
        (minute, second)
    } else {
        let minute = span.fixed(2)?;
        let second = if span.digit_ahead() {
            span.fixed(2)?
        } else {
            0
        };
        (minute, second)
    };

    // Fractional seconds are accepted and discarded: no reading this crate renders carries them.
    // Whether they are zero is not discarded, because the reference's parser accepted an hour of
    // 24 only at exactly midnight.
    let mut fraction_nonzero = false;
    if span.peek() == Some(b'.') || span.peek() == Some(b',') {
        span.bump()?;
        let mut digits = 0usize;
        while span.digit_ahead() {
            if span.peek() != Some(b'0') {
                fraction_nonzero = true;
            }
            span.bump()?;
            digits += 1;
        }
        if digits == 0 {
            return None;
        }
    }

    let offset = if span.done() { 0 } else { span.offset()? };
    // An hour of 24 is midnight, and only when nothing smaller is set.
    let hour = if hour == 24 {
        if minute != 0 || second != 0 || fraction_nonzero {
            return None;
        }
        0
    } else {
        hour
    };
    if minute > 59 || second > 59 || hour > 23 {
        return None;
    }

    let local = hour
        .checked_mul(SECONDS_PER_HOUR)?
        .checked_add(minute.checked_mul(SECONDS_PER_MINUTE)?)?
        .checked_add(second)?;
    Some(local.checked_sub(offset)?.rem_euclid(SECONDS_PER_DAY))
}

/// Is this a date that exists?
fn valid_date(year: i64, month: i64, day: i64) -> bool {
    let length = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap_year(year) => 29,
        2 => 28,
        _ => return false,
    };
    (1..=length).contains(&day)
}

/// Is this a leap year in the proleptic Gregorian calendar the reference used?
fn leap_year(year: i64) -> bool {
    year % 4 == 0 && (year % 100 != 0 || year % 400 == 0)
}

/// A byte cursor over the timestamp text.
///
/// Every step answers `Option`, so a short or malformed value ends the parse rather than the
/// process, and no index is ever taken without a bounds check.
struct Span<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Span<'a> {
    fn new(text: &'a str) -> Span<'a> {
        Span {
            bytes: text.as_bytes(),
            at: 0,
        }
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.at).copied()
    }

    fn bump(&mut self) -> Option<()> {
        self.at = self.at.checked_add(1)?;
        Some(())
    }

    fn eat(&mut self, byte: u8) -> bool {
        if self.peek() == Some(byte) {
            self.bump().is_some()
        } else {
            false
        }
    }

    /// Is the next byte an ASCII digit? False at the end of the value.
    fn digit_ahead(&self) -> bool {
        self.peek().is_some_and(|byte| byte.is_ascii_digit())
    }

    fn done(&self) -> bool {
        self.at >= self.bytes.len()
    }

    /// Exactly `count` ASCII digits, read as a number.
    fn fixed(&mut self, count: usize) -> Option<i64> {
        let mut value: i64 = 0;
        for _ in 0..count {
            let digit = self.peek()?;
            if !digit.is_ascii_digit() {
                return None;
            }
            self.bump()?;
            value = value
                .checked_mul(10)?
                .checked_add(i64::from(digit.checked_sub(b'0')?))?;
        }
        Some(value)
    }

    /// The zone, which must be the last thing in the value.
    fn offset(&mut self) -> Option<i64> {
        match self.peek()? {
            b'Z' => {
                self.bump()?;
                if !self.done() {
                    return None;
                }
                Some(0)
            }
            b'+' | b'-' => {
                let negative = self.peek()? == b'-';
                self.bump()?;
                let hours = self.fixed(2)?;
                let (minutes, seconds) = if self.eat(b':') {
                    let minutes = self.fixed(2)?;
                    let seconds = if self.eat(b':') { self.fixed(2)? } else { 0 };
                    (minutes, seconds)
                } else if self.digit_ahead() {
                    let minutes = self.fixed(2)?;
                    let seconds = if self.digit_ahead() {
                        self.fixed(2)?
                    } else {
                        0
                    };
                    (minutes, seconds)
                } else {
                    (0, 0)
                };
                if !self.done() {
                    return None;
                }
                if hours > 23 || minutes > 59 || seconds > 59 {
                    return None;
                }
                let magnitude = hours
                    .checked_mul(SECONDS_PER_HOUR)?
                    .checked_add(minutes.checked_mul(SECONDS_PER_MINUTE)?)?
                    .checked_add(seconds)?;
                if negative {
                    magnitude.checked_neg()
                } else {
                    Some(magnitude)
                }
            }
            _ => None,
        }
    }
}
