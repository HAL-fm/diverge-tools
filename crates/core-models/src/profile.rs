//! The deployment vocabulary, supplied as data.
//!
//! The reference hardcodes three kinds of name into the model: the prefixes an identity and an
//! actor may carry, the urn it builds a state name under, the locator scheme and state type it
//! parses, the event type it routes, the JSON-LD context it defaults to, and the signature type it
//! stamps. All of those are one operator's vocabulary, not a rule of the record, so they arrive
//! here as a value with neutral defaults of the form `diverge:<role>:<id>` (gotcha 13).
//!
//! A profile is a plain value: `Profile { event_type: "acme.node".into(), ..Profile::neutral() }`.
//! Nothing is validated at load because nothing here can be wrong in a way that is not visible:
//! an empty prefix is *skipped* rather than matched, so a profile with no identity prefix accepts
//! no identity instead of accepting every string (a prefix of `""` matches everything, which is
//! the one configuration that would fail open).

/// The names one deployment uses for the records it routes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Profile {
    /// The prefixes an identity may start with: `urn:diverge:` by default. The locator scheme is
    /// always accepted too, because a record written before identities were urns carries its
    /// locator in the identity field.
    pub identity_prefixes: Vec<String>,
    /// The prefixes an actor may start with. The reference accepted a role-qualified name, a
    /// locator and a bare `@name`; these are the neutral forms of the same three.
    pub actor_prefixes: Vec<String>,
    /// The scheme of a state locator (`<scheme>://<server>/room/<room>/state/<state type>/<key>`).
    pub locator_scheme: String,
    /// The state type segment of a locator.
    pub state_type: String,
    /// The event type this crate routes; any other event type is not a state event here.
    pub event_type: String,
    /// The JSON-LD context a node carries by default.
    pub context_url: String,
    /// The signature type a node stamps when the caller does not say.
    pub signature_type: String,
    /// The root a state urn is built under, before the record kind.
    pub urn_root: String,
    /// The kind a record urn names, before the `domain.slug` part.
    pub record_kind: String,
}

impl Profile {
    /// The neutral vocabulary: `diverge:<role>:<id>` names, a `diverge://` locator and a
    /// `urn:diverge:core.state` urn root. No operator's name appears here.
    #[must_use]
    pub fn neutral() -> Self {
        Self {
            identity_prefixes: vec!["urn:diverge:".to_string()],
            actor_prefixes: vec![
                "diverge:participant:".to_string(),
                "diverge://".to_string(),
                "@".to_string(),
            ],
            locator_scheme: "diverge".to_string(),
            state_type: "diverge.node".to_string(),
            event_type: "diverge.node".to_string(),
            context_url: "https://www.w3.org/ns/activitystreams".to_string(),
            signature_type: "DivergeSignature2026".to_string(),
            urn_root: "urn:diverge:core.state".to_string(),
            record_kind: "record".to_string(),
        }
    }

    /// The prefix a locator starts with.
    #[must_use]
    pub fn locator_prefix(&self) -> String {
        format!("{}://", self.locator_scheme)
    }

    /// The prefix a record urn starts with, before the name.
    #[must_use]
    pub fn record_urn_prefix(&self) -> String {
        format!("{}:{}:", self.urn_root, self.record_kind)
    }

    /// Every prefix an identity may carry, in declaration order, for a refusal that names them.
    #[must_use]
    pub fn identity_prefixes_with_locator(&self) -> Vec<String> {
        let mut prefixes = self.identity_prefixes.clone();
        prefixes.push(self.locator_prefix());
        prefixes
    }

    /// Whether an identity is acceptable. The check is a *prefix* check, as in the reference
    /// (`_validate_node_id`, models.py L240-250): a prefix on its own is accepted, because a shape
    /// is not being validated here, only a namespace claim (gotcha 5).
    #[must_use]
    pub fn accepts_identity(&self, value: &str) -> bool {
        let locator = self.locator_prefix();
        starts_with_any(value, &self.identity_prefixes)
            || (!locator.is_empty() && value.starts_with(&locator))
    }

    /// Whether an actor is acceptable. Also a prefix check (`_validate_actor`, L252-260); a bare
    /// `@` is accepted, as the reference accepts it.
    #[must_use]
    pub fn accepts_actor(&self, value: &str) -> bool {
        starts_with_any(value, &self.actor_prefixes)
    }
}

impl Default for Profile {
    fn default() -> Self {
        Self::neutral()
    }
}

/// An empty prefix is skipped: `"".starts_with("")` is true for every string, so honouring one
/// would turn a misconfigured profile into an open door.
fn starts_with_any(value: &str, prefixes: &[String]) -> bool {
    prefixes
        .iter()
        .filter(|prefix| !prefix.is_empty())
        .any(|prefix| value.starts_with(prefix.as_str()))
}
