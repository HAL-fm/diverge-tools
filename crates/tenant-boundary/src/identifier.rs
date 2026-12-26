//! The validated values a context is made of.
//!
//! Each type exists for one reason: a value of it has passed its field's grammar, and the only way to
//! get one is `validate` (or the context's own constructor). A function that takes a `&Realm`
//! therefore does not have to re-check it, and a function that takes a `&str` cannot pretend it was
//! checked.
//!
//! | type | field | normalisation |
//! |---|---|---|
//! | [`Realm`] | [`Field::Realm`] | none: the value is stored as declared |
//! | [`Scope`] | [`Field::Scope`] | leading and trailing `/` stripped, then leading and trailing space |
//! | [`Subdomain`] | [`Field::Subdomain`] | surrounding space stripped, then lowercased |
//! | [`Network`] | [`Field::Network`] | none: the value is stored as declared |
//! | [`PeerNetwork`] | [`Field::Peer`] | surrounding space stripped |
//!
//! The normalisations are the reference's, in the reference's order, and they are the only places a
//! value changes shape. They run after the fault ladder and before the grammar test, so a value is
//! refused for what it was declared as, and stored as what it means.

use std::fmt;

use crate::grammar::{self, Field};
use crate::refusal::Refusal;

/// The identity scope a tenant's principals are authenticated in.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Realm(String);

impl Realm {
    /// Validate a declared realm against [`Field::Realm`]'s grammar.
    ///
    /// # Errors
    ///
    /// The first fault on the ladder, for a value that is blank, carries a control character or a
    /// non-ASCII character, carries path syntax, is longer than 64 characters, or does not match the
    /// identifier pattern.
    pub fn validate(value: &str) -> Result<Self, Refusal> {
        grammar::refuse_if_faulty(Field::Realm, value)?;
        if !grammar::is_identifier(value) {
            return Err(grammar::refuse_grammar(Field::Realm, value));
        }
        Ok(Self(value.to_owned()))
    }

    /// The value.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl AsRef<str> for Realm {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Realm {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// The storage scope a tenant's records live under: a slash-separated path of identifier segments.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Scope(String);

impl Scope {
    /// Validate a declared scope against [`Field::Scope`]'s grammar.
    ///
    /// Leading and trailing slashes are stripped before the pattern is applied, and then leading and
    /// trailing spaces are stripped, in that order - the reference's order. The order is visible: a
    /// value written `" /tenants/alpha "` keeps its leading slash, because the slash is not at the
    /// edge of the declared text and the space strip runs second, so it fails the pattern instead of
    /// being silently repaired.
    ///
    /// # Errors
    ///
    /// The first fault on the ladder. A value that normalises to nothing (`"///"`) fails the pattern
    /// rather than being reported as blank, because the fault is chosen from the declared text.
    pub fn validate(value: &str) -> Result<Self, Refusal> {
        grammar::refuse_if_faulty(Field::Scope, value)?;
        let normalised = value.trim_matches('/').trim_matches(' ');
        if !grammar::is_scope_path(normalised) {
            return Err(grammar::refuse_grammar(Field::Scope, value));
        }
        Ok(Self(normalised.to_owned()))
    }

    /// The value, normalised.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl AsRef<str> for Scope {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Scope {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// The tenant's routing subdomain: a DNS label.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Subdomain(String);

impl Subdomain {
    /// Validate a declared subdomain against [`Field::Subdomain`]'s grammar.
    ///
    /// The value is lowercased, and surrounding spaces are stripped, before the pattern is applied.
    /// Case is therefore not a difference between two tenants: `Alpha-Fleet` and `alpha-fleet` are one
    /// subdomain, which is what a DNS label means.
    ///
    /// # Errors
    ///
    /// The first fault on the ladder, for a value that is blank, carries a control character or a
    /// non-ASCII character, carries path syntax, is longer than 63 characters, or is not a DNS label.
    pub fn validate(value: &str) -> Result<Self, Refusal> {
        grammar::refuse_if_faulty(Field::Subdomain, value)?;
        let normalised = value.trim_matches(' ').to_ascii_lowercase();
        if !grammar::is_subdomain(&normalised) {
            return Err(grammar::refuse_grammar(Field::Subdomain, value));
        }
        Ok(Self(normalised))
    }

    /// The value, normalised.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl AsRef<str> for Subdomain {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Subdomain {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// The tenant's own network identifier.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Network(String);

impl Network {
    /// Validate a declared network against [`Field::Network`]'s grammar.
    ///
    /// # Errors
    ///
    /// The first fault on the ladder, for a value that is blank, carries a control character or a
    /// non-ASCII character, carries path syntax, is longer than 64 characters, or does not match the
    /// identifier pattern.
    pub fn validate(value: &str) -> Result<Self, Refusal> {
        grammar::refuse_if_faulty(Field::Network, value)?;
        if !grammar::is_identifier(value) {
            return Err(grammar::refuse_grammar(Field::Network, value));
        }
        Ok(Self(value.to_owned()))
    }

    /// The value.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl AsRef<str> for Network {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Network {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// A peer network identifier, validated against [`Field::Peer`]'s grammar.
///
/// Surrounding spaces are stripped before the pattern is applied, so `" mesh-a "` and `"mesh-a"` are
/// one peer and deduplicate together.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PeerNetwork(String);

impl PeerNetwork {
    /// Validate a declared peer against [`Field::Peer`]'s grammar.
    ///
    /// # Errors
    ///
    /// The first fault on the ladder, for a value that is blank, carries a control character or a
    /// non-ASCII character, carries path syntax, is longer than 64 characters, or does not match the
    /// identifier pattern.
    pub fn validate(value: &str) -> Result<Self, Refusal> {
        grammar::refuse_if_faulty(Field::Peer, value)?;
        let normalised = value.trim_matches(' ');
        if !grammar::is_identifier(normalised) {
            return Err(grammar::refuse_grammar(Field::Peer, value));
        }
        Ok(Self(normalised.to_owned()))
    }

    /// The value, normalised.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl AsRef<str> for PeerNetwork {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for PeerNetwork {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// A tenant identifier derived from a context's identity scope and routing subdomain.
///
/// Rendered `realm::subdomain`. Two contexts that render the same identifier are in the same tenant;
/// two that do not are not, which is why the assertion that decides whether a call may cross a
/// boundary does not rely on this rendering alone - see
/// [`assert_same_tenant`](crate::TenantContext::assert_same_tenant).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TenantId {
    realm: String,
    subdomain: String,
}

impl TenantId {
    /// Build an identifier from its two halves.
    pub(crate) fn new(realm: &Realm, subdomain: &Subdomain) -> Self {
        Self {
            realm: realm.as_str().to_owned(),
            subdomain: subdomain.as_str().to_owned(),
        }
    }

    /// The identity scope half.
    #[must_use]
    pub fn realm(&self) -> &str {
        &self.realm
    }

    /// The routing subdomain half.
    #[must_use]
    pub fn subdomain(&self) -> &str {
        &self.subdomain
    }
}

impl fmt::Display for TenantId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}::{}", self.realm, self.subdomain)
    }
}
