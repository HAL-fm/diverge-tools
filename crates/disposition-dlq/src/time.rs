//! Instants arrive as text and stay text: this crate owns no clock.
//!
//! `check` is a structural RFC 3339 check - a real calendar date, a real time of day, an optional
//! fraction and a mandatory offset - and it refuses rather than normalises, because a record whose
//! instant nobody can parse is a record whose ordering is a guess.
//!
//! # Why there is no conversion to an instant
//!
//! Turning `2026-12-26T10:00:00+02:00` into an integer needs a civil-calendar algorithm and a leap
//! second policy, and both are the deployment's to choose. This crate therefore compares no
//! timestamps: it checks that one is well formed and leaves ordering to the caller that owns a
//! clock, which is what lets a test assert on a refusal without owning time either.

use crate::Refusal;

/// Whether `text` is an RFC 3339 timestamp with a real date and time of day.
///
/// # Errors
///
/// [`Refusal::InvalidTimestamp`], naming the field, the text and the first thing wrong with it.
pub(crate) fn check(field: &str, text: &str) -> Result<(), Refusal> {
    let bad = |problem: &'static str| Refusal::InvalidTimestamp {
        field: field.to_owned(),
        text: text.to_owned(),
        problem,
    };
    let bytes = text.as_bytes();
    if bytes.len() < 20 {
        return Err(bad("shorter than a full date and time"));
    }
    for (index, expected) in [(4, b'-'), (7, b'-'), (10, b'T'), (13, b':'), (16, b':')] {
        if bytes.get(index) != Some(&expected) {
            return Err(bad("not shaped like YYYY-MM-DDTHH:MM:SS"));
        }
    }
    let digits = |from: usize, to: usize| -> Result<i64, Refusal> {
        let mut value = 0_i64;
        for byte in bytes.get(from..to).ok_or_else(|| bad("truncated"))? {
            if !byte.is_ascii_digit() {
                return Err(bad("a date or time field is not a number"));
            }
            value = value * 10 + i64::from(byte - b'0');
        }
        Ok(value)
    };
    let (year, month, day) = (digits(0, 4)?, digits(5, 7)?, digits(8, 10)?);
    let (hour, minute, second) = (digits(11, 13)?, digits(14, 16)?, digits(17, 19)?);
    if !(1..=12).contains(&month) {
        return Err(bad("month is not 1..=12"));
    }
    if day < 1 || day > i64::from(days_in_month(year, month as u32)) {
        return Err(bad("day does not exist in that month"));
    }
    if hour > 23 || minute > 59 || second > 59 {
        return Err(bad("time of day is out of range"));
    }
    // An optional fraction, then an offset. A timestamp with no offset is not RFC 3339: local time
    // is not a fact about the record, it is a fact about the machine that wrote it.
    let mut index = 19;
    if bytes.get(index) == Some(&b'.') {
        index += 1;
        let start = index;
        while bytes.get(index).is_some_and(u8::is_ascii_digit) {
            index += 1;
        }
        if index == start || index - start > 9 {
            return Err(bad(
                "fractional seconds are empty or longer than nanoseconds",
            ));
        }
    }
    match bytes.get(index) {
        Some(b'Z') if index + 1 == bytes.len() => Ok(()),
        Some(b'+' | b'-') => {
            if index + 6 != bytes.len() || bytes.get(index + 3) != Some(&b':') {
                return Err(bad("offset is not shaped like +HH:MM"));
            }
            let hours = digits(index + 1, index + 3)?;
            let minutes = digits(index + 4, index + 6)?;
            if hours > 23 || minutes > 59 {
                return Err(bad("offset is out of range"));
            }
            Ok(())
        }
        Some(b'Z') => Err(bad("a trailing Z must end the text")),
        _ => Err(bad("no UTC designator and no numeric offset")),
    }
}

fn days_in_month(year: i64, month: u32) -> u32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if (year % 4 == 0 && year % 100 != 0) || year % 400 == 0 => 29,
        2 => 28,
        _ => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::check;

    #[test]
    fn a_utc_instant_and_an_offset_instant_both_check() {
        assert!(check("at", "2026-12-26T10:00:00Z").is_ok());
        assert!(check("at", "2026-12-26T10:00:00+02:00").is_ok());
        assert!(check("at", "2026-12-26T10:00:00.123456789-05:00").is_ok());
        assert!(check("at", "2024-02-29T00:00:00Z").is_ok());
    }

    #[test]
    fn prose_and_a_missing_offset_are_refused() {
        for text in [
            "yesterday",
            "2026-12-26",
            "2026-12-26T10:00:00",
            "2026-13-26T10:00:00Z",
            "2026-12-32T10:00:00Z",
            "2025-02-29T10:00:00Z",
            "2026-12-26T24:00:00Z",
            "2026-12-26T10:00:00Z ",
            "2026-12-26T10:00:00.Z",
        ] {
            assert!(check("at", text).is_err(), "{text:?} was accepted");
        }
    }
}
