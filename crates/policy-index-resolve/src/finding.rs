//! What the index noticed about a source without refusing it.
//!
//! A finding is not a fault: the index is usable. The reference wrote a filename mismatch to a log
//! line, where a caller reading the returned index never saw it, and silently skipped sources it
//! did not select. Both are findings here, carried in the index result and sorted by content, so
//! "the index was built" and "the index was built without noticing anything" are different answers.

use std::fmt;

use crate::document::IgnoredReason;

/// Something the index reports about a source it read or skipped.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Finding {
    /// A policy declares an id that its source name does not match.
    ///
    /// The declared id wins, as it did in the reference, which only logged this. It matters
    /// because anything that writes a policy back under `<id>.yaml` will create a second source
    /// for that id if this one is still present, and the next index build will refuse the pair.
    FilenameMismatch {
        /// The source name, as it was supplied.
        source: String,
        /// The id the document declares.
        id: String,
    },
    /// A source name was not read as a policy.
    IgnoredSource {
        /// The source name, as it was supplied.
        source: String,
        /// Why it was skipped.
        reason: IgnoredReason,
    },
}

impl Finding {
    /// A stable code for this finding.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::FilenameMismatch { .. } => "filename_mismatch",
            Self::IgnoredSource { .. } => "ignored_source",
        }
    }

    /// The source name this finding is about.
    #[must_use]
    pub fn source(&self) -> &str {
        match self {
            Self::FilenameMismatch { source, .. } | Self::IgnoredSource { source, .. } => source,
        }
    }
}

impl fmt::Display for Finding {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::FilenameMismatch { source, id } => write!(
                f,
                "policy source {source:?} declares tenant_id {id:?}, which its name does not match"
            ),
            Self::IgnoredSource { source, reason } => {
                write!(f, "policy source {source:?} was ignored: {reason}")
            }
        }
    }
}
