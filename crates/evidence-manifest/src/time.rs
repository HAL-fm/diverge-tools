//! RFC 3339 timestamps: checked where they arrive, and normalised only where the rule normalises them.
//!
//! A timestamp is one of the two places a signature breaks silently -- the other is key order -- so this
//! module is deliberately strict about the *shape* and deliberately literal about the *spelling*:
//!
//! - [`check`] refuses anything that is not an RFC 3339 date-time with a real date and a real time of day.
//!   `yesterday`, `2026-13-01T00:00:00Z`, `2026-02-30T00:00:00Z` and `2026-09-22T25:00:00Z` are refusals,
//!   not warnings. This is the gap the reference schema declares and its validator does not enforce: the
//!   contract says `"format": "date-time"` and a `format` keyword that nothing checks passes anything.
//! - [`normalise`] rewrites an *aware* timestamp to UTC with a trailing `Z` and leaves a *naive* one exactly
//!   as written, because the canonical rule refuses to invent a zone for it. Guessing a zone is how a
//!   signature breaks silently.
//!
//! # Why the string is kept verbatim in a manifest
//!
//! The canonical rule normalises a value that the *loader typed as a timestamp* (an unquoted scalar in a
//! YAML document). It never touches a string, quoted or not. So a manifest whose `created_at` was written
//! `"2026-09-22T12:00:00+02:00"` keeps its offset in the canonical bytes, and a port that helpfully
//! rewrote it to `Z` would produce bytes no reference verifier reproduces -- a signature that fails over
//! nothing. [`check`] is therefore what manifest validation uses; [`normalise`] is used only when a loader
//! hands this crate a value it has already typed as a timestamp.
//!
//! ported: docs/canonicalization.md (the timestamp rule) and the normalisation in the canonical form
//! implementation this workspace shares

use crate::Error;

/// A date and a time of day, with an optional fraction, before any zone is applied.
struct Civil {
    year: i64,
    month: u32,
    day: u32,
    hour: u32,
    minute: u32,
    second: u32,
    fraction: Option<String>,
}

/// What a parsed timestamp carried: the civil time, and the offset if it had one.
struct Parsed {
    civil: Civil,
    offset_minutes: Option<i64>,
}

fn two_digits(bytes: &[u8], at: usize) -> Option<u32> {
    let high = *bytes.get(at)?;
    let low = *bytes.get(at + 1)?;
    if !high.is_ascii_digit() || !low.is_ascii_digit() {
        return None;
    }
    Some(u32::from(high - b'0') * 10 + u32::from(low - b'0'))
}

fn days_in_month(year: i64, month: u32) -> u32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if year % 4 == 0 && (year % 100 != 0 || year % 400 == 0) => 29,
        2 => 28,
        _ => 0,
    }
}

fn parse_date(text: &str) -> Option<(i64, u32, u32)> {
    let bytes = text.as_bytes();
    if bytes.len() != 10 || bytes[4] != b'-' || bytes[7] != b'-' {
        return None;
    }
    let year: i64 = text.get(0..4)?.parse().ok()?;
    let month = two_digits(bytes, 5)?;
    let day = two_digits(bytes, 8)?;
    if !(1..=12).contains(&month) || day == 0 || day > days_in_month(year, month) {
        return None;
    }
    Some((year, month, day))
}

fn parse_civil(text: &str) -> Option<Civil> {
    let bytes = text.as_bytes();
    if bytes.len() < 19 || bytes[10] != b'T' {
        return None;
    }
    let (year, month, day) = parse_date(text.get(0..10)?)?;
    if bytes[13] != b':' || bytes[16] != b':' {
        return None;
    }
    let hour = two_digits(bytes, 11)?;
    let minute = two_digits(bytes, 14)?;
    let second = two_digits(bytes, 17)?;
    if hour > 23 || minute > 59 || second > 59 {
        return None;
    }
    Some(Civil {
        year,
        month,
        day,
        hour,
        minute,
        second,
        fraction: None,
    })
}

/// The offset in minutes, and how much of the text it consumed.
fn parse_offset(text: &str) -> Option<(i64, usize)> {
    if text == "Z" || text == "z" {
        return Some((0, 1));
    }
    let bytes = text.as_bytes();
    let sign = match bytes.first()? {
        b'+' => 1,
        b'-' => -1,
        _ => return None,
    };
    let (hours, minutes, used) = if bytes.len() >= 6 && bytes[3] == b':' {
        (two_digits(bytes, 1)?, two_digits(bytes, 4)?, 6)
    } else if bytes.len() >= 5 {
        (two_digits(bytes, 1)?, two_digits(bytes, 3)?, 5)
    } else {
        return None;
    };
    if hours > 23 || minutes > 59 {
        return None;
    }
    Some((sign * (i64::from(hours) * 60 + i64::from(minutes)), used))
}

/// The whole grammar: a civil time, an optional fraction, and an optional offset -- with nothing left over.
fn parse(text: &str) -> Result<Parsed, Error> {
    let bad = || Error::InvalidTimestamp(text.to_owned());
    let mut civil = parse_civil(text).ok_or_else(bad)?;
    let mut rest = text.get(19..).ok_or_else(bad)?;

    if let Some(tail) = rest.strip_prefix('.') {
        let digits: String = tail.chars().take_while(char::is_ascii_digit).collect();
        // Six digits or none is what the rule writes; more than six cannot be reproduced, and zero digits
        // is a trailing dot.
        if digits.is_empty() || digits.len() > 6 {
            return Err(bad());
        }
        let padded = format!("{digits:0<6}");
        if padded != "000000" {
            civil.fraction = Some(padded);
        }
        rest = tail.get(digits.len()..).ok_or_else(bad)?;
    }

    if rest.is_empty() {
        return Ok(Parsed {
            civil,
            offset_minutes: None,
        });
    }

    let (offset_minutes, used) = parse_offset(rest).ok_or_else(bad)?;
    if used != rest.len() {
        return Err(bad());
    }
    Ok(Parsed {
        civil,
        offset_minutes: Some(offset_minutes),
    })
}

fn render(civil: &Civil, utc: bool) -> String {
    let mut out = format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}",
        civil.year, civil.month, civil.day, civil.hour, civil.minute, civil.second
    );
    if let Some(fraction) = &civil.fraction {
        out.push('.');
        out.push_str(fraction);
    }
    if utc {
        out.push('Z');
    }
    out
}

/// Whether a string is an RFC 3339 date-time with a real date and a real time of day.
///
/// The spelling is not touched: an offset stays an offset, a naive value stays naive.
///
/// # Errors
///
/// [`Error::InvalidTimestamp`], naming the text.
pub fn check(text: &str) -> Result<(), Error> {
    parse(text).map(|_| ())
}

/// The form the canonical rule writes: aware becomes UTC with a trailing `Z`, naive stays as written.
///
/// # Errors
///
/// [`Error::InvalidTimestamp`], naming the text.
pub fn normalise(text: &str) -> Result<String, Error> {
    let parsed = parse(text)?;
    let Some(offset_minutes) = parsed.offset_minutes else {
        // Naive: written as it is. The rule will not invent a zone.
        return Ok(render(&parsed.civil, false));
    };
    let days = days_from_civil(parsed.civil.year, parsed.civil.month, parsed.civil.day);
    let minutes = days * 1_440 + i64::from(parsed.civil.hour) * 60 + i64::from(parsed.civil.minute)
        - offset_minutes;
    let (days, minutes_of_day) = (minutes.div_euclid(1_440), minutes.rem_euclid(1_440));
    let (year, month, day) = civil_from_days(days);
    let utc = Civil {
        year,
        month,
        day,
        hour: u32::try_from(minutes_of_day / 60)
            .map_err(|_| Error::InvalidTimestamp(text.to_owned()))?,
        minute: u32::try_from(minutes_of_day % 60)
            .map_err(|_| Error::InvalidTimestamp(text.to_owned()))?,
        second: parsed.civil.second,
        fraction: parsed.civil.fraction,
    };
    Ok(render(&utc, true))
}

// Howard Hinnant's civil-date algorithms: exact, no timezone database, no leap seconds.
fn days_from_civil(year: i64, month: u32, day: u32) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = if year >= 0 { year } else { year - 399 } / 400;
    let year_of_era = year - era * 400;
    let shifted_month = (i64::from(month) + 9) % 12;
    let day_of_year = (153 * shifted_month + 2) / 5 + i64::from(day) - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let days = days + 719_468;
    let era = if days >= 0 { days } else { days - 146_096 } / 146_097;
    let day_of_era = days - era * 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let year = year_of_era + era * 400;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let shifted_month = (5 * day_of_year + 2) / 153;
    let day = u32::try_from(day_of_year - (153 * shifted_month + 2) / 5 + 1).unwrap_or(1);
    let month = u32::try_from(if shifted_month < 10 {
        shifted_month + 3
    } else {
        shifted_month - 9
    })
    .unwrap_or(1);
    (if month <= 2 { year + 1 } else { year }, month, day)
}
