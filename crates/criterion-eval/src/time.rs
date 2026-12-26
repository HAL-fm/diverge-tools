//! An instant, checked for shape rather than compared.
//!
//! This is not a date library. It answers one question - "is this an RFC 3339 timestamp of an instant
//! that exists?" - because a receipt carries the instant a judgement was made at, and a receipt with
//! `"yesterday"` in it is not a receipt of when anything happened. A declared `format` is not a check
//! either: a validator that does not enforce `format` accepts the word, so the shape is checked here
//! instead, down to the separators, a date that exists, a time of day that exists, a fraction of one
//! to nine digits, and an offset that closes the text.
//!
//! Nothing is normalised and nothing is ordered. Two instants written with different offsets are two
//! strings here, and deciding which came first needs a civil-calendar conversion and a trust decision
//! this crate does not own - a consumer with a clock does that.

use crate::Error;

/// Check that a text is an RFC 3339 instant: a real date, a real time of day, a real offset.
///
/// # Errors
///
/// [`Error::InvalidTimestamp`] naming the field, the text and the first thing wrong with it.
pub(crate) fn check_instant(field: &'static str, text: &str) -> Result<(), Error> {
    let bad = |problem: &'static str| Error::InvalidTimestamp {
        field,
        text: text.to_owned(),
        problem,
    };
    let bytes = text.as_bytes();
    if bytes.len() < 20 {
        return Err(bad("it is shorter than an instant"));
    }
    for (index, expected) in [(4, b'-'), (7, b'-'), (10, b'T'), (13, b':'), (16, b':')] {
        if bytes.get(index) != Some(&expected) {
            return Err(bad("the separators are not where an instant puts them"));
        }
    }
    let digits = |from: usize, to: usize| -> Result<i64, Error> {
        let Some(slice) = bytes.get(from..to) else {
            return Err(bad("it ends in the middle of a number"));
        };
        let mut value = 0_i64;
        for byte in slice {
            if !byte.is_ascii_digit() {
                return Err(bad("it carries something that is not a digit"));
            }
            value = value * 10 + i64::from(byte - b'0');
        }
        Ok(value)
    };
    let (year, month, day) = (digits(0, 4)?, digits(5, 7)?, digits(8, 10)?);
    let (hour, minute, second) = (digits(11, 13)?, digits(14, 16)?, digits(17, 19)?);
    if !(1..=12).contains(&month) || day < 1 || day > i64::from(days_in_month(year, month as u32)) {
        return Err(bad("the date does not exist"));
    }
    if hour > 23 || minute > 59 || second > 59 {
        return Err(bad("the time of day does not exist"));
    }
    // An optional fraction, then an offset that closes the text.
    let mut index = 19;
    if bytes.get(index) == Some(&b'.') {
        index += 1;
        let start = index;
        while bytes.get(index).is_some_and(u8::is_ascii_digit) {
            index += 1;
        }
        let length = index - start;
        if length == 0 || length > 9 {
            return Err(bad("the fraction is not one to nine digits"));
        }
    }
    match bytes.get(index) {
        Some(b'Z') if index + 1 == bytes.len() => Ok(()),
        Some(b'+' | b'-') => {
            if index + 6 != bytes.len() || bytes.get(index + 3) != Some(&b':') {
                return Err(bad("the offset is not +hh:mm or -hh:mm"));
            }
            let hours = digits(index + 1, index + 3)?;
            let minutes = digits(index + 4, index + 6)?;
            if hours > 23 || minutes > 59 {
                return Err(bad("the offset is not a time of day"));
            }
            Ok(())
        }
        _ => Err(bad("it does not end in Z or an offset")),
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
