//! An emitter's event type and field names, translated into the consumer's vocabulary from data.
//!
//! The reference calls this a lookup rather than a switch, and that is the whole idea: an emitter can
//! introduce a lifecycle event and the consumer learns it from a file, instead of every new event needing a
//! release of the consumer. This crate keeps the lookup and drops the switch entirely — there are **no
//! built-in routes**, because a built-in route is a hardcoded emitter name, and the names belong to the
//! deployment.
//!
//! # The mapping is data
//!
//! A [`Route`] names the handler this consumer already dispatches, an optional `action` the emitter's type
//! implies (so the emitter never has to say "JOIN"), and field rules that say where each field lives in the
//! emitter's payload. The rules are loaded through [`MapSource`], so a file, a database row or a test
//! fixture is the caller's choice, and the crate never opens anything.
//!
//! Two document shapes are accepted:
//!
//! ```json
//! {
//!   "tenant.example.thing.created": {
//!     "handler": "StorageEvent",
//!     "fields": {"objectId": "object_id"}
//!   }
//! }
//! ```
//!
//! and, when an entry needs a `required` flag or when duplicates should be detectable:
//!
//! ```json
//! {
//!   "routes": [
//!     {
//!       "type": "tenant.example.thing.created",
//!       "handler": "StorageEvent",
//!       "fields": {"objectId": {"source": "object_id", "required": true}}
//!     }
//!   ]
//! }
//! ```
//!
//! # Fail closed
//!
//! - An event type that is empty or whitespace-only is refused as malformed, not looked up.
//! - An event type that is not in the table is refused as unmapped. The reference returned
//!   `(type, false)` and let its caller answer 400; the information is the same, and this crate makes the
//!   refusal the only way to use the API so it cannot be forgotten.
//! - A field marked `required` whose source is absent, or present but not a non-empty string, is refused.
//! - A file that cannot be parsed, a route with no handler, a route whose type or field names are empty, or
//!   two routes for one type in one document, is a [`LoadError`]. Nothing falls back to a default table: a
//!   deployment that has not configured a map gets an empty one, and every lookup then refuses.
//! - Two sources that declare one type with byte-identical routes are not a conflict (two files agreeing);
//!   anything else is [`LoadError::ConflictingRoute`]. The comparison is of the whole route, not of its
//!   handler: two entries naming the same handler while differing in a field or an action still conflict.
//!   The reference let the later file win silently, which is the failure this refuses; see
//!   [`EventMap::load`] for how to opt into replacement where a deployment really is re-pointing a route.
//!
//! # What the reference did that is kept
//!
//! A field is copied only when its source holds a non-empty string, so a number or a `null` in the payload
//! is left where it is rather than stringified. The route's `action` overwrites whatever the payload
//! carried, because the type implies it and a payload cannot choose its own action. A route with no fields
//! leaves the payload alone. And a `None` payload still routes, carrying the handler and the action.
//!
//! # Example
//!
//! ```
//! use std::collections::BTreeMap;
//!
//! use canonical_json::Value;
//! use event_router::{EventMap, TextSource};
//!
//! fn main() -> Result<(), Box<dyn std::error::Error>> {
//!     // The mapping is data the deployment owns, read through a source seam.
//!     let document = TextSource::new(
//!         "routes",
//!         r#"{
//!           "routes": [
//!             {
//!               "type": "example.thing.created",
//!               "handler": "StorageEvent",
//!               "action": "join",
//!               "fields": {"objectId": {"source": "object_id", "required": true}}
//!             }
//!           ]
//!         }"#,
//!     );
//!     let map = EventMap::load(&[&document])?;
//!     assert_eq!(map.len(), 1);
//!
//!     let mut payload: BTreeMap<String, Value> = BTreeMap::new();
//!     payload.insert("object_id".to_owned(), Value::Text("obj-1".to_owned()));
//!
//!     let routed = map.route("example.thing.created", Some(&payload))?;
//!     assert_eq!(routed.handler, "StorageEvent");
//!     assert_eq!(routed.action.as_deref(), Some("join"));
//!     assert_eq!(routed.fields["objectId"], "obj-1");
//!
//!     // A type with no route is a refusal, not a payload that routes nowhere.
//!     let unmapped = map
//!         .route("example.thing.deleted", Some(&payload))
//!         .expect_err("no route for that type");
//!     assert_eq!(unmapped.code(), "unmapped_event_type");
//!
//!     // A required field the payload does not carry is refused, naming the source key it wanted.
//!     let empty: BTreeMap<String, Value> = BTreeMap::new();
//!     let missing = map
//!         .route("example.thing.created", Some(&empty))
//!         .expect_err("no object_id in the payload");
//!     assert_eq!(missing.code(), "missing_field");
//!     Ok(())
//! }
//! ```

#![deny(missing_docs)]

use std::collections::BTreeMap;
use std::fmt;

use canonical_json::Value;

pub mod source;

pub use source::{MapSource, SourceError, TextSource};

/// Where one target field comes from in the emitter's payload.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FieldRule {
    /// The key to read in the emitter's data.
    pub source: String,
    /// Whether a payload without this field is refused.
    ///
    /// The reference copied a field when it was there and said nothing when it was not, so every field was
    /// optional. A field a handler cannot work without is `required`, and its absence is a refusal rather
    /// than a handler receiving half a record.
    pub required: bool,
}

impl FieldRule {
    /// A field that is copied when present and skipped when not — the reference's behaviour.
    #[must_use]
    pub fn optional(source: impl Into<String>) -> Self {
        Self {
            source: source.into(),
            required: false,
        }
    }

    /// A field whose absence is a refusal.
    #[must_use]
    pub fn required(source: impl Into<String>) -> Self {
        Self {
            source: source.into(),
            required: true,
        }
    }
}

/// One translation: what this consumer calls the event, what it means, and where its fields live.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Route {
    /// The handler vocabulary this consumer already dispatches.
    pub handler: String,
    /// A literal the emitter's type implies — the reference's example is a creation event *being* a join.
    pub action: Option<String>,
    /// The consumer's field name to the rule that finds it.
    pub fields: BTreeMap<String, FieldRule>,
}

impl Route {
    /// A route with a handler and nothing else.
    #[must_use]
    pub fn new(handler: impl Into<String>) -> Self {
        Self {
            handler: handler.into(),
            action: None,
            fields: BTreeMap::new(),
        }
    }

    /// Set the action this route implies.
    #[must_use]
    pub fn with_action(mut self, action: impl Into<String>) -> Self {
        self.action = Some(action.into());
        self
    }

    /// Copy a field when the payload has it.
    #[must_use]
    pub fn with_field(mut self, target: impl Into<String>, source: impl Into<String>) -> Self {
        self.fields
            .insert(target.into(), FieldRule::optional(source));
        self
    }

    /// Refuse a payload that does not carry this field.
    #[must_use]
    pub fn with_required_field(
        mut self,
        target: impl Into<String>,
        source: impl Into<String>,
    ) -> Self {
        self.fields
            .insert(target.into(), FieldRule::required(source));
        self
    }

    /// The route as a JSON value, in the array form.
    #[must_use]
    pub fn to_value(&self, event_type: &str) -> Value {
        let mut fields = BTreeMap::new();
        for (target, rule) in &self.fields {
            if rule.required {
                fields.insert(
                    target.clone(),
                    Value::object([
                        ("source".to_owned(), Value::Text(rule.source.clone())),
                        ("required".to_owned(), Value::Bool(true)),
                    ]),
                );
            } else {
                fields.insert(target.clone(), Value::Text(rule.source.clone()));
            }
        }
        let mut map: BTreeMap<String, Value> = BTreeMap::new();
        map.insert("type".to_owned(), Value::Text(event_type.to_owned()));
        map.insert("handler".to_owned(), Value::Text(self.handler.clone()));
        if let Some(action) = &self.action {
            map.insert("action".to_owned(), Value::Text(action.clone()));
        }
        if !fields.is_empty() {
            map.insert("fields".to_owned(), Value::Object(fields));
        }
        Value::Object(map)
    }
}

/// What a route produced: the consumer's type, the implied action, and the fields it carried.
///
/// The reference rewrote the caller's map in place. Returning the overlay instead keeps the caller's payload
/// intact — so a decision to route can be made before anything is mutated — and [`Routed::apply`] is the
/// in-place version for a caller that wants the reference's shape.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Routed {
    /// The handler vocabulary the event is translated to.
    pub handler: String,
    /// The action the type implies.
    pub action: Option<String>,
    /// The fields carried, by the consumer's name.
    pub fields: BTreeMap<String, String>,
}

impl Routed {
    /// Write this translation into a payload, as the reference did.
    pub fn apply(&self, data: &mut BTreeMap<String, Value>) {
        for (target, value) in &self.fields {
            data.insert(target.clone(), Value::Text(value.clone()));
        }
        if let Some(action) = &self.action {
            data.insert("action".to_owned(), Value::Text(action.clone()));
        }
    }
}

/// Why an event could not be routed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// The event type was empty or whitespace-only.
    EmptyEventType,
    /// The event type was not spelled as it is in the table: it had surrounding whitespace.
    MalformedEventType {
        /// What arrived.
        found: String,
    },
    /// The table has no route for this type.
    Unmapped {
        /// What arrived.
        event_type: String,
    },
    /// A field the route marks required was absent, or was not a non-empty string.
    MissingField {
        /// The handler that needed it.
        handler: String,
        /// The target field.
        target: String,
        /// The key it should have come from.
        source: String,
    },
}

impl Refusal {
    /// A stable code for this refusal.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::EmptyEventType => "empty_event_type",
            Self::MalformedEventType { .. } => "malformed_event_type",
            Self::Unmapped { .. } => "unmapped_event_type",
            Self::MissingField { .. } => "missing_field",
        }
    }

    /// The event type this refusal is about, when it has one.
    #[must_use]
    pub fn event_type(&self) -> Option<&str> {
        match self {
            Self::MalformedEventType { found } => Some(found),
            Self::Unmapped { event_type } => Some(event_type),
            Self::EmptyEventType | Self::MissingField { .. } => None,
        }
    }
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyEventType => {
                f.write_str("the event type is empty: a CloudEvents type is a required attribute")
            }
            Self::MalformedEventType { found } => write!(
                f,
                "the event type {found:?} has surrounding whitespace, so it cannot be matched"
            ),
            Self::Unmapped { event_type } => {
                write!(f, "no route is configured for event type {event_type:?}")
            }
            Self::MissingField {
                handler,
                target,
                source,
            } => write!(
                f,
                "handler {handler:?} requires field {target:?}, and the payload has no non-empty \
                 string at {source:?}"
            ),
        }
    }
}

impl std::error::Error for Refusal {}

/// Why a mapping table could not be loaded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoadError {
    /// A source could not be read.
    Source {
        /// The source's name.
        name: String,
        /// What went wrong.
        problem: String,
    },
    /// The document was not JSON this crate can read.
    Unparseable {
        /// The source's name.
        name: String,
        /// What was wrong.
        problem: String,
    },
    /// The document was JSON of the wrong shape.
    Shape(&'static str),
    /// A route had no handler.
    NoHandler {
        /// The event type.
        event_type: String,
    },
    /// A route had an empty event type, or an empty field name.
    EmptyName {
        /// Which name.
        what: &'static str,
    },
    /// Two routes for one event type in one document.
    DuplicateRoute {
        /// The event type.
        event_type: String,
    },
    /// A second source defined an event type differently from the first.
    ConflictingRoute {
        /// The event type.
        event_type: String,
        /// The handler already loaded.
        kept: String,
        /// The handler this source offered.
        refused: String,
    },
}

impl LoadError {
    /// A stable code for this refusal.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::Source { .. } => "source_unreadable",
            Self::Unparseable { .. } => "unparseable_mapping",
            Self::Shape(_) => "mapping_shape",
            Self::NoHandler { .. } => "no_handler",
            Self::EmptyName { .. } => "empty_name",
            Self::DuplicateRoute { .. } => "duplicate_route",
            Self::ConflictingRoute { .. } => "conflicting_route",
        }
    }
}

impl fmt::Display for LoadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Source { name, problem } => {
                write!(f, "mapping source {name:?} could not be read: {problem}")
            }
            Self::Unparseable { name, problem } => {
                write!(f, "mapping source {name:?} is not readable JSON: {problem}")
            }
            Self::Shape(problem) => f.write_str(problem),
            Self::NoHandler { event_type } => {
                write!(f, "event type {event_type:?} has no handler")
            }
            Self::EmptyName { what } => write!(f, "a route has an empty {what}"),
            Self::DuplicateRoute { event_type } => {
                write!(f, "event type {event_type:?} is defined twice")
            }
            Self::ConflictingRoute {
                event_type,
                kept,
                refused,
            } => write!(
                f,
                "event type {event_type:?} is already routed to {kept:?}; a later source routes it to \
                 {refused:?}"
            ),
        }
    }
}

impl std::error::Error for LoadError {}

/// The registry: event types to routes, loaded from data.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EventMap {
    routes: BTreeMap<String, Route>,
}

impl EventMap {
    /// An empty table. Every lookup against it refuses.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Read one mapping document.
    ///
    /// `name` appears in any error, so a caller with several sources can say which one failed.
    ///
    /// # Errors
    ///
    /// [`LoadError::Unparseable`], [`LoadError::Shape`], [`LoadError::NoHandler`],
    /// [`LoadError::EmptyName`], or [`LoadError::DuplicateRoute`].
    pub fn from_json(name: &str, text: &str) -> Result<Self, LoadError> {
        let value = canonical_json::from_json(text).map_err(|error| LoadError::Unparseable {
            name: name.to_owned(),
            problem: error.to_string(),
        })?;
        let Value::Object(map) = value else {
            return Err(LoadError::Shape("a mapping document is a JSON object"));
        };

        let entries = match map.get("routes") {
            Some(Value::Array(entries)) => entries
                .iter()
                .map(Self::entry_from_array)
                .collect::<Result<Vec<_>, LoadError>>()?,
            _ => map
                .iter()
                .map(|(event_type, route)| Self::entry_from_object(event_type, route))
                .collect::<Result<Vec<_>, LoadError>>()?,
        };

        let mut table = Self::new();
        for (event_type, route) in entries {
            if table.routes.contains_key(&event_type) {
                return Err(LoadError::DuplicateRoute { event_type });
            }
            table.routes.insert(event_type, route);
        }
        Ok(table)
    }

    /// Compose a table from sources, in order.
    ///
    /// A source that is not present (`Ok(None)`) contributes nothing and is not an error: a deployment that
    /// has not customised its map still runs, with whatever the earlier sources supplied. Two sources that
    /// define one type identically are not a conflict; two that disagree are
    /// [`LoadError::ConflictingRoute`].
    ///
    /// Replacement is deliberate when a deployment re-points a route: [`EventMap::replace`] does one type,
    /// after the load, so re-pointing is a line somebody wrote rather than an accident of file order.
    ///
    /// # Errors
    ///
    /// Any [`LoadError`] from a source or a document, or [`LoadError::ConflictingRoute`].
    pub fn load(sources: &[&dyn MapSource]) -> Result<Self, LoadError> {
        let mut table = Self::new();
        for source in sources {
            let Some(text) = source.read().map_err(|error| LoadError::Source {
                name: source.name().to_owned(),
                problem: error.message().to_owned(),
            })?
            else {
                continue;
            };
            let next = Self::from_json(source.name(), &text)?;
            for (event_type, route) in next.routes {
                match table.routes.get(&event_type) {
                    None => {
                        table.routes.insert(event_type, route);
                    }
                    Some(existing) if *existing == route => {}
                    Some(existing) => {
                        return Err(LoadError::ConflictingRoute {
                            event_type,
                            kept: existing.handler.clone(),
                            refused: route.handler,
                        });
                    }
                }
            }
        }
        Ok(table)
    }

    /// Translate an event type and payload.
    ///
    /// # Errors
    ///
    /// [`Refusal::EmptyEventType`], [`Refusal::MalformedEventType`], [`Refusal::Unmapped`], or
    /// [`Refusal::MissingField`].
    pub fn route(
        &self,
        event_type: &str,
        data: Option<&BTreeMap<String, Value>>,
    ) -> Result<Routed, Refusal> {
        if event_type.trim().is_empty() {
            return Err(Refusal::EmptyEventType);
        }
        if event_type != event_type.trim() {
            return Err(Refusal::MalformedEventType {
                found: event_type.to_owned(),
            });
        }
        let route = self
            .routes
            .get(event_type)
            .ok_or_else(|| Refusal::Unmapped {
                event_type: event_type.to_owned(),
            })?;

        let mut fields = BTreeMap::new();
        for (target, rule) in &route.fields {
            // Only a non-empty string is carried: the reference left a number, a bool or a null where it
            // was rather than stringifying it, and a strength of the type here is that it cannot pretend
            // otherwise.
            let value =
                data.and_then(|data| data.get(&rule.source))
                    .and_then(|value| match value {
                        Value::Text(text) if !text.is_empty() => Some(text.clone()),
                        _ => None,
                    });
            match value {
                Some(value) => {
                    fields.insert(target.clone(), value);
                }
                None if rule.required => {
                    return Err(Refusal::MissingField {
                        handler: route.handler.clone(),
                        target: target.clone(),
                        source: rule.source.clone(),
                    });
                }
                None => {}
            }
        }

        Ok(Routed {
            handler: route.handler.clone(),
            action: route.action.clone(),
            fields,
        })
    }

    /// Translate and write the result into the payload, as the reference did.
    ///
    /// # Errors
    ///
    /// As [`EventMap::route`]. Nothing is written when it refuses.
    pub fn route_into(
        &self,
        event_type: &str,
        data: &mut BTreeMap<String, Value>,
    ) -> Result<Routed, Refusal> {
        let routed = self.route(event_type, Some(data))?;
        routed.apply(data);
        Ok(routed)
    }

    /// The route for one event type.
    #[must_use]
    pub fn get(&self, event_type: &str) -> Option<&Route> {
        self.routes.get(event_type)
    }

    /// Whether the table has a route for this type.
    #[must_use]
    pub fn contains(&self, event_type: &str) -> bool {
        self.routes.contains_key(event_type)
    }

    /// How many routes the table holds.
    #[must_use]
    pub fn len(&self) -> usize {
        self.routes.len()
    }

    /// Whether the table is empty.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.routes.is_empty()
    }

    /// The event types in the table, in order.
    pub fn types(&self) -> impl Iterator<Item = &str> {
        self.routes.keys().map(String::as_str)
    }

    /// Add or replace one route, the deliberate form of what [`EventMap::load`] refuses.
    ///
    /// Returns the route that was replaced, if there was one.
    pub fn replace(&mut self, event_type: impl Into<String>, route: Route) -> Option<Route> {
        self.routes.insert(event_type.into(), route)
    }

    /// The whole table as the array form of a mapping document, in canonical bytes.
    ///
    /// # Errors
    ///
    /// [`LoadError::Shape`] when the table cannot be canonicalised — the canonical rule refuses a float or a
    /// non-ASCII key, and a table this crate built cannot hold either, so this is the type saying what it
    /// knows rather than a path a caller is expected to hit.
    pub fn to_json(&self) -> Result<String, LoadError> {
        let entries = self
            .routes
            .iter()
            .map(|(event_type, route)| route.to_value(event_type))
            .collect();
        let document = Value::object([("routes".to_owned(), Value::Array(entries))]);
        canonical_json::canonical_string(&document)
            .map_err(|_| LoadError::Shape("the table cannot be canonicalised"))
    }

    fn entry_from_array(entry: &Value) -> Result<(String, Route), LoadError> {
        let Value::Object(map) = entry else {
            return Err(LoadError::Shape("a route entry is a JSON object"));
        };
        let event_type = match map.get("type") {
            Some(Value::Text(text)) => text.clone(),
            Some(_) => return Err(LoadError::Shape("a route entry's type is a string")),
            None => return Err(LoadError::Shape("a route entry needs a type")),
        };
        Self::route_from_map(&event_type, map)
    }

    fn entry_from_object(event_type: &str, value: &Value) -> Result<(String, Route), LoadError> {
        let Value::Object(map) = value else {
            return Err(LoadError::Shape("a route is a JSON object"));
        };
        Self::route_from_map(event_type, map)
    }

    fn route_from_map(
        event_type: &str,
        map: &BTreeMap<String, Value>,
    ) -> Result<(String, Route), LoadError> {
        if event_type.trim().is_empty() {
            return Err(LoadError::EmptyName { what: "event type" });
        }
        if event_type != event_type.trim() {
            return Err(LoadError::EmptyName {
                what: "event type (it has surrounding whitespace)",
            });
        }
        let handler = match map.get("handler") {
            Some(Value::Text(text)) if !text.trim().is_empty() => text.clone(),
            Some(Value::Text(_)) | None => {
                return Err(LoadError::NoHandler {
                    event_type: event_type.to_owned(),
                });
            }
            Some(_) => {
                return Err(LoadError::Shape("a route's handler is a string"));
            }
        };
        let action = match map.get("action") {
            None => None,
            Some(Value::Text(text)) if text.is_empty() => None,
            Some(Value::Text(text)) => Some(text.clone()),
            Some(_) => return Err(LoadError::Shape("a route's action is a string")),
        };

        let mut fields: BTreeMap<String, FieldRule> = BTreeMap::new();
        match map.get("fields") {
            None => {}
            Some(Value::Object(rules)) => {
                for (target, rule) in rules {
                    if target.trim().is_empty() {
                        return Err(LoadError::EmptyName { what: "field name" });
                    }
                    let parsed = match rule {
                        Value::Text(source) => FieldRule::optional(source.clone()),
                        Value::Object(rule) => {
                            let source = match rule.get("source") {
                                Some(Value::Text(text)) if !text.trim().is_empty() => text.clone(),
                                _ => {
                                    return Err(LoadError::Shape(
                                        "a field rule needs a non-empty source",
                                    ));
                                }
                            };
                            let required = match rule.get("required") {
                                None => false,
                                Some(Value::Bool(flag)) => *flag,
                                Some(_) => {
                                    return Err(LoadError::Shape(
                                        "a field rule's required flag is a boolean",
                                    ));
                                }
                            };
                            FieldRule { source, required }
                        }
                        _ => {
                            return Err(LoadError::Shape("a field rule is a string or an object"));
                        }
                    };
                    if parsed.source.trim().is_empty() {
                        return Err(LoadError::EmptyName {
                            what: "field source",
                        });
                    }
                    fields.insert(target.clone(), parsed);
                }
            }
            Some(_) => return Err(LoadError::Shape("a route's fields are a JSON object")),
        }

        Ok((
            event_type.to_owned(),
            Route {
                handler,
                action,
                fields,
            },
        ))
    }
}
