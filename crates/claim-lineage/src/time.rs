//! Instants arrive as text and stay text: this crate owns no clock.
//!
//! `check` is a structural RFC 3339 check - a real calendar date, a real time of day, an optional
//! fraction and a mandatory offset - and it refuses rather than normalises, because a claim whose
//! instant nobody can parse is a claim whose ordering is a guess.
//!
//! # Why there is no conversion to an instant
//!
//! Turning `2026-12-26T10:00:00+02:00` into an integer needs a civil-calendar algorithm and a leap
//! second policy, and both are the deployment's to choose. This crate therefore compares no
//! timestamps - it keeps them in the order the claims were recorded in, which is the order the store
//! appended them - and it checks only that an instant is well formed. That is what lets a test
//! assert on a refusal without owning time.

use crate::Refusal;

/// Whether `text` is an RFC 3339 timestamp with a real date and a real time of day.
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
    let Some(year) = number(bytes, 0, 4) else {
        return Err(bad("the year is not four decimal digits"));
    };
    let Some(month) = number(bytes, 5, 2) else {
        return Err(bad("the month is not two decimal digits"));
    };
    let Some(day) = number(bytes, 8, 2) else {
        return Err(bad("the day is not two decimal digits"));
    };
    let Some(hour) = number(bytes, 11, 2) else {
        return Err(bad("the hour is not two decimal digits"));
    };
    let Some(minute) = number(bytes, 14, 2) else {
        return Err(bad("the minute is not two decimal digits"));
    };
    let Some(second) = number(bytes, 17, 2) else {
        return Err(bad("the second is not two decimal digits"));
    };
    if !(1..=12).contains(&month) {
        return Err(bad("the month is not 1 to 12"));
    }
    if day == 0 || day > days_in(year, month) {
        return Err(bad("the day is not a day of that month"));
    }
    if hour > 23 {
        return Err(bad("the hour is not 0 to 23"));
    }
    if minute > 59 {
        return Err(bad("the minute is not 0 to 59"));
    }
    if second > 59 {
        return Err(bad(
            "the second is not 0 to 59, and a leap second is not assumed",
        ));
    }
    let mut at = 19;
    if bytes.get(at) == Some(&b'.') {
        at += 1;
        let start = at;
        while bytes.get(at).is_some_and(u8::is_ascii_digit) {
            at += 1;
        }
        let run = at - start;
        if run == 0 {
            return Err(bad("the fraction carries no digits"));
        }
        if run > 9 {
            return Err(bad("the fraction is longer than nine digits"));
        }
    }
    let Some(offset) = bytes.get(at..) else {
        return Err(bad("truncated"));
    };
    if offset == b"Z" {
        return Ok(());
    }
    if offset.len() != 6 || !matches!(offset.first(), Some(b'+' | b'-')) || offset[3] != b':' {
        return Err(bad("no offset: Z, +HH:MM or -HH:MM is required"));
    }
    let Some(offset_hour) = number(offset, 1, 2) else {
        return Err(bad("the offset hour is not two decimal digits"));
    };
    let Some(offset_minute) = number(offset, 4, 2) else {
        return Err(bad("the offset minute is not two decimal digits"));
    };
    if offset_hour > 23 || offset_minute > 59 {
        return Err(bad("the offset is out of range"));
    }
    Ok(())
}

/// Read `len` decimal digits starting at `at`, or nothing.
fn number(bytes: &[u8], at: usize, len: usize) -> Option<u32> {
    let mut value = 0_u32;
    for index in at..at.checked_add(len)? {
        let byte = *bytes.get(index)?;
        if !byte.is_ascii_digit() {
            return None;
        }
        value = value.checked_mul(10)?.checked_add(u32::from(byte - b'0'))?;
    }
    Some(value)
}

/// How many days the month of that year has.
fn days_in(year: u32, month: u32) -> u32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap(year) => 29,
        2 => 28,
        _ => 0,
    }
}

/// Whether a year has a leap day: divisible by 4, not by 100 unless by 400.
fn leap(year: u32) -> bool {
    (year.is_multiple_of(4) && !year.is_multiple_of(100)) || year.is_multiple_of(400)
}
