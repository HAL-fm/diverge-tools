//! The identifier shape of a subject, and the two character classes inside it.
//!
//! A subject identifier is `<root>:<scope>:<kind>:<name>` (`config-subject.schema.json` line 12),
//! or an absolute web IRI. Every segment but the name is lowercase letters, digits and hyphens; the
//! name is those plus uppercase, dot, underscore and slash.
//!
//! # Escaping (gotcha 2)
//!
//! The reference escapes a name as a JSON Pointer segment before putting it in the identifier
//! (`receipts.py` line 60: `~` becomes `~0`, then `/` becomes `~1`) and validates afterwards, so
//! every name containing a slash or a tilde produces an identifier its own contract rejects: the
//! name class has no `~` in it. Measured on the reference, `dir/a` becomes `...:dir~1a` and
//! `host~01` becomes `...:host~001`, and both are refused with the id pattern named in the error.
//!
//! This crate does not escape. A name is inserted verbatim, which is injective -- the identifier
//! holds exactly one name and nothing is rewritten -- and a name is refused before it is used when
//! the class does not admit it ([`crate::Code::NameNotRepresentable`]). A slash is admitted by the
//! class and is kept; a tilde, a space or any other character outside the class is refused with a
//! reason, because no escaping within the class can spell it.

use crate::profile::Profile;
use crate::uri;

/// `[a-z0-9-]+`: a kind, or the scope segment of an identifier.
#[must_use]
pub fn is_segment(text: &str) -> bool {
    !text.is_empty()
        && text
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
}

/// Whether a character may appear in a subject name: `[A-Za-z0-9._/-]`.
#[must_use]
pub fn name_allows(character: char) -> bool {
    character.is_ascii_alphanumeric() || matches!(character, '.' | '_' | '/' | '-')
}

/// `[A-Za-z0-9._/-]+`: the name a subject is identified by.
#[must_use]
pub fn is_name(text: &str) -> bool {
    !text.is_empty() && text.chars().all(name_allows)
}

/// One or more `[a-z0-9-]+` runs joined by colons: the root of an identifier (`urn:diverge`).
#[must_use]
pub fn is_root(text: &str) -> bool {
    !text.is_empty() && text.split(':').all(is_segment)
}

/// The identifier for a kind and a name, both already checked.
pub(crate) fn render(profile: &Profile, kind: &str, name: &str) -> String {
    format!("{}:{}:{}:{}", profile.id_root, profile.id_scope, kind, name)
}

/// Whether `text` could have been rendered from this profile, or is an absolute web IRI, which the
/// contract's pattern also admits.
#[must_use]
pub fn is_subject_id(profile: &Profile, text: &str) -> bool {
    if uri::is_web(text) {
        return true;
    }
    if profile.id_root.is_empty() {
        return false;
    }
    let Some(after_root) = text.strip_prefix(&profile.id_root) else {
        return false;
    };
    let Some(rest) = after_root.strip_prefix(':') else {
        return false;
    };
    let mut parts = rest.split(':');
    let (Some(scope), Some(kind), Some(name), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return false;
    };
    is_segment(scope) && is_segment(kind) && is_name(name)
}
