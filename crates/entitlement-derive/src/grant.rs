//! The grant grammar, and the one scope a grant text names.
//!
//! A grant is `<head>` immediately followed by `:` or `/` and then a scope: `*`, or `model:` and an
//! alias. Nothing else is a grant. The whole text is matched, so a grant that is embedded in a
//! sentence - the reference searches for the pattern instead (`GRANT_RE`, lines 41 and 119, so
//! `deny .../*` grants every lane) - is not a grant here and is skipped like any other text that
//! does not match.

use crate::policy::GrantGrammar;

/// The one scope a matching grant text names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope<'a> {
    /// `*`: every lane the vocabulary calls wildcard, and never the reviewer lane.
    Wildcard,
    /// `model:<alias>`: the lanes that alias admits under least privilege.
    Model(&'a str),
}

/// Read a grant text against a declared grammar, or answer `None` when it is not a grant at all.
///
/// The text is matched from its first byte to its last: an extra character anywhere - before the
/// head, between the head and the separator, inside the alias - means this is not a grant. An alias
/// is one or more of `[A-Za-z0-9._/-]`; `model:` with nothing after it is not a grant, which is why
/// it falls through to the next grant rather than admitting every worker lane.
#[must_use]
pub fn parse<'a>(grammar: &GrantGrammar, text: &'a str) -> Option<Scope<'a>> {
    let rest = text.strip_prefix(grammar.head())?;
    let rest = rest.strip_prefix(':').or_else(|| rest.strip_prefix('/'))?;
    if rest == "*" {
        return Some(Scope::Wildcard);
    }
    let alias = rest.strip_prefix("model:")?;
    if alias.is_empty() || !alias.bytes().all(alias_byte) {
        return None;
    }
    Some(Scope::Model(alias))
}

/// The bytes an alias may be built from.
fn alias_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'/' | b'-')
}
