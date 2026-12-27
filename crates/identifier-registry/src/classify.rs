//! What classification decided, and the one reason it refused.
//!
//! Classification has three outcomes, not two: a token can be **an identifier**, it can be **a
//! declaration** (a bare prefix mention or a namespace root, which is how a caller names a scheme
//! rather than using one), or it can be **refused** with one [`Refusal`]. The reference made the same
//! three-way distinction and called the middle one `DECLARATION`; keeping it means a caller scanning
//! prose does not have to treat every mention of a prefix as a malformed identifier.
//!
//! # The order the reasons are chosen in
//!
//! An identifier can be wrong in several ways at once. Which reason is reported is a stated function
//! of the token, never of the order the checks happen to run in:
//!
//! 1. **Whole-token faults**, in this order: [`Refusal::Empty`], [`Refusal::ControlCharacter`],
//!    [`Refusal::NonAscii`], [`Refusal::NameTooLong`]. A token whose bytes are not printable is not a
//!    name, and a token over the bound costs the least to reject first.
//! 2. **The prefix**: [`Refusal::Prohibited`] before [`Refusal::Unregistered`]. A prohibition that a
//!    registered prefix could shadow is refused when the profile loads, so the two cannot overlap in
//!    a profile that loaded; checking the prohibition first is the fail-closed side of that.
//! 3. **The segments, left to right**, counting from zero after the prefix: at each position the
//!    shape is checked ([`Refusal::Malformed`]) before the vocabulary ([`Refusal::UnknownDialect`]
//!    or [`Refusal::UnknownRole`]), and the first faulty position wins.
//!
//! Rule 3 is a deliberate change from the reference, which tested the whole token against a pattern
//! and only then looked at the dialect, so a token whose dialect and role were both wrong reported
//! the role. Here the leftmost fault is reported, because that is the one a reader fixes first.
//! `tests/determinism.rs` proves the rule by permuting the segments of a multi-fault token and
//! checking that the reason always tracks the earliest faulty position.

use std::fmt;

use crate::identifier::{Dialect, Identifier, Prefix};

/// Why a token was refused. One variant per fault, each with a stable [`code`](Refusal::code).
///
/// A new refusal gets a new code; an existing code does not change between minor versions. A caller
/// that routes on the text of [`Display`](fmt::Display) is doing it wrong; the code is the contract.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// The token carries no characters at all.
    Empty,
    /// The token carries an ASCII control character.
    ControlCharacter {
        /// The token as given.
        value: String,
        /// Byte offset of the first control character.
        offset: usize,
    },
    /// The token carries a non-ASCII character.
    NonAscii {
        /// The token as given.
        value: String,
        /// Byte offset of the first non-ASCII character.
        offset: usize,
    },
    /// The token is longer than the profile's token bound.
    NameTooLong {
        /// The token as given.
        value: String,
        /// The bound it exceeded.
        limit: usize,
    },
    /// The token starts with a prefix the profile prohibits.
    Prohibited {
        /// The prohibited prefix, as the profile declares it.
        prefix: String,
        /// Why the profile prohibits it.
        reason: String,
        /// What the profile says to use instead, when it says.
        replacement: Option<String>,
    },
    /// The token starts with no prefix the profile registers.
    Unregistered {
        /// The token as given.
        value: String,
    },
    /// The token's segments do not have the shape its prefix requires.
    Malformed {
        /// The token as given.
        value: String,
        /// The segment index after the prefix, counting from zero.
        position: usize,
        /// Which segment, and what is wrong with it.
        detail: String,
    },
    /// The role segment is well formed but the profile does not declare it.
    UnknownRole {
        /// The token as given.
        value: String,
        /// The role segment.
        role: String,
        /// The segment index after the prefix, counting from zero.
        position: usize,
    },
    /// The dialect segment is well formed but the prefix's vocabulary does not declare it.
    UnknownDialect {
        /// The token as given.
        value: String,
        /// The dialect segment.
        dialect: String,
        /// The segment index after the prefix, counting from zero.
        position: usize,
    },
}

impl Refusal {
    /// A stable code for this refusal.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::Empty => "empty",
            Self::ControlCharacter { .. } => "control_character",
            Self::NonAscii { .. } => "non_ascii",
            Self::NameTooLong { .. } => "name_too_long",
            Self::Prohibited { .. } => "prohibited_prefix",
            Self::Unregistered { .. } => "unregistered_prefix",
            Self::Malformed { .. } => "malformed",
            Self::UnknownRole { .. } => "unknown_role",
            Self::UnknownDialect { .. } => "unknown_dialect",
        }
    }

    /// The token this refusal is about, and for a prohibition the prefix it matched.
    #[must_use]
    pub fn token(&self) -> Option<&str> {
        match self {
            Self::Empty => None,
            Self::Prohibited { prefix, .. } => Some(prefix),
            Self::ControlCharacter { value, .. }
            | Self::NonAscii { value, .. }
            | Self::NameTooLong { value, .. }
            | Self::Unregistered { value }
            | Self::Malformed { value, .. }
            | Self::UnknownRole { value, .. }
            | Self::UnknownDialect { value, .. } => Some(value),
        }
    }

    /// The segment index the refusal is about, when it is about one.
    ///
    /// Zero is the first segment after the prefix: the dialect when the prefix declares a vocabulary,
    /// the role otherwise. A prefix-level refusal has no segment, so it has no position.
    #[must_use]
    pub fn position(&self) -> Option<usize> {
        match self {
            Self::Malformed { position, .. }
            | Self::UnknownRole { position, .. }
            | Self::UnknownDialect { position, .. } => Some(*position),
            Self::Empty
            | Self::ControlCharacter { .. }
            | Self::NonAscii { .. }
            | Self::NameTooLong { .. }
            | Self::Prohibited { .. }
            | Self::Unregistered { .. } => None,
        }
    }
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => f.write_str("refused: an identifier cannot be empty"),
            Self::ControlCharacter { value, offset } => write!(
                f,
                "refused {value:?}: a control character is not allowed in an identifier (first at \
                 byte {offset})"
            ),
            Self::NonAscii { value, offset } => write!(
                f,
                "refused {value:?}: only ASCII is allowed in an identifier (first non-ASCII \
                 character at byte {offset})"
            ),
            Self::NameTooLong { value, limit } => write!(
                f,
                "refused {value:?}: {} characters exceed the token bound of {limit}",
                value.chars().count()
            ),
            Self::Prohibited {
                prefix,
                reason,
                replacement,
            } => {
                write!(f, "refused: the prefix {prefix:?} is prohibited ({reason})")?;
                match replacement {
                    Some(replacement) => write!(f, "; use {replacement:?}"),
                    None => Ok(()),
                }
            }
            Self::Unregistered { value } => write!(
                f,
                "refused {value:?}: no prefix in this profile registers it, and registration comes \
                 before use"
            ),
            Self::Malformed {
                value,
                position,
                detail,
            } => write!(
                f,
                "refused {value:?}: segment {position} is malformed, {detail}"
            ),
            Self::UnknownRole {
                value,
                role,
                position,
            } => write!(
                f,
                "refused {value:?}: the role {role:?} at segment {position} is not declared by \
                 this profile"
            ),
            Self::UnknownDialect {
                value,
                dialect,
                position,
            } => write!(
                f,
                "refused {value:?}: the dialect {dialect:?} at segment {position} is not in this \
                 profile's vocabulary for that prefix"
            ),
        }
    }
}

impl std::error::Error for Refusal {}

/// A token that is not an identifier instance but names a scheme or a namespace.
///
/// A caller that scans text needs this distinction: a document legitimately writes `diverge:` to name
/// the family it mints under, and that is not a malformed identifier.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Declaration {
    /// The token is a registered prefix, with or without its trailing separator.
    PrefixMention {
        /// The prefix that was mentioned.
        prefix: Prefix,
    },
    /// The token is a prefix plus a declared dialect: a namespace root under that prefix.
    NamespaceRoot {
        /// The prefix the namespace is declared under.
        prefix: Prefix,
        /// The dialect that names the namespace.
        dialect: Dialect,
    },
}

impl Declaration {
    /// The prefix the declaration is about.
    #[must_use]
    pub fn prefix(&self) -> &Prefix {
        match self {
            Self::PrefixMention { prefix } | Self::NamespaceRoot { prefix, .. } => prefix,
        }
    }
}

impl fmt::Display for Declaration {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::PrefixMention { prefix } => {
                write!(
                    f,
                    "declaration: the registered prefix {:?}",
                    prefix.as_str()
                )
            }
            Self::NamespaceRoot { prefix, dialect } => write!(
                f,
                "declaration: a namespace root under {:?}, dialect {:?}",
                prefix.as_str(),
                dialect.as_str()
            ),
        }
    }
}

/// What a token turned out to be.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Classified {
    /// A complete identifier: prefix, optional dialect, role and id.
    Identifier(Identifier),
    /// A declaration of a scheme or a namespace, not an instance of one.
    Declaration(Declaration),
}

impl Classified {
    /// The identifier, when the token was one.
    #[must_use]
    pub fn identifier(&self) -> Option<&Identifier> {
        match self {
            Self::Identifier(identifier) => Some(identifier),
            Self::Declaration(_) => None,
        }
    }

    /// The declaration, when the token was one.
    #[must_use]
    pub fn declaration(&self) -> Option<&Declaration> {
        match self {
            Self::Identifier(_) => None,
            Self::Declaration(declaration) => Some(declaration),
        }
    }
}
