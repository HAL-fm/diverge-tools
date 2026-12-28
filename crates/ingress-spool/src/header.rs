//! One header line, validated.
//!
//! The reference writes a header as `f"{name}: {(value or '').strip()}"` (`shim.py`, line 50). It
//! strips the value's ends and writes the rest, so a value that carries a line break turns into a
//! second header line:
//!
//! ```text
//! Subject: Hello
//! Bcc: x@y
//! ```
//!
//! [Gotcha 2](crate#gotchas) refuses that. A header value may carry a line break only as a folded
//! continuation, which is CRLF followed by a space or a tab, and a header name may carry nothing
//! but printable ASCII that is not a colon.

use crate::refusal::Refusal;

/// The line break the serialised message is joined with.
pub(crate) const CRLF: &str = "\r\n";

/// One header, as a name and a value that are safe to write as a single line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Header {
    name: String,
    value: String,
}

impl Header {
    /// A header, or a refusal saying why it cannot be written.
    ///
    /// The value's surrounding whitespace is removed first, which is what the reference does
    /// (`shim.py`, line 50), and what makes a value that arrives with a trailing carriage return
    /// or a leading space render the same as one that does not. The check then runs over what
    /// remains. The set removed is Rust's `char::is_whitespace`; Python's `str.strip()` also
    /// removes the four separators `0x1c` to `0x1f`, which are not whitespace here, so a value
    /// carrying one is refused as a control character rather than stripped to nothing.
    ///
    /// # Errors
    ///
    /// - [`Refusal::HeaderNameMissing`] for an empty name.
    /// - [`Refusal::HeaderNameChar`] for a name carrying anything but printable ASCII, or a colon:
    ///   a space in a name folds the line into the previous one, and a colon makes the name read as
    ///   two fields.
    /// - [`Refusal::HeaderValueControl`] for a value carrying a control character, or a line break
    ///   that is not a folded continuation.
    pub fn new(name: &str, value: &str) -> Result<Self, Refusal> {
        check_name(name)?;
        let value = value.trim();
        check_value(value)?;
        Ok(Self {
            name: name.to_owned(),
            value: value.to_owned(),
        })
    }

    /// The header's name.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The header's value, with its surrounding whitespace already removed.
    #[must_use]
    pub fn value(&self) -> &str {
        &self.value
    }

    /// The line this header serialises to, without its line break.
    #[must_use]
    pub fn line(&self) -> String {
        let name = &self.name;
        let value = &self.value;
        format!("{name}: {value}")
    }
}

/// A name is an RFC 822 field name: printable ASCII other than the colon.
fn check_name(name: &str) -> Result<(), Refusal> {
    if name.is_empty() {
        return Err(Refusal::HeaderNameMissing);
    }
    for found in name.chars() {
        if !found.is_ascii_graphic() || found == ':' {
            return Err(Refusal::HeaderNameChar { found });
        }
    }
    Ok(())
}

/// A value is one line, or lines folded into it by CRLF and a leading space or tab.
fn check_value(value: &str) -> Result<(), Refusal> {
    for (position, segment) in value.split(CRLF).enumerate() {
        if position > 0 {
            let opens_folded = matches!(segment.chars().next(), Some(' ' | '\t'));
            if !opens_folded {
                return Err(Refusal::HeaderValueControl { found: '\r' });
            }
        }
        for found in segment.chars() {
            if found.is_control() && found != '\t' {
                return Err(Refusal::HeaderValueControl { found });
            }
        }
    }
    Ok(())
}
