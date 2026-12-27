//! The server's Retry-After, read as an ASCII decimal number of seconds and nothing else.
//!
//! A header is untrusted input. The reference handed the value to a general-purpose number parser,
//! which also accepts `nan`, `inf`, underscore separators and non-ASCII decimal digits -- four ways
//! for a header to name a delay no policy can act on. Here the grammar is a decimal number of
//! seconds with an optional fraction, and everything outside it is treated as though the header had
//! not been sent: the backoff is then used, which is what the reference did for every value its
//! parser rejected.
//!
//! An HTTP date is absent, as it was in the reference: honouring one means reading a clock this
//! crate does not have.

use crate::policy::Delay;

/// A wait the server named, in seconds: finite and not negative.
///
/// A zero is accepted here and ignored by the policy, which falls through to the backoff: zero
/// seconds is not a wait, and the reference's `> 0` gate did the same. The type exists so that a
/// value read from a header cannot be mistaken for a delay this crate computed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct RetryAfter(Delay);

impl RetryAfter {
    /// The wait in seconds.
    #[must_use]
    pub const fn as_secs_f64(self) -> f64 {
        self.0.as_secs_f64()
    }
}

/// The wait a Retry-After header names, or `None` when it names one this crate will not read.
///
/// Accepted: ASCII spaces and tabs around the value, an optional `+`, and a decimal number with an
/// optional fraction -- `5`, `5.5`, ` 5 `, `+5`, `.5`. Refused, and therefore absent: a negative
/// number, exponent notation, a trailing dot, an underscore separator, non-ASCII digits, `nan`,
/// `inf`, `Infinity`, an HTTP date, a list and a hexadecimal literal.
///
/// Two of those are deliberate deviations, both recorded in the crate docs: the reference read
/// `-3` as a negative delay and then ignored it, and here a negative number is not a wait at all;
/// and the reference read `1e3` as a thousand seconds, while a header that means seconds is read as
/// one. Both answers produce the same delay, because a negative or unreadable value falls through
/// to the backoff either way.
///
/// A value too large for an `f64` saturates at the largest finite one rather than becoming an
/// infinity, so the policy's cap decides the wait: a server asking for more than a lifetime gets
/// the cap, not an unbounded sleep.
#[must_use]
pub fn parse_retry_after(value: Option<&str>) -> Option<RetryAfter> {
    let raw = value?;
    let trimmed = raw.trim_matches(|c| c == ' ' || c == '\t');
    let body = match trimmed.strip_prefix('+') {
        Some(rest) => rest,
        None => trimmed,
    };
    if body.starts_with('-') {
        return None;
    }
    let mut digits = 0usize;
    let mut fraction_digits = 0usize;
    let mut seen_dot = false;
    for byte in body.bytes() {
        match byte {
            b'0'..=b'9' => {
                digits += 1;
                if seen_dot {
                    fraction_digits += 1;
                }
            }
            b'.' if !seen_dot => seen_dot = true,
            _ => return None,
        }
    }
    if digits == 0 || (seen_dot && fraction_digits == 0) {
        return None;
    }
    let seconds: f64 = body.parse().ok()?;
    let seconds = if seconds.is_finite() {
        seconds
    } else {
        f64::MAX
    };
    Some(RetryAfter(Delay::from_checked(seconds)))
}
