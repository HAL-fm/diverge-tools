//! The refusals this crate answers, and the stable code each one carries.
//!
//! There are four, and each is a request this crate cannot turn into a document without inventing
//! something: a slug it cannot derive, a slug that is not a file-name stem, a profile value that is
//! absent or unusable, and a confidence that is not a finite probability. Everything else is data
//! this crate records or defaults as the caller declared.

use std::fmt;

/// A request this crate refuses.
#[derive(Debug, Clone, PartialEq)]
pub enum Error {
    /// The title normalised to nothing, so there is no file name to write under.
    ///
    /// The refused hypothesis is named by [`Error::EmptySlug::id`], so a caller with a hundred
    /// items in a batch can say which one needs a slug supplied. See the crate documentation for
    /// why this is a refusal rather than a generated suffix.
    EmptySlug {
        /// The hypothesis whose title produced no slug.
        id: String,
    },
    /// A supplied slug is empty or is not one path segment.
    InvalidSlug {
        /// What about it the crate will not accept.
        reason: &'static str,
    },
    /// A profile field the document needs is absent or is not usable where it is written.
    InvalidProfile {
        /// Which field.
        field: &'static str,
        /// What about it the crate will not accept.
        reason: &'static str,
    },
    /// A confidence is not a finite number in `0.0..=1.0`.
    ///
    /// The document writes the value into frontmatter as a number, so a value that is not one would
    /// produce a document no reader can parse. The reference never checked, because its only source
    /// for the value was its own formula.
    InvalidConfidence {
        /// The value that was refused.
        value: f64,
    },
}

impl Error {
    /// A stable code for this refusal, for a log line or a test.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::EmptySlug { .. } => "empty_slug",
            Self::InvalidSlug { .. } => "invalid_slug",
            Self::InvalidProfile { .. } => "invalid_profile",
            Self::InvalidConfidence { .. } => "invalid_confidence",
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptySlug { id } => write!(
                f,
                "the hypothesis {id} has a title that normalises to an empty slug, and no slug was \
                 supplied"
            ),
            Self::InvalidSlug { reason } => write!(f, "the slug is not usable: {reason}"),
            Self::InvalidProfile { field, reason } => {
                write!(f, "the profile field {field} is not usable: {reason}")
            }
            Self::InvalidConfidence { value } => write!(
                f,
                "the confidence {value} is not a finite probability between 0.0 and 1.0"
            ),
        }
    }
}

impl std::error::Error for Error {}
