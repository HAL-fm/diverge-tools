//! The file name a message is written under.
//!
//! The reference builds one from three ambient readings (`shim.py`, lines 33-37):
//!
//! ```python
//! return (
//!     f"{int(time.time())}.M{os.getpid()}P"
//!     f"{int(time.time() * 1000000) % 1000000}.{socket.gethostname()}"
//! )
//! ```
//!
//! so the name is `<seconds>.M<pid>P<microseconds>.<host>`, where the microseconds are the epoch
//! microsecond count modulo one million. No part is padded: a microsecond count of 45 renders
//! `P45`, measured. The hostname is written as it comes, and a hostname may itself contain dots
//! (`mail.example`, `mx1.mail.example`, both measured), so a name has three or more dot-separated
//! parts and this crate never assumes four.
//!
//! This crate reads none of those three values. The caller supplies the instant it took from its
//! clock, its process id and its host, because [gotcha 4](crate#gotchas) is that a name built from
//! ambient readings cannot be reproduced in a test, and a name that cannot be reproduced cannot be
//! asserted.
//!
//! # The parts are rendered here, once, and the split is total
//!
//! A name is a sequence of parts, and [gotcha 1](crate#gotchas) is that two messages in the same
//! microsecond get the same name. The caller therefore supplies a suffix - a sequence it counts, an
//! identifier it mints, anything unique - and [`NameParts`] checks that the suffix cannot be
//! confused with the fields around it.
//!
//! - The host is the last part. A delimiter inside it cannot move any other field's boundary,
//!   because nothing follows it, which is why the dotted hosts the reference produces stay
//!   legal here.
//! - The suffix is not last, so a delimiter inside it would make `suffix.host` read as one field:
//!   [`Refusal::DelimiterInName`].
//! - Both refuse a path separator and a control character, so a name is always one path component
//!   inside the directory the caller writes it to.
//!
//! The suffix sits behind its own marker letter, `S`, the way the process id sits behind `M` and
//! the microseconds behind `P`. That is what keeps the rendering injective: for two different
//! part tuples the rendered names differ, because the characters `M`, `P` and `S` cannot occur
//! inside the numbers and the suffix carries no delimiter to hide behind. `tests/name.rs` checks
//! that over a fixture set.

use std::fmt;

use crate::refusal::{Part, Refusal};

/// The delimiter the parts of a name are joined with.
pub const DELIMITER: char = '.';

/// The marker the process id is written behind, as the reference writes it.
const PID_MARKER: char = 'M';

/// The marker the microseconds are written behind, as the reference writes it.
const MICROS_MARKER: char = 'P';

/// The marker the caller's suffix is written behind.
const SUFFIX_MARKER: char = 'S';

/// The marker that distinguishes the file the caller writes from the file the caller renames to.
///
/// The reference uses one name for both steps and relies on the two directories differing
/// (`shim.py`, lines 62-64). Two names are used here instead, so that a caller which passes one
/// directory for both steps still never renames a file over itself. See
/// [gotcha 1](crate#gotchas).
const STAGING_MARKER: &str = ".partial";

/// A point in time, as the seconds and the microseconds inside a second.
///
/// Both fields are integers, and the microseconds are inside one second, so the instant is exact:
/// there is no float anywhere between an instant and a name. The reference's
/// `int(time.time() * 1000000)` passes through one, and a caller that supplies the whole count as
/// an integer never has to ask what the float rounded to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Instant {
    seconds: i64,
    micros: u32,
}

impl Instant {
    /// The number of microseconds in a second.
    pub const MICROS_PER_SECOND: u32 = 1_000_000;

    /// An instant from the seconds and the microseconds inside that second.
    ///
    /// # Errors
    ///
    /// [`Refusal::MicrosOutOfRange`] when `micros` is not below [`MICROS_PER_SECOND`]: a
    /// microsecond count that reaches a second is a different instant, and truncating it would
    /// silently move the name.
    pub fn at(seconds: i64, micros: u32) -> Result<Self, Refusal> {
        if micros >= Self::MICROS_PER_SECOND {
            return Err(Refusal::MicrosOutOfRange { found: micros });
        }
        Ok(Self { seconds, micros })
    }

    /// An instant from a whole epoch microsecond count, split with checked arithmetic.
    ///
    /// The split is Euclidean, which is what Python's `%` does (`shim.py`, line 36), so an instant
    /// before the epoch reports a non-negative microsecond count: `-1` microsecond is one second
    /// before the epoch, 999999 microseconds into it.
    ///
    /// # Errors
    ///
    /// [`Refusal::InstantOutOfRange`] when the count does not fit: the seconds must fit a 64-bit
    /// signed integer, so no extreme count can wrap into a valid-looking name.
    pub fn from_epoch_micros(total: i128) -> Result<Self, Refusal> {
        let per_second = i128::from(Self::MICROS_PER_SECOND);
        let seconds = match total.checked_div_euclid(per_second) {
            Some(seconds) => seconds,
            None => return Err(Refusal::InstantOutOfRange),
        };
        let micros = match total.checked_rem_euclid(per_second) {
            Some(micros) => micros,
            None => return Err(Refusal::InstantOutOfRange),
        };
        let seconds = match i64::try_from(seconds) {
            Ok(seconds) => seconds,
            Err(_) => return Err(Refusal::InstantOutOfRange),
        };
        let micros = match u32::try_from(micros) {
            Ok(micros) => micros,
            Err(_) => return Err(Refusal::InstantOutOfRange),
        };
        Self::at(seconds, micros)
    }

    /// The seconds since the epoch, which is the first field of a name.
    #[must_use]
    pub const fn seconds(self) -> i64 {
        self.seconds
    }

    /// The microseconds inside that second, which is the third field of a name.
    #[must_use]
    pub const fn micros(self) -> u32 {
        self.micros
    }

    /// The whole epoch microsecond count, or a refusal if it does not fit.
    ///
    /// The multiplication and the addition are checked, so an instant at the edge of the range
    /// reports that it has no count instead of wrapping to one it does not have.
    ///
    /// # Errors
    ///
    /// [`Refusal::InstantOutOfRange`] if the count is outside a 128-bit signed integer, which no
    /// [`Instant`] this crate can build reaches.
    pub fn epoch_micros(self) -> Result<i128, Refusal> {
        let base = i128::from(self.seconds).checked_mul(i128::from(Self::MICROS_PER_SECOND));
        match base.and_then(|base| base.checked_add(i128::from(self.micros))) {
            Some(total) => Ok(total),
            None => Err(Refusal::InstantOutOfRange),
        }
    }
}

impl fmt::Display for Instant {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let seconds = self.seconds;
        let micros = self.micros;
        write!(formatter, "{seconds}.{micros:06}")
    }
}

/// The parts of a file name, each validated so that no part can be confused with another.
///
/// The fields are read back with the accessors rather than joined by the caller: a caller that
/// joins them by hand can choose a delimiter a field contains, and [`DELIMITER`] is refused inside
/// the fields where that matters.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NameParts {
    seconds: i64,
    pid: u32,
    micros: u32,
    host: String,
    suffix: Option<String>,
}

impl NameParts {
    /// The parts of a name, or a refusal saying which part cannot be written.
    ///
    /// # Errors
    ///
    /// - [`Refusal::EmptyNamePart`] when the host is empty, or the suffix is supplied and empty.
    /// - [`Refusal::SeparatorInName`] when either part carries `/` or `\`, so the name would leave
    ///   the directory it is written in.
    /// - [`Refusal::ControlInName`] when either part carries a control character or whitespace.
    /// - [`Refusal::DelimiterInName`] when the suffix carries [`DELIMITER`], which would make the
    ///   suffix and the host one field. The host may carry it: the host is last.
    pub fn new(
        instant: Instant,
        pid: u32,
        host: &str,
        suffix: Option<&str>,
    ) -> Result<Self, Refusal> {
        check_host(host)?;
        if let Some(suffix) = suffix {
            check_suffix(suffix)?;
        }
        Ok(Self {
            seconds: instant.seconds(),
            pid,
            micros: instant.micros(),
            host: host.to_owned(),
            suffix: suffix.map(str::to_owned),
        })
    }

    /// The seconds since the epoch.
    #[must_use]
    pub const fn seconds(&self) -> i64 {
        self.seconds
    }

    /// The process id the caller supplied.
    #[must_use]
    pub const fn pid(&self) -> u32 {
        self.pid
    }

    /// The microseconds inside the second.
    #[must_use]
    pub const fn micros(&self) -> u32 {
        self.micros
    }

    /// The host the caller supplied.
    #[must_use]
    pub fn host(&self) -> &str {
        &self.host
    }

    /// The caller's unique suffix, when one was supplied.
    #[must_use]
    pub fn suffix(&self) -> Option<&str> {
        self.suffix.as_deref()
    }

    /// The name the caller renames to, inside the directory a watcher reads.
    #[must_use]
    pub fn render(&self) -> String {
        let seconds = self.seconds;
        let pid = self.pid;
        let micros = self.micros;
        let mut name = format!("{seconds}{DELIMITER}{PID_MARKER}{pid}{MICROS_MARKER}{micros}");
        if let Some(suffix) = &self.suffix {
            name.push(SUFFIX_MARKER);
            name.push_str(suffix);
        }
        name.push(DELIMITER);
        name.push_str(&self.host);
        name
    }

    /// The name the caller writes first, inside its own directory.
    ///
    /// It is always different from [`render`](Self::render), so a caller that passes one directory
    /// for both steps cannot replace a message with a half-written one.
    #[must_use]
    pub fn staging(&self) -> String {
        let mut name = self.render();
        name.push_str(STAGING_MARKER);
        name
    }
}

/// A host is the last part, so a delimiter inside it cannot move another part's boundary.
fn check_host(host: &str) -> Result<(), Refusal> {
    if host.is_empty() {
        return Err(Refusal::EmptyNamePart { part: Part::Host });
    }
    for found in host.chars() {
        check_common(Part::Host, found)?;
    }
    Ok(())
}

/// A suffix is followed by the host, so it may not carry the delimiter.
fn check_suffix(suffix: &str) -> Result<(), Refusal> {
    if suffix.is_empty() {
        return Err(Refusal::EmptyNamePart { part: Part::Suffix });
    }
    for found in suffix.chars() {
        if found == DELIMITER {
            return Err(Refusal::DelimiterInName {
                part: Part::Suffix,
                found,
            });
        }
        check_common(Part::Suffix, found)?;
    }
    Ok(())
}

/// What neither part may carry: a path separator, a control character or whitespace.
fn check_common(part: Part, found: char) -> Result<(), Refusal> {
    if found == '/' || found == '\\' {
        return Err(Refusal::SeparatorInName { part, found });
    }
    if found.is_control() || found.is_whitespace() {
        return Err(Refusal::ControlInName { part, found });
    }
    Ok(())
}
