//! The state event the dispatcher reads, and the questions the routing decision asks of it.

use crate::diff::StateTransitionDiff;
use crate::key::CompositeKey;
use crate::node::Node;
use crate::profile::Profile;
use crate::value::Map;

/// A state event, as a caller hands it over.
///
/// The event model (models.py L422-473). The fields here are the caller's: this crate never reads an
/// event from anywhere, and `origin_ts` is a number the caller supplies that no rule in this crate
/// looks at, which is why there is no clock to inject.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Event {
    /// The event's identifier.
    pub event_id: String,
    /// The event's type. Only the profile's own type is routed (gotcha 13).
    pub event_type: String,
    /// The state key, when this is a state event.
    pub state_key: Option<String>,
    /// The room the event belongs to.
    pub room_id: String,
    /// Who sent it.
    pub sender: String,
    /// The origin's timestamp in milliseconds, if the caller has one. Never read here.
    pub origin_ts: Option<i64>,
    /// The content, in the order the caller's decoder produced it.
    pub content: Map,
    /// The previous content, when the caller has one.
    pub prev_content: Option<Map>,
    /// Whatever the caller's transport attaches that is not signed. Never read here.
    pub unsigned: Option<Map>,
}

impl Event {
    /// Build an event with empty content and no state key.
    pub fn new(event_id: &str, event_type: &str, room_id: &str, sender: &str) -> Self {
        Self {
            event_id: event_id.to_string(),
            event_type: event_type.to_string(),
            room_id: room_id.to_string(),
            sender: sender.to_string(),
            state_key: None,
            origin_ts: None,
            content: Map::new(),
            prev_content: None,
            unsigned: None,
        }
    }

    /// Set the state key.
    #[must_use]
    pub fn with_state_key(mut self, state_key: &str) -> Self {
        self.state_key = Some(state_key.to_string());
        self
    }

    /// Set the content.
    #[must_use]
    pub fn with_content(mut self, content: Map) -> Self {
        self.content = content;
        self
    }

    /// Set the previous content.
    #[must_use]
    pub fn with_previous_content(mut self, content: Map) -> Self {
        self.prev_content = Some(content);
        self
    }

    /// Whether this event carries a state key, and so is a state event.
    #[must_use]
    pub fn is_state_event(&self) -> bool {
        self.state_key.is_some()
    }

    /// Whether this event is the profile's node type (the node-type check, models.py L449-451).
    #[must_use]
    pub fn is_node_event(&self, profile: &Profile) -> bool {
        self.event_type == profile.event_type
    }

    /// The parsed key, or nothing when the state key is absent or unparsable.
    ///
    /// The reference's `get_composite_key` (models.py L453-460) swallows the parse failure, so the
    /// dispatcher can answer with *why* it could not route without carrying the parse error. A
    /// caller that wants the reason asks [`Event::try_composite_key`].
    #[must_use]
    pub fn composite_key(&self) -> Option<CompositeKey> {
        self.try_composite_key().ok()
    }

    /// The parsed key, or the reason it could not be parsed.
    pub fn try_composite_key(&self) -> Result<CompositeKey, crate::error::Error> {
        match &self.state_key {
            Some(key) => CompositeKey::parse(key),
            None => Err(crate::error::Error::new(
                crate::error::Code::EmptyKey,
                "Composite key string cannot be empty",
            )),
        }
    }

    /// The transition from the previous content to the content.
    #[must_use]
    pub fn diff(&self) -> StateTransitionDiff {
        StateTransitionDiff::compute(self.prev_content.as_ref(), Some(&self.content))
    }

    /// The content read as a node, or nothing when it does not parse (`to_infra_node`, models.py
    /// L462-469).
    #[must_use]
    pub fn node(&self, profile: &Profile) -> Option<Node> {
        Node::from_value(&crate::value::Value::Object(self.content.clone()), profile).ok()
    }

    /// The previous content read as a node, or nothing when it does not parse.
    #[must_use]
    pub fn previous_node(&self, profile: &Profile) -> Option<Node> {
        let previous = self.prev_content.as_ref()?;
        Node::from_value(&crate::value::Value::Object(previous.clone()), profile).ok()
    }
}
