//! Why a line was not built.
//!
//! Every refusal carries a stable [`code`](Refusal::code), because a refusal is routed - a caller
//! fixes its own input, drops what does not fit, or escalates to whoever wrote the producer - and a
//! code that moves between releases is a routing table that silently stops working. A new refusal
//! gets a new code; none is renamed.
//!
//! There are three of them, and the granularity a caller needs is in the
//! [`field`](Refusal::MalformedValue::field) a refusal names rather than in the number of codes: a
//! tenant identifier that is not one and a timestamp that is not one are the same mistake, made in
//! different slots.
//!
//! A refusal is never a line with something missing from it. "This decision said nothing about its
//! severity" and "this crate could not read the severity it was handed" are different sentences, and
//! only the first one may be written by a line.

use std::fmt;

/// Why no line was built.
#[derive(Debug, Clone, PartialEq)]
pub enum Refusal {
    /// A value does not have the shape its slot requires.
    MalformedValue {
        /// Which slot was being read: `token`, `text`, `timestamp`, `prefix`, `action label`,
        /// `confidence` or `threshold value`.
        field: &'static str,
        /// What arrived.
        found: String,
        /// What was wrong with it.
        problem: &'static str,
    },
    /// Two entries name the same key, so the line would not say which one applies.
    DuplicateEntry {
        /// Which list holds the clash: `question` or `threshold`.
        field: &'static str,
        /// The key that was named twice.
        found: String,
    },
    /// The rendered line would be longer than a ledger line is allowed to be.
    LineOverBound {
        /// The length the line would have had, in bytes.
        chars: usize,
        /// The bound it passed, in bytes.
        bound: usize,
    },
}

impl Refusal {
    /// A stable code for this refusal.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::MalformedValue { .. } => "malformed_value",
            Self::DuplicateEntry { .. } => "duplicate_entry",
            Self::LineOverBound { .. } => "line_over_bound",
        }
    }
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MalformedValue {
                field,
                found,
                problem,
            } => write!(f, "the {field} {found:?} is refused: {problem}"),
            Self::DuplicateEntry { field, found } => write!(
                f,
                "{field} {found:?} is named twice, so the line would not say which entry applies"
            ),
            Self::LineOverBound { chars, bound } => write!(
                f,
                "the line would be {chars} bytes, over the {bound}-byte bound a ledger line is held \
                 to; drop what does not fit rather than raise the bound"
            ),
        }
    }
}

impl std::error::Error for Refusal {}
