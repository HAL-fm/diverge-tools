//! The deployment's naming profile: every name a record carries arrives as data.
//!
//! The reference hardcodes the whole vocabulary of one estate: the identifier root and its second
//! index (`receipts.py` line 75), the two platform names chosen by kind (line 96), the dialect
//! reference (lines 31-36), the grant label (line 81), the source reference (line 109), the actor
//! base (`activities.py` line 33) and the context extension (lines 29-31). Every one of those names
//! a deployment. Here they are fields of a [`Profile`] with neutral defaults (gotcha 9), and a
//! caller that wants its own estate writes its own profile:
//!
//! ```no_run
//! use receipt_projection::Profile;
//!
//! let profile = Profile {
//!     id_root: "urn:example".to_owned(),
//!     id_scope: "plant-7".to_owned(),
//!     actor_base: "https://actors.example".to_owned(),
//!     ..Profile::neutral()
//! };
//! ```
//!
//! The defaults are of the form `diverge:<role>:<id>` for a labelled name and
//! `<root>:<role>:<id>` for an identifier. Nothing here is a name of any particular estate; a
//! profile that says `diverge` is saying "no deployment has been named yet".

use crate::id;
use crate::refusal::{Code, Refusal};
use crate::uri;

/// Every name a projected record carries, supplied by the caller.
///
/// The struct is plain data with public fields: a caller with an estate writes the names it uses,
/// and a caller with none takes [`Profile::neutral`]. [`Profile::check`] refuses a name that could
/// not produce a valid record -- an empty root, a root that is not a lowercase segment list, a
/// reference that is not an absolute URI -- so a projection fails at the profile rather than
/// emitting a record whose identifier does not parse.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Profile {
    /// The first index of a subject identifier, `urn:diverge` by default: one or more lowercase
    /// segments joined by colons.
    pub id_root: String,
    /// The second index, `fleet` by default: the deployment's own name for the population its
    /// subjects belong to.
    pub id_scope: String,
    /// The platform that owns a kind, tried in order; the first exact match wins.
    pub platform_by_kind: Vec<(String, String)>,
    /// The platform for a kind that is not in [`Profile::platform_by_kind`].
    pub platform_other: String,
    /// The dialect reference put in `desired.schemaRef` and `observed.schemaRef`: an absolute URI.
    pub dialect_ref: String,
    /// The label prefix for an authority holder's default, `diverge:realm` by default.
    pub holder_prefix: String,
    /// The label prefix for the authority grant, `diverge:grant` by default.
    pub grant_prefix: String,
    /// The operations an authority block permits when the caller names none.
    pub default_scope: Vec<String>,
    /// The scheme of an observation's `sourceRef`, `diverge` by default.
    pub source_scheme: String,
    /// The authority of an observation's `sourceRef`, `fleet` by default.
    pub source_authority: String,
    /// The base of the actor IRI, `https://actors.diverge.invalid` by default.
    pub actor_base: String,
    /// The actor's name under [`Profile::actor_base`], `reconciler` by default.
    pub actor_name: String,
    /// The key of the context extension, `diverge` by default: also the prefix of the annotation
    /// that carries a record's summary.
    pub context_key: String,
    /// The IRI the context extension defines, `https://contracts.diverge.invalid/ns#` by default.
    pub context_iri: String,
    /// The path segment an activity's identifier gains under its actor, `activities` by default.
    pub activity_path: String,
    /// The kind an activity reference is minted under, `activity` by default.
    pub receipt_ref_kind: String,
}

impl Default for Profile {
    fn default() -> Self {
        Self::neutral()
    }
}

impl Profile {
    /// The neutral profile: no deployment's names, in the shape every record expects.
    #[must_use]
    pub fn neutral() -> Self {
        Self {
            id_root: "urn:diverge".to_owned(),
            id_scope: "fleet".to_owned(),
            platform_by_kind: vec![("device".to_owned(), "diverge.inventory".to_owned())],
            platform_other: "diverge.mesh".to_owned(),
            dialect_ref: "https://contracts.diverge.invalid/dialects/fleet.v1.json".to_owned(),
            holder_prefix: "diverge:realm".to_owned(),
            grant_prefix: "diverge:grant".to_owned(),
            default_scope: vec!["observe".to_owned(), "plan".to_owned(), "apply".to_owned()],
            source_scheme: "diverge".to_owned(),
            source_authority: "fleet".to_owned(),
            actor_base: "https://actors.diverge.invalid".to_owned(),
            actor_name: "reconciler".to_owned(),
            context_key: "diverge".to_owned(),
            context_iri: "https://contracts.diverge.invalid/ns#".to_owned(),
            activity_path: "activities".to_owned(),
            receipt_ref_kind: "activity".to_owned(),
        }
    }

    /// The platform that owns `kind`: the first exact match, else [`Profile::platform_other`].
    #[must_use]
    pub fn platform_for(&self, kind: &str) -> &str {
        self.platform_by_kind
            .iter()
            .find(|(mapped, _)| mapped == kind)
            .map_or(self.platform_other.as_str(), |(_, platform)| {
                platform.as_str()
            })
    }

    /// The actor IRI a record is published under.
    #[must_use]
    pub fn actor(&self) -> String {
        format!("{}/{}", self.actor_base, self.actor_name)
    }

    /// The default holder for a realm.
    #[must_use]
    pub fn holder_for(&self, realm: &str) -> String {
        format!("{}:{realm}", self.holder_prefix)
    }

    /// The grant label for a mount.
    #[must_use]
    pub fn grant_for(&self, mount: &str) -> String {
        format!("{}:{mount}", self.grant_prefix)
    }

    /// The source reference an observation cites.
    #[must_use]
    pub fn source_ref(&self, source: &str) -> String {
        format!(
            "{}://{}/{source}",
            self.source_scheme, self.source_authority
        )
    }

    /// The identifier of an activity an actor published, from a token the caller minted.
    #[must_use]
    pub fn activity_id(&self, actor: &str, token: &str) -> String {
        format!("{actor}/{}/{token}", self.activity_path)
    }

    /// A receipt's activity reference, from a token the caller minted.
    #[must_use]
    pub fn receipt_ref(&self, token: &str) -> String {
        format!(
            "{}:{}:{}:{token}",
            self.id_root, self.id_scope, self.receipt_ref_kind
        )
    }

    /// Whether every name in the profile is present and shaped for the record it fills.
    pub fn check(&self) -> Result<(), Refusal> {
        if self.id_root.is_empty() {
            return Err(incomplete("profile.id_root"));
        }
        if !id::is_root(&self.id_root) {
            return Err(not_shaped(
                "profile.id_root",
                "one or more [a-z0-9-]+ segments joined by colons",
            ));
        }
        if self.id_scope.is_empty() {
            return Err(incomplete("profile.id_scope"));
        }
        if !id::is_segment(&self.id_scope) {
            return Err(not_shaped("profile.id_scope", "[a-z0-9-]+"));
        }
        for (kind, platform) in &self.platform_by_kind {
            if kind.is_empty() || platform.is_empty() {
                return Err(incomplete("profile.platform_by_kind"));
            }
        }
        for (name, value) in [
            ("profile.platform_other", &self.platform_other),
            ("profile.holder_prefix", &self.holder_prefix),
            ("profile.grant_prefix", &self.grant_prefix),
            ("profile.context_key", &self.context_key),
            ("profile.receipt_ref_kind", &self.receipt_ref_kind),
        ] {
            if value.is_empty() {
                return Err(incomplete(name));
            }
        }
        for (index, operation) in self.default_scope.iter().enumerate() {
            if operation.is_empty() {
                return Err(incomplete(format!("profile.default_scope[{index}]")));
            }
        }
        if !uri::is_absolute(&self.dialect_ref) {
            return Err(not_shaped("profile.dialect_ref", "an absolute URI"));
        }
        if !is_scheme(&self.source_scheme) {
            return Err(not_shaped(
                "profile.source_scheme",
                "a URI scheme: a letter, then letters, digits, '+', '-' or '.'",
            ));
        }
        if self.source_authority.is_empty() {
            return Err(incomplete("profile.source_authority"));
        }
        if !uri::is_absolute(&self.actor_base) || self.actor_base.ends_with('/') {
            return Err(not_shaped(
                "profile.actor_base",
                "an absolute URI with no trailing slash",
            ));
        }
        if !uri::is_absolute(&self.actor()) {
            return Err(not_shaped("profile.actor_name", "no whitespace, no slash"));
        }
        if !uri::is_absolute(&self.context_iri) {
            return Err(not_shaped("profile.context_iri", "an absolute URI"));
        }
        if self.activity_path.is_empty() || self.activity_path.contains('/') {
            return Err(not_shaped("profile.activity_path", "a single path segment"));
        }
        if !id::is_segment(&self.receipt_ref_kind) {
            return Err(not_shaped("profile.receipt_ref_kind", "[a-z0-9-]+"));
        }
        Ok(())
    }
}

/// The three facts of a tenancy that the projection reads.
///
/// Everything else a caller's execution context holds -- clients, credentials, the transports a
/// record is published over -- stays with the caller; a receipt projection needs a realm for an
/// empty holder's default, a mount for the grant, and a source name for an observation's
/// provenance.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Deployment {
    /// The realm an empty holder defaults to.
    pub realm: String,
    /// The mount the authority grant names.
    pub mount_point: String,
    /// The population an observation cites as its source.
    pub source: String,
}

impl Deployment {
    /// A deployment named by the three facts the projection reads.
    #[must_use]
    pub fn new(realm: &str, mount_point: &str, source: &str) -> Self {
        Self {
            realm: realm.to_owned(),
            mount_point: mount_point.to_owned(),
            source: source.to_owned(),
        }
    }

    /// Whether every fact is present.
    pub fn check(&self) -> Result<(), Refusal> {
        for (name, value) in [
            ("deployment.realm", &self.realm),
            ("deployment.mount_point", &self.mount_point),
            ("deployment.source", &self.source),
        ] {
            if value.is_empty() {
                return Err(incomplete(name));
            }
        }
        Ok(())
    }
}

/// `ALPHA *( ALPHA / DIGIT / "+" / "-" / "." )`.
fn is_scheme(text: &str) -> bool {
    let mut bytes = text.bytes();
    let Some(first) = bytes.next() else {
        return false;
    };
    first.is_ascii_alphabetic()
        && bytes.all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'-' | b'.'))
}

fn incomplete(field: impl Into<String>) -> Refusal {
    Refusal::new(
        Code::NamingIncomplete,
        format!("{} is required and may not be empty", field.into()),
    )
}

fn not_shaped(field: impl AsRef<str>, expected: impl AsRef<str>) -> Refusal {
    Refusal::new(
        Code::NamingNotShaped,
        format!("{} must be {}", field.as_ref(), expected.as_ref()),
    )
}
