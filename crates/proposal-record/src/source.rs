//! The label a record carries as `source`, when the caller supplies one.

use crate::refusal::{Code, Refusal};

/// The longest source label this crate accepts.
pub const MAX_LENGTH: usize = 64;

/// The name of the producer that wrote a record.
///
/// The reference defaults this to its own product name (`emit`, line 52), so a record always claims
/// a producer even when the caller never named one, and a copy of that product's name ends up in
/// every record the crate emits. There is no default here (gotcha 9): a caller that has a name
/// supplies it, a caller that does not leaves the key out, and no string value exists in this crate.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Source(String);

impl Source {
    /// Accept a label: 1 to 64 printable ASCII characters, with no leading or trailing space.
    pub fn parse(text: &str) -> Result<Self, Refusal> {
        if text.len() > MAX_LENGTH {
            return Err(Refusal::new(
                Code::SourceNotPrintable,
                format!("a source label may be at most {MAX_LENGTH} bytes"),
            ));
        }
        if text.trim().is_empty() {
            return Err(Refusal::new(
                Code::SourceEmpty,
                "a source label may not be empty or blank",
            ));
        }
        if !text
            .bytes()
            .all(|byte| byte.is_ascii_graphic() || byte == b' ')
        {
            return Err(Refusal::new(
                Code::SourceNotPrintable,
                format!("{text:?} is not printable ASCII"),
            ));
        }
        if text.trim() != text {
            return Err(Refusal::new(
                Code::SourceNotPrintable,
                format!("{text:?} has space at one end"),
            ));
        }
        Ok(Self(text.to_owned()))
    }

    /// The label, exactly as supplied.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Display for Source {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.0)
    }
}
