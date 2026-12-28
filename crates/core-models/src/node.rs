//! The node: an identity, an actor, a spec, a status, an optional signature, and the canonical form
//! a signature covers.
//!
//! The reference model is the node model (models.py L168-343). Everything it validates is validated
//! here on the way in, and every refusal is a [`Error`] rather than a raised exception.

use crate::error::{Code, Error};
use crate::profile::Profile;
use crate::value::{Map, Value, render_canonical};

/// The name the signature is carried under. It is removed from the canonical form: a signature
/// cannot be inside what it signs (`canonical_dict_for_signing`, models.py L333-337).
pub const SIGNATURE_FIELD: &str = "signature";

/// The name the specification is carried under. The diff reports a change to this top-level name
/// separately, so it is a constant here rather than a bare string in two places.
pub const SPEC_FIELD: &str = "spec";

/// The closed set of object types a node may declare.
///
/// The reference's `Literal` (models.py L185-188) names one deployment's own type in the last
/// variant; the neutral name is `Node`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum NodeType {
    /// A plain object.
    Object,
    /// A service.
    Service,
    /// Infrastructure.
    Infrastructure,
    /// A state node.
    Node,
}

impl NodeType {
    /// The name this type is written as.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Object => "Object",
            Self::Service => "Service",
            Self::Infrastructure => "Infrastructure",
            Self::Node => "Node",
        }
    }

    /// The type a name stands for, if it names one.
    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        match name {
            "Object" => Some(Self::Object),
            "Service" => Some(Self::Service),
            "Infrastructure" => Some(Self::Infrastructure),
            "Node" => Some(Self::Node),
            _ => None,
        }
    }
}

/// The JSON-LD context a node carries: one name, or several.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Context {
    /// A single context name.
    One(String),
    /// Several context names, in order.
    Many(Vec<String>),
}

impl Context {
    fn as_value(&self) -> Value {
        match self {
            Self::One(name) => Value::text(name.clone()),
            Self::Many(names) => {
                Value::Array(names.iter().map(|name| Value::text(name.clone())).collect())
            }
        }
    }

    fn from_value(value: &Value, field: &str) -> Result<Self, Error> {
        match value {
            Value::Text(name) => Ok(Self::One(name.clone())),
            Value::Array(items) => {
                let mut names = Vec::with_capacity(items.len());
                for item in items {
                    match item {
                        Value::Text(name) => names.push(name.clone()),
                        _ => return Err(shape(field, "a list of text")),
                    }
                }
                Ok(Self::Many(names))
            }
            _ => Err(shape(field, "text or a list of text")),
        }
    }
}

/// The declarative specification of a node (`InfraSpec`, models.py L137-165).
///
/// Two field names are neutralised and documented where they are declared: the transit key of a
/// particular signing service is [`Spec::signing_key`], and the assumable role of a particular
/// identity provider is [`Spec::assumable_role`]. The rules are unchanged: six named fields, and
/// anything else kept as an extra.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Spec {
    /// The repository the specification is declared in, if any.
    pub source_repo: Option<String>,
    /// The artifact repository the specification builds into, if any.
    pub artifact_repo: Option<String>,
    /// The signing key this node's signature is made with, if any.
    pub signing_key: Option<String>,
    /// The role a reconciler assumes to apply this node, if any.
    pub assumable_role: Option<String>,
    /// Arbitrary parameters, in the order the caller supplied them.
    pub parameters: Map,
    /// The keys or identifiers this node depends on, in order.
    pub dependencies: Vec<String>,
    /// Any field the specification carries that is not one of the six above.
    pub extra: Map,
}

impl Spec {
    /// An empty specification: no repositories, no key, and empty parameters and dependencies,
    /// which is what the reference's `default_factory` produces.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// The document form, with an absent field left out.
    fn to_value(&self) -> Value {
        let mut map = Map::new();
        for (name, value) in self.extra.iter() {
            map.insert(name, value.clone());
        }
        if let Some(source_repo) = &self.source_repo {
            map.insert("source_repo", Value::text(source_repo.clone()));
        }
        if let Some(artifact_repo) = &self.artifact_repo {
            map.insert("artifact_repo", Value::text(artifact_repo.clone()));
        }
        if let Some(signing_key) = &self.signing_key {
            map.insert("signing_key", Value::text(signing_key.clone()));
        }
        if let Some(assumable_role) = &self.assumable_role {
            map.insert("assumable_role", Value::text(assumable_role.clone()));
        }
        map.insert("parameters", Value::Object(self.parameters.clone()));
        map.insert(
            "dependencies",
            Value::Array(
                self.dependencies
                    .iter()
                    .map(|dependency| Value::text(dependency.clone()))
                    .collect(),
            ),
        );
        Value::Object(map)
    }

    fn from_value(value: &Value, field: &str) -> Result<Self, Error> {
        let Value::Object(map) = value else {
            return Err(shape(field, "an object"));
        };
        let mut spec = Self::new();
        for (name, item) in map.iter() {
            match name {
                "source_repo" => spec.source_repo = optional_text(item, name)?,
                "artifact_repo" => spec.artifact_repo = optional_text(item, name)?,
                "signing_key" => spec.signing_key = optional_text(item, name)?,
                "assumable_role" => spec.assumable_role = optional_text(item, name)?,
                "parameters" => {
                    let Value::Object(parameters) = item else {
                        return Err(shape("parameters", "an object"));
                    };
                    spec.parameters = parameters.clone();
                }
                "dependencies" => {
                    let Value::Array(items) = item else {
                        return Err(shape("dependencies", "a list of text"));
                    };
                    let mut dependencies = Vec::with_capacity(items.len());
                    for entry in items {
                        match entry {
                            Value::Text(dependency) => dependencies.push(dependency.clone()),
                            _ => return Err(shape("dependencies", "a list of text")),
                        }
                    }
                    spec.dependencies = dependencies;
                }
                other => {
                    spec.extra.insert(other, item.clone());
                }
            }
        }
        Ok(spec)
    }
}

/// A signature envelope (`SignatureModel`, models.py L117-134).
///
/// The timestamp is the caller's text. The reference's field defaults to *the clock*, which is why
/// it is not a default here at all: two constructions of the same node would otherwise render
/// different bytes (gotcha 9). The caller supplies the stamp, or leaves it absent.
#[derive(Debug, Clone, PartialEq)]
pub struct Signature {
    /// The signature type name, from the profile unless the caller says otherwise.
    pub kind: String,
    /// The identifier of the key that signed.
    pub key_id: String,
    /// The signature value.
    pub value: String,
    /// The key version used, if the caller records one.
    pub key_version: Option<i64>,
    /// When the signature was made, as the caller's text.
    pub timestamp: Option<String>,
    /// Any field the envelope carries that is not one of the five above.
    pub extra: Map,
}

impl Signature {
    /// A signature envelope of the profile's type, with no timestamp: the caller stamps it or
    /// leaves it out.
    #[must_use]
    pub fn new(key_id: &str, value: &str, profile: &Profile) -> Self {
        Self {
            kind: profile.signature_type.clone(),
            key_id: key_id.to_string(),
            value: value.to_string(),
            key_version: None,
            timestamp: None,
            extra: Map::new(),
        }
    }

    /// Record the key version.
    #[must_use]
    pub fn with_key_version(mut self, version: i64) -> Self {
        self.key_version = Some(version);
        self
    }

    /// Record when the signature was made, as text the caller supplies.
    #[must_use]
    pub fn with_timestamp(mut self, timestamp: &str) -> Self {
        self.timestamp = Some(timestamp.to_string());
        self
    }

    fn to_value(&self) -> Value {
        let mut map = Map::new();
        for (name, value) in self.extra.iter() {
            map.insert(name, value.clone());
        }
        map.insert("type", Value::text(self.kind.clone()));
        map.insert("key_id", Value::text(self.key_id.clone()));
        map.insert("value", Value::text(self.value.clone()));
        if let Some(version) = self.key_version {
            map.insert("key_version", Value::Int(version));
        }
        if let Some(timestamp) = &self.timestamp {
            map.insert("timestamp", Value::text(timestamp.clone()));
        }
        Value::Object(map)
    }

    fn from_value(value: &Value, field: &str, profile: &Profile) -> Result<Self, Error> {
        let Value::Object(map) = value else {
            return Err(shape(field, "an object"));
        };
        let kind = match map.get("type") {
            Some(Value::Text(kind)) => kind.clone(),
            Some(_) => return Err(shape("type", "text")),
            None => profile.signature_type.clone(),
        };
        let key_id = required_text(map, "key_id")?;
        let value_text = required_text(map, "value")?;
        let mut signature = Self {
            kind,
            key_id,
            value: value_text,
            key_version: None,
            timestamp: None,
            extra: Map::new(),
        };
        for (name, item) in map.iter() {
            match name {
                "type" | "key_id" | "value" => {}
                "key_version" => match item {
                    Value::Int(version) => signature.key_version = Some(*version),
                    _ => return Err(shape("key_version", "an integer")),
                },
                "timestamp" => signature.timestamp = optional_text(item, "timestamp")?,
                other => {
                    signature.extra.insert(other, item.clone());
                }
            }
        }
        Ok(signature)
    }
}

/// A state node: the record a state event carries.
///
/// The identity and the actor are private and validated on construction, because both are claims
/// about a namespace and a record that makes a claim it cannot support should not exist. The rest
/// is set through the builders, which take the node and return it.
#[derive(Debug, Clone, PartialEq)]
pub struct Node {
    context: Context,
    node_type: NodeType,
    id: String,
    locator: Option<String>,
    attributed_to: String,
    name: Option<String>,
    summary: Option<String>,
    published: Option<String>,
    updated: Option<String>,
    spec: Spec,
    status: Option<Map>,
    signature: Option<Signature>,
    extra: Map,
}

impl Node {
    /// Build a node with the profile's defaults: the profile's context, the `Object` type, an empty
    /// specification, an empty status and no signature or timestamps.
    ///
    /// The identity must start with one of the profile's identity prefixes or with the locator
    /// scheme, and the actor with one of the profile's actor prefixes (`_validate_node_id`,
    /// models.py L238-250 and `_validate_actor`, L252-260). Both are prefix checks, not shape
    /// checks: `urn:diverge:` on its own is accepted (gotcha 5).
    pub fn new(id: &str, attributed_to: &str, profile: &Profile) -> Result<Self, Error> {
        if !profile.accepts_identity(id) {
            return Err(Error::new(
                Code::InvalidIdentity,
                format!(
                    "Invalid node identity '{id}'. Must start with one of: {}",
                    profile.identity_prefixes_with_locator().join(", ")
                ),
            ));
        }
        if !profile.accepts_actor(attributed_to) {
            return Err(Error::new(
                Code::InvalidActor,
                format!(
                    "Invalid actor identity '{attributed_to}'. Must start with one of: {}",
                    profile.actor_prefixes.join(", ")
                ),
            ));
        }
        Ok(Self {
            context: Context::One(profile.context_url.clone()),
            node_type: NodeType::Object,
            id: id.to_string(),
            locator: None,
            attributed_to: attributed_to.to_string(),
            name: None,
            summary: None,
            published: None,
            updated: None,
            spec: Spec::new(),
            status: Some(Map::new()),
            signature: None,
            extra: Map::new(),
        })
    }

    /// Read a node out of a document, the way `model_validate` does (models.py L467).
    ///
    /// A document that is not an object, that has no identity or actor, or that carries a field of
    /// the wrong shape, is a refusal rather than an absent node; the caller that wants the
    /// reference's `None` (as `to_infra_node` returns) asks for `ok()`.
    pub fn from_value(value: &Value, profile: &Profile) -> Result<Self, Error> {
        let Value::Object(map) = value else {
            return Err(shape("node", "an object"));
        };
        let id = required_text(map, "id")?;
        let attributed_to = required_text(map, "attributedTo")?;
        let mut node = Self::new(&id, &attributed_to, profile)?;
        for (name, item) in map.iter() {
            match name {
                "@context" => node.context = Context::from_value(item, "@context")?,
                "type" => match item {
                    Value::Text(name) => match NodeType::parse(name) {
                        Some(node_type) => node.node_type = node_type,
                        None => {
                            return Err(Error::new(
                                Code::InvalidNodeShape,
                                format!("Unknown node type '{name}'"),
                            ));
                        }
                    },
                    _ => return Err(shape("type", "text")),
                },
                "id" | "attributedTo" => {}
                "locator" => node.locator = optional_text(item, "locator")?,
                "name" => node.name = optional_text(item, "name")?,
                "summary" => node.summary = optional_text(item, "summary")?,
                "published" => node.published = optional_text(item, "published")?,
                "updated" => node.updated = optional_text(item, "updated")?,
                "spec" => node.spec = Spec::from_value(item, "spec")?,
                "status" => match item {
                    Value::Object(status) => node.status = Some(status.clone()),
                    Value::Null => node.status = None,
                    _ => return Err(shape("status", "an object")),
                },
                SIGNATURE_FIELD => {
                    if !matches!(item, Value::Null) {
                        node.signature =
                            Some(Signature::from_value(item, SIGNATURE_FIELD, profile)?);
                    }
                }
                other => {
                    node.extra.insert(other, item.clone());
                }
            }
        }
        Ok(node)
    }

    /// The identity.
    #[must_use]
    pub fn id(&self) -> &str {
        &self.id
    }

    /// The actor accountable for the record.
    #[must_use]
    pub fn attributed_to(&self) -> &str {
        &self.attributed_to
    }

    /// The object type.
    #[must_use]
    pub fn node_type(&self) -> NodeType {
        self.node_type
    }

    /// The JSON-LD context.
    #[must_use]
    pub fn context(&self) -> &Context {
        &self.context
    }

    /// The locator, when the record has one.
    #[must_use]
    pub fn locator(&self) -> Option<&str> {
        self.locator.as_deref()
    }

    /// The human-readable name.
    #[must_use]
    pub fn name(&self) -> Option<&str> {
        self.name.as_deref()
    }

    /// The summary.
    #[must_use]
    pub fn summary(&self) -> Option<&str> {
        self.summary.as_deref()
    }

    /// When the record was published, as the caller's text.
    #[must_use]
    pub fn published(&self) -> Option<&str> {
        self.published.as_deref()
    }

    /// When the record was last updated, as the caller's text.
    #[must_use]
    pub fn updated(&self) -> Option<&str> {
        self.updated.as_deref()
    }

    /// The specification.
    #[must_use]
    pub fn spec(&self) -> &Spec {
        &self.spec
    }

    /// The observed status, when the record carries one.
    #[must_use]
    pub fn status(&self) -> Option<&Map> {
        self.status.as_ref()
    }

    /// The signature, when the record is signed.
    #[must_use]
    pub fn signature(&self) -> Option<&Signature> {
        self.signature.as_ref()
    }

    /// Any field the document carried that is not one of the record's own.
    #[must_use]
    pub fn extra(&self) -> &Map {
        &self.extra
    }

    /// Set the context.
    #[must_use]
    pub fn with_context(mut self, context: Context) -> Self {
        self.context = context;
        self
    }

    /// Set the object type.
    #[must_use]
    pub fn with_type(mut self, node_type: NodeType) -> Self {
        self.node_type = node_type;
        self
    }

    /// Set the locator.
    #[must_use]
    pub fn with_locator(mut self, locator: &str) -> Self {
        self.locator = Some(locator.to_string());
        self
    }

    /// Set the human-readable name.
    #[must_use]
    pub fn with_name(mut self, name: &str) -> Self {
        self.name = Some(name.to_string());
        self
    }

    /// Set the summary.
    #[must_use]
    pub fn with_summary(mut self, summary: &str) -> Self {
        self.summary = Some(summary.to_string());
        self
    }

    /// Set the publication time, as text the caller supplies.
    #[must_use]
    pub fn with_published(mut self, published: &str) -> Self {
        self.published = Some(published.to_string());
        self
    }

    /// Set the update time, as text the caller supplies.
    #[must_use]
    pub fn with_updated(mut self, updated: &str) -> Self {
        self.updated = Some(updated.to_string());
        self
    }

    /// Set the specification.
    #[must_use]
    pub fn with_spec(mut self, spec: Spec) -> Self {
        self.spec = spec;
        self
    }

    /// Set the observed status.
    #[must_use]
    pub fn with_status(mut self, status: Map) -> Self {
        self.status = Some(status);
        self
    }

    /// Remove the observed status, so the field is absent rather than empty.
    #[must_use]
    pub fn without_status(mut self) -> Self {
        self.status = None;
        self
    }

    /// Attach a signature.
    #[must_use]
    pub fn with_signature(mut self, signature: Signature) -> Self {
        self.signature = Some(signature);
        self
    }

    /// Add a field the record does not declare. A name the record already has is ignored, because
    /// the record's own field is the value; a document that carried it would have been read into
    /// that field instead.
    #[must_use]
    pub fn with_extra_field(mut self, name: &str, value: impl Into<Value>) -> Self {
        if !is_node_field(name) {
            self.extra.insert(name, value);
        }
        self
    }

    /// The whole record as a document, signature included.
    #[must_use]
    pub fn to_value(&self) -> Value {
        let mut map = Map::new();
        for (name, value) in self.extra.iter() {
            map.insert(name, value.clone());
        }
        map.insert("@context", self.context.as_value());
        map.insert("type", Value::text(self.node_type.as_str()));
        map.insert("id", Value::text(self.id.clone()));
        if let Some(locator) = &self.locator {
            map.insert("locator", Value::text(locator.clone()));
        }
        map.insert("attributedTo", Value::text(self.attributed_to.clone()));
        if let Some(name) = &self.name {
            map.insert("name", Value::text(name.clone()));
        }
        if let Some(summary) = &self.summary {
            map.insert("summary", Value::text(summary.clone()));
        }
        if let Some(published) = &self.published {
            map.insert("published", Value::text(published.clone()));
        }
        if let Some(updated) = &self.updated {
            map.insert("updated", Value::text(updated.clone()));
        }
        map.insert(SPEC_FIELD, self.spec.to_value());
        if let Some(status) = &self.status {
            map.insert("status", Value::Object(status.clone()));
        }
        if let Some(signature) = &self.signature {
            map.insert(SIGNATURE_FIELD, signature.to_value());
        }
        Value::Object(map)
    }

    /// The canonical form a signature covers.
    ///
    /// The rule, from `canonical_dict_for_signing` and `canonical_json` (models.py L333-342) with
    /// `_normalize_for_canonical` (L345-353): object names sorted, no whitespace between tokens,
    /// UTF-8 written as it is, the signature left out, and a model field that is absent left out.
    /// A `null` that sits *inside* a plain object or array is not a model field and stays (measured
    /// against the reference; `tests/canonical_vectors.rs` pins both halves).
    ///
    /// This is **not** the workspace's shared signed-bytes rule, and no tool should treat these
    /// bytes as if it were: this form keeps floats, keeps non-ASCII object names, keeps the UTC
    /// offset of a timestamp as it was written, keeps fields the model does not declare, and
    /// removes exactly one name (`signature`). The shared rule refuses floats and non-ASCII names,
    /// normalises timestamps to UTC and removes paths it is told about (see gotcha 8). The two
    /// overlap in sorting names and separating tokens with `,` and `:`, and nothing more.
    #[must_use]
    pub fn canonical_json(&self) -> String {
        let mut document = self.to_value();
        if let Value::Object(map) = &mut document {
            map.remove(SIGNATURE_FIELD);
        }
        render_canonical(&document)
    }

    /// Split the record's locator into `(server, room, state key)` (`parse_id`, models.py L320-331).
    ///
    /// A urn identity carries no host, so the locator is read from [`Node::locator`] when it is
    /// present and from the identity when it is not (a record written before identities were urns
    /// carries its locator there).
    pub fn parse_locator(&self, profile: &Profile) -> Result<(String, String, String), Error> {
        // `self.matrixUri or self.id` in the reference (models.py L453): an empty string is falsy
        // there, so a locator of `""` falls back to the identity rather than being parsed as one.
        let locator = match self.locator.as_deref() {
            Some(value) if !value.is_empty() => value,
            _ => self.id.as_str(),
        };
        split_locator(locator, profile)
    }

    /// Build a state urn: `<urn root>:<kind>:<part.part...>` (`build_state_urn`, models.py
    /// L277-285).
    ///
    /// Parts are stripped, lowercased and joined with `.`, and a blank part is dropped. A part that
    /// contains `:` or `/` is refused, because either would let a part rewrite the urn's own
    /// structure. A part that contains `.` is *not* refused, so `("a.b", "c")` and `("a", "b.c")`
    /// render one urn: the same collapse as gotcha 1, in the urn's own delimiter.
    pub fn build_state_urn(profile: &Profile, kind: &str, parts: &[&str]) -> Result<String, Error> {
        let cleaned: Vec<String> = parts
            .iter()
            .map(|part| part.trim().to_lowercase())
            .filter(|part| !part.is_empty())
            .collect();
        if cleaned.is_empty() || kind.trim().is_empty() {
            return Err(Error::new(
                Code::EmptyUrn,
                "A state urn needs a kind and at least one name part",
            ));
        }
        for part in &cleaned {
            if part.contains(':') || part.contains('/') {
                return Err(Error::new(
                    Code::InvalidUrnPart,
                    format!("Invalid state urn component: '{part}'"),
                ));
            }
        }
        Ok(format!(
            "{}:{}:{}",
            profile.urn_root,
            kind.trim().to_lowercase(),
            cleaned.join(".")
        ))
    }

    /// Build the urn of a record (`build_chat_record_urn`, models.py L298-305), which is the state
    /// urn under the profile's record kind.
    pub fn build_record_urn(profile: &Profile, domain: &str, slug: &str) -> Result<String, Error> {
        Self::build_state_urn(profile, &profile.record_kind, &[domain, slug])
    }

    /// Read `(domain, slug)` out of a record urn (`parse_chat_record_urn`, models.py L307-318).
    ///
    /// The name after the kind must match `[a-z0-9][a-z0-9._-]*` and must carry a dot, so a leading
    /// dot, a hyphen or an uppercase letter is refused, and so is a kind this profile does not
    /// name. One trailing newline is tolerated, because Python's `$` matches before it and the
    /// reference therefore accepts it (gotcha 7); two are not.
    pub fn parse_record_urn(profile: &Profile, urn: &str) -> Result<(String, String), Error> {
        let prefix = profile.record_urn_prefix();
        let name = strip_end_anchor(urn).strip_prefix(&prefix);
        let Some(name) = name.filter(|name| is_record_name(name)) else {
            return Err(Error::new(
                Code::UnparsableRecordUrn,
                format!("Cannot parse record urn: {urn}"),
            ));
        };
        let (domain, slug) = match name.split_once('.') {
            Some((domain, slug)) => (domain, slug),
            None => (name, ""),
        };
        if domain.is_empty() || slug.is_empty() {
            return Err(Error::new(
                Code::IncompleteRecordUrn,
                format!("Record urn lacks a domain.slug name: {urn}"),
            ));
        }
        Ok((domain.to_string(), slug.to_string()))
    }

    /// Build the exact locator of a state event (the exact locator builder, models.py L287-296).
    ///
    /// The room's `!` marker is *added* when it is missing, because a locator that cannot be
    /// resolved is not a locator (gotcha 6).
    #[must_use]
    pub fn build_locator(
        profile: &Profile,
        server: &str,
        room_id: &str,
        state_key: &str,
    ) -> String {
        let room = room_id.trim_matches('/');
        let marked = if room.starts_with('!') {
            room.to_string()
        } else {
            format!("!{room}")
        };
        format!(
            "{}://{}/room/{}/state/{}/{}",
            profile.locator_scheme,
            clean_server(server),
            marked,
            profile.state_type,
            state_key
        )
    }

    /// Build the legacy locator (the legacy locator builder, models.py L262-267), which *strips* the room's
    /// `!` marker.
    ///
    /// The reference used this form as an identity as well as a locator, and an identity must not
    /// carry a room marker; that is why the two builders disagree about `!` (gotcha 6). Keep them
    /// apart: [`Node::build_locator`] is the one a caller resolves.
    #[must_use]
    pub fn build_locator_legacy(
        profile: &Profile,
        server: &str,
        room_id: &str,
        state_key: &str,
    ) -> String {
        let room = room_id.replace('!', "");
        format!(
            "{}://{}/room/{}/state/{}/{}",
            profile.locator_scheme,
            clean_server(server),
            room.trim_matches('/'),
            profile.state_type,
            state_key
        )
    }

    /// Build an actor locator: `<scheme>://<server>/user/<id>` (`build_attributed_to`, models.py
    /// L269-274), with a leading `@` on the user removed.
    #[must_use]
    pub fn build_actor(profile: &Profile, server: &str, user_id: &str) -> String {
        format!(
            "{}://{}/user/{}",
            profile.locator_scheme,
            clean_server(server),
            user_id.trim_start_matches('@').trim_matches('/')
        )
    }
}

/// Split a locator into `(server, room, state key)`.
fn split_locator(locator: &str, profile: &Profile) -> Result<(String, String, String), Error> {
    let failure = || {
        Error::new(
            Code::UnparsableLocator,
            format!("Cannot parse state locator: {locator}"),
        )
    };
    let text = strip_end_anchor(locator);
    let prefix = profile.locator_prefix();
    let rest = text.strip_prefix(&prefix).ok_or_else(failure)?;
    let (server, rest) = rest.split_once('/').ok_or_else(failure)?;
    let rest = rest.strip_prefix("room/").ok_or_else(failure)?;
    let (room, rest) = rest.split_once('/').ok_or_else(failure)?;
    let state = format!("state/{}/", profile.state_type);
    let state_key = rest.strip_prefix(&state).ok_or_else(failure)?;
    if server.is_empty() || room.is_empty() || state_key.is_empty() {
        return Err(failure());
    }
    Ok((server.to_string(), room.to_string(), state_key.to_string()))
}

/// Strip the scheme from a server name and trim its slashes, as the reference does before it builds
/// a locator.
fn clean_server(server: &str) -> String {
    server
        .replace("https://", "")
        .replace("http://", "")
        .trim_matches('/')
        .to_string()
}

/// Drop at most one trailing newline, so an end anchor behaves as Python's `$` does: it matches at
/// the end of the string or just before a final newline, and never before two.
fn strip_end_anchor(text: &str) -> &str {
    text.strip_suffix('\n').map_or(text, |rest| rest)
}

/// Whether a record urn's name matches `[a-z0-9][a-z0-9._-]*`.
fn is_record_name(name: &str) -> bool {
    let mut characters = name.chars();
    let Some(first) = characters.next() else {
        return false;
    };
    let starts = first.is_ascii_lowercase() || first.is_ascii_digit();
    starts
        && characters.all(|character| {
            character.is_ascii_lowercase()
                || character.is_ascii_digit()
                || character == '.'
                || character == '_'
                || character == '-'
        })
}

/// Whether a name is one of the record's own fields, which an extra may not shadow.
fn is_node_field(name: &str) -> bool {
    matches!(
        name,
        "@context"
            | "type"
            | "id"
            | "locator"
            | "attributedTo"
            | "name"
            | "summary"
            | "published"
            | "updated"
            | "spec"
            | "status"
            | SIGNATURE_FIELD
    )
}

/// A field of the wrong shape.
fn shape(field: &str, expected: &str) -> Error {
    Error::new(
        Code::InvalidNodeShape,
        format!("Field '{field}' must be {expected}"),
    )
}

/// A required text field.
fn required_text(map: &Map, name: &str) -> Result<String, Error> {
    match map.get(name) {
        Some(Value::Text(text)) => Ok(text.clone()),
        Some(_) => Err(shape(name, "text")),
        None => Err(Error::new(
            Code::InvalidNodeShape,
            format!("Document has no '{name}'"),
        )),
    }
}

/// A field that may be absent: `null` reads as absent, as an optional model field does, and
/// anything but text is refused.
fn optional_text(value: &Value, name: &str) -> Result<Option<String>, Error> {
    match value {
        Value::Null => Ok(None),
        Value::Text(text) => Ok(Some(text.clone())),
        _ => Err(shape(name, "text")),
    }
}
