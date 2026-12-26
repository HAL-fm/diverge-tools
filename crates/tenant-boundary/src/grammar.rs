//! The three grammars a declared value has to match, and the ladder that classifies a value that
//! does not.
//!
//! # The grammars
//!
//! Three shapes are carried by a [`TenantContext`](crate::TenantContext), each with its own pattern
//! and its own bound. They are spelled out here rather than hidden in a call site so a reviewer can
//! read the rule without reading the validator.
//!
//! | [`Field`] | pattern | bound |
//! |---|---|---|
//! | [`Field::Realm`] | `^[a-zA-Z0-9_-]+$` | 64 characters |
//! | [`Field::Scope`] | `^[a-zA-Z0-9_-]+(/[a-zA-Z0-9_-]+)*$` | 128 characters |
//! | [`Field::Subdomain`] | `^[a-z0-9]([a-z0-9-]{0,61}[a-z0-9])?$` | 63 characters |
//! | [`Field::Network`] | `^[a-zA-Z0-9_-]+$` | 64 characters |
//! | [`Field::Peer`] | `^[a-zA-Z0-9_-]+$` | 64 characters |
//!
//! The scoped pattern is a slash-separated list of identifier segments: every segment matches the
//! identifier grammar, so a segment may not be empty, `.` or `..`. The subdomain pattern is a DNS
//! label: it starts and ends alphanumeric and its interior may carry hyphens. Every pattern is
//! anchored at both ends and every character class is ASCII, so a value that matches is ASCII by
//! construction.
//!
//! # The ladder
//!
//! A value is refused for one fault, chosen by this fixed order, not by whichever check a caller
//! happened to run first:
//!
//! 1. **blank** - the value carries no character other than ASCII space
//!    ([`Refusal::Blank`](crate::Refusal::Blank)). Nothing else can be said about a value that is not
//!    there.
//! 2. **control character** - any ASCII control character, including a tab, a newline and NUL
//!    ([`Refusal::ControlCharacter`](crate::Refusal::ControlCharacter)). A value whose bytes are not
//!    printable has no grammar to be measured against.
//! 3. **non-ASCII** - any byte sequence outside ASCII
//!    ([`Refusal::NonAscii`](crate::Refusal::NonAscii)). Two spellings of one name that compare equal
//!    only after normalisation are two names, and this crate will not guess which one was meant.
//! 4. **path traversal** - a `..` component, or (for a single-segment field) a path separator
//!    ([`Refusal::PathTraversal`](crate::Refusal::PathTraversal)).
//! 5. **over the bound** ([`Refusal::TooLong`](crate::Refusal::TooLong)).
//! 6. **grammar** - everything else that the pattern does not admit
//!    ([`Refusal::InvalidGrammar`](crate::Refusal::InvalidGrammar)).
//!
//! The ladder runs on the text as declared, before any normalisation, so the fault a caller is told
//! about is a property of what they wrote. Length is the one place where that matters in the other
//! direction: it is measured on the declared text too, because a value that is a hundred and thirty
//! characters long with a hundred and twenty leading slashes is still a hundred and thirty characters
//! handed to a validator, and the reference measured the declared text.
//!
//! # What "blank" means, exactly
//!
//! A value is blank when every character in it is an ASCII space, or when it is empty. A tab is not
//! blank: it is a control character, and step 2 names it as one. That distinction is what keeps a
//! value that is *nearly* empty from being reported as absent.

use crate::refusal::Refusal;

/// The pattern an identifier has to match.
pub const IDENTIFIER_PATTERN: &str = "^[a-zA-Z0-9_-]+$";
/// The pattern a scope path has to match.
pub const SCOPE_PATTERN: &str = "^[a-zA-Z0-9_-]+(/[a-zA-Z0-9_-]+)*$";
/// The pattern a subdomain has to match.
pub const SUBDOMAIN_PATTERN: &str = "^[a-z0-9]([a-z0-9-]{0,61}[a-z0-9])?$";

/// The longest realm or network identifier the grammar accepts.
pub const IDENTIFIER_MAX: usize = 64;
/// The longest scope path the grammar accepts.
pub const SCOPE_MAX: usize = 128;
/// The longest subdomain the grammar accepts. The pattern's own quantifier agrees with this bound.
pub const SUBDOMAIN_MAX: usize = 63;

/// Which declared value a refusal is about, and therefore which grammar and bound it was measured
/// against.
///
/// The variant is carried in every refusal so a caller routes on a field name rather than parsing a
/// sentence.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Field {
    /// The identity scope: the realm the tenant's principals are authenticated in.
    Realm,
    /// The storage scope: the slash-separated path the tenant's records live under.
    Scope,
    /// The tenant's routing subdomain.
    Subdomain,
    /// The tenant's own network identifier.
    Network,
    /// One authorized peer network identifier.
    Peer,
}

impl Field {
    /// The field's stable name.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Realm => "realm",
            Self::Scope => "scope",
            Self::Subdomain => "subdomain",
            Self::Network => "network",
            Self::Peer => "peer",
        }
    }

    /// The longest value the field's grammar accepts, in characters.
    ///
    /// [`Field::Peer`] is bounded at the identifier bound. The reference declared no bound on a peer
    /// at all, so a peer of arbitrary length was accepted; an identifier is the same kind of thing
    /// whichever field it names, and unbounded text is not a boundary type. This is the one place the
    /// crate's bounds are stricter than the reference's, and `tests/vectors.rs` carries a row that
    /// shows both answers.
    #[must_use]
    pub const fn max_len(self) -> usize {
        match self {
            Self::Scope => SCOPE_MAX,
            Self::Subdomain => SUBDOMAIN_MAX,
            Self::Realm | Self::Network | Self::Peer => IDENTIFIER_MAX,
        }
    }

    /// The pattern the field's grammar enforces, as a caller would have to read it.
    #[must_use]
    pub const fn pattern(self) -> &'static str {
        match self {
            Self::Scope => SCOPE_PATTERN,
            Self::Subdomain => SUBDOMAIN_PATTERN,
            Self::Realm | Self::Network | Self::Peer => IDENTIFIER_PATTERN,
        }
    }
}

impl std::fmt::Display for Field {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Whether `value` matches [`IDENTIFIER_PATTERN`]. Assumes the value is ASCII; a non-ASCII character
/// fails the class test either way.
pub(crate) fn is_identifier(value: &str) -> bool {
    !value.is_empty()
        && value
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

/// Whether `value` matches [`SCOPE_PATTERN`]: one or more identifier segments separated by single
/// slashes.
pub(crate) fn is_scope_path(value: &str) -> bool {
    !value.is_empty() && value.split('/').all(is_identifier)
}

/// Whether `value` matches [`SUBDOMAIN_PATTERN`], which expects a value already lowercased.
pub(crate) fn is_subdomain(value: &str) -> bool {
    let bytes = value.as_bytes();
    if bytes.is_empty() || bytes.len() > SUBDOMAIN_MAX {
        return false;
    }
    let alphanumeric = |byte: &u8| byte.is_ascii_lowercase() || byte.is_ascii_digit();
    let last = bytes.len() - 1;
    alphanumeric(&bytes[0])
        && alphanumeric(&bytes[last])
        && bytes.iter().all(|byte| alphanumeric(byte) || *byte == b'-')
}

/// Whether a value carries path syntax.
///
/// A single-segment field has no legal separator, so a slash or a backslash is traversal syntax
/// wherever it appears. A scope path has legal slashes; only `..` is traversal there.
pub(crate) fn has_path_syntax(field: Field, value: &str) -> bool {
    match field {
        Field::Scope => value.contains(".."),
        Field::Realm | Field::Subdomain | Field::Network | Field::Peer => {
            value.contains("..") || value.contains('/') || value.contains('\\')
        }
    }
}

/// Refuse `value` if it sits anywhere on the fault ladder, in ladder order.
///
/// Returns `Ok(())` for a value that reaches the grammar check; the caller then normalises it and
/// tests the pattern. The ladder is deliberately independent of the caller: every field runs the same
/// six steps in the same order, so the fault reported for a value is a property of the value.
pub(crate) fn refuse_if_faulty(field: Field, value: &str) -> Result<(), Refusal> {
    if value.chars().all(|c| c == ' ') {
        return Err(Refusal::Blank { field });
    }
    if let Some(offset) = value.find(|c: char| c.is_ascii_control()) {
        return Err(Refusal::ControlCharacter {
            field,
            value: value.to_owned(),
            offset,
        });
    }
    if let Some(offset) = value.find(|c: char| !c.is_ascii()) {
        return Err(Refusal::NonAscii {
            field,
            value: value.to_owned(),
            offset,
        });
    }
    if has_path_syntax(field, value) {
        return Err(Refusal::PathTraversal {
            field,
            value: value.to_owned(),
        });
    }
    if value.len() > field.max_len() {
        return Err(Refusal::TooLong {
            field,
            value: value.to_owned(),
            limit: field.max_len(),
        });
    }
    Ok(())
}

/// Refuse `value` because the field's pattern does not admit it.
pub(crate) fn refuse_grammar(field: Field, value: &str) -> Refusal {
    Refusal::InvalidGrammar {
        field,
        value: value.to_owned(),
        pattern: field.pattern(),
    }
}
