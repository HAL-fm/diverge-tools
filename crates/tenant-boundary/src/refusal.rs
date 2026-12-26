//! Why a declared context was refused, with a code a caller can branch on.
//!
//! Every variant carries a stable [`code`](Refusal::code): the string a consumer routes on and a log
//! line carries. A new refusal gets a new code; an existing one does not change between minor
//! versions.
//!
//! # Rendering
//!
//! A refusal quotes the refused value with [`Debug`](std::fmt::Debug) formatting, not as raw text, so
//! a value carrying a newline, a tab or NUL renders as an escape sequence on one line. A refusal is
//! something a caller logs, and a log line that a value can split is a log line an attacker writes.

use std::fmt;

use crate::grammar::Field;
use crate::identifier::TenantId;

/// One boundary [`assert_same_tenant`](crate::TenantContext::assert_same_tenant) compares.
///
/// The two boundaries are compared in this declaration order, which is also the order a
/// [`Refusal::CrossTenant`] reports them in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Boundary {
    /// The identity scope.
    Realm,
    /// The storage scope.
    Scope,
}

impl Boundary {
    /// The boundary's stable name.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Realm => "realm",
            Self::Scope => "scope",
        }
    }
}

impl fmt::Display for Boundary {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Why a declared context was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// A value carries no character other than ASCII space.
    Blank {
        /// Which declared value.
        field: Field,
    },
    /// A value carries an ASCII control character.
    ControlCharacter {
        /// Which declared value.
        field: Field,
        /// The value as declared.
        value: String,
        /// Byte offset of the first control character.
        offset: usize,
    },
    /// A value carries a non-ASCII character.
    NonAscii {
        /// Which declared value.
        field: Field,
        /// The value as declared.
        value: String,
        /// Byte offset of the first non-ASCII character.
        offset: usize,
    },
    /// A value carries path traversal syntax.
    PathTraversal {
        /// Which declared value.
        field: Field,
        /// The value as declared.
        value: String,
    },
    /// A value is longer than its field's bound.
    TooLong {
        /// Which declared value.
        field: Field,
        /// The value as declared.
        value: String,
        /// The bound it exceeded.
        limit: usize,
    },
    /// A value does not match its field's pattern.
    InvalidGrammar {
        /// Which declared value.
        field: Field,
        /// The value as declared.
        value: String,
        /// The pattern it was measured against.
        pattern: &'static str,
    },
    /// The tenant's own network appears in its authorized peers.
    SelfPeering {
        /// The network identifier, on both sides.
        network: String,
    },
    /// Two contexts disagree on a boundary that `assert_same_tenant` compares.
    CrossTenant {
        /// The asserting context's tenant identifier.
        this: TenantId,
        /// The other context's tenant identifier.
        other: TenantId,
        /// Every boundary that differs, in [`Boundary`] order.
        boundaries: Vec<Boundary>,
    },
}

impl Refusal {
    /// A stable code for this refusal.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::Blank { .. } => "blank_name",
            Self::ControlCharacter { .. } => "control_character",
            Self::NonAscii { .. } => "non_ascii_name",
            Self::PathTraversal { .. } => "path_traversal",
            Self::TooLong { .. } => "name_too_long",
            Self::InvalidGrammar { .. } => "invalid_grammar",
            Self::SelfPeering { .. } => "self_peering",
            Self::CrossTenant { .. } => "cross_tenant",
        }
    }

    /// The declared value this refusal is about, when it is about one.
    #[must_use]
    pub fn field(&self) -> Option<Field> {
        match self {
            Self::Blank { field }
            | Self::ControlCharacter { field, .. }
            | Self::NonAscii { field, .. }
            | Self::PathTraversal { field, .. }
            | Self::TooLong { field, .. }
            | Self::InvalidGrammar { field, .. } => Some(*field),
            Self::SelfPeering { .. } | Self::CrossTenant { .. } => None,
        }
    }
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Blank { field } => write!(
                f,
                "invalid {field}: a value is required and cannot be blank"
            ),
            Self::ControlCharacter {
                field,
                value,
                offset,
            } => write!(
                f,
                "invalid {field} {value:?}: a control character is not allowed (first at byte \
                 {offset})"
            ),
            Self::NonAscii {
                field,
                value,
                offset,
            } => write!(
                f,
                "invalid {field} {value:?}: only ASCII is allowed (first non-ASCII character at byte \
                 {offset})"
            ),
            Self::PathTraversal { field, value } => write!(
                f,
                "invalid {field} {value:?}: path traversal syntax is not allowed"
            ),
            Self::TooLong {
                field,
                value,
                limit,
            } => write!(
                f,
                "invalid {field} {value:?}: {} characters exceed the bound of {limit}",
                value.chars().count()
            ),
            Self::InvalidGrammar {
                field,
                value,
                pattern,
            } => write!(
                f,
                "invalid {field} {value:?}: must match pattern {pattern:?}"
            ),
            Self::SelfPeering { network } => write!(
                f,
                "invalid peering: network {network:?} cannot be its own peer"
            ),
            Self::CrossTenant {
                this,
                other,
                boundaries,
            } => {
                write!(
                    f,
                    "cross-tenant refusal: {this} vs {other}; differing boundaries: "
                )?;
                for (index, boundary) in boundaries.iter().enumerate() {
                    if index > 0 {
                        f.write_str(", ")?;
                    }
                    write!(f, "{boundary}")?;
                }
                Ok(())
            }
        }
    }
}

impl std::error::Error for Refusal {}
