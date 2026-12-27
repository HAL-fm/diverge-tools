//! The registry and the routing decision: which handlers match a key, and which lifecycle hook
//! each one receives.
//!
//! The reference calls each handler inside `dispatch` (factory.py L144-214). A handler there is
//! arbitrary code with arbitrary effects, and this crate does not run caller code: it answers the
//! *decision* and hands back a plan (gotcha 12). The caller executes the plan, reports which handler
//! failed if one did, and reads the result this crate would have returned.

use crate::diff::StateTransitionDiff;
use crate::error::{Code, Error};
use crate::event::Event;
use crate::key::CompositeKey;
use crate::node::Node;
use crate::profile::Profile;

/// Which lifecycle hook a handler receives.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Hook {
    /// The content appeared: `on_create` (factory.py L181-183).
    Create,
    /// The content changed: `on_update` (L192-194).
    Update,
    /// The content went away: `on_delete` (L184-191).
    Delete,
}

/// One handler, and the hook it receives.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Step {
    handler: String,
    hook: Hook,
}

impl Step {
    /// The handler's name.
    #[must_use]
    pub fn handler(&self) -> &str {
        &self.handler
    }

    /// The hook it receives.
    #[must_use]
    pub fn hook(&self) -> Hook {
        self.hook
    }
}

/// One registration: a pattern, a handler name and a priority.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pattern: String,
    handler: String,
    priority: i32,
}

impl Entry {
    /// The pattern this handler registered for.
    #[must_use]
    pub fn pattern(&self) -> &str {
        &self.pattern
    }

    /// The handler's name.
    #[must_use]
    pub fn handler(&self) -> &str {
        &self.handler
    }

    /// The priority, higher first.
    #[must_use]
    pub fn priority(&self) -> i32 {
        self.priority
    }
}

/// Deciding whether a handler wants the event, without running it.
///
/// The reference's `BaseStateHandler.validate` (factory.py L52-57) is caller code that answers a
/// boolean, and `dispatch` skips a handler whose answer is false (L176-178). The answer is a
/// decision, so it is asked here; the handler itself is not constructed and not called.
pub trait Validity {
    /// Whether this handler accepts the event.
    fn validate(&self, handler: &str, event: &Event) -> bool;
}

/// Every handler accepts every event, which is the reference's base-class answer.
#[derive(Debug, Clone, Copy, Default)]
pub struct AcceptAll;

impl Validity for AcceptAll {
    fn validate(&self, _handler: &str, _event: &Event) -> bool {
        true
    }
}

/// The handlers a caller has registered, and the order they resolve in.
///
/// The reference keeps its registry in a class attribute (`_registry`, factory.py L86) that every
/// caller in the process shares. This crate has no global mutable state, so the registry is a value
/// the caller builds and passes in. The *rules* are kept exactly:
///
/// - ordered by priority, higher first (`register`, factory.py L103-106);
/// - a tie keeps registration order, because the reference's sort is stable;
/// - a duplicate registration is not deduplicated, so one handler registered twice matches twice
///   (gotcha 4).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Registry {
    entries: Vec<Entry>,
}

impl Registry {
    /// An empty registry.
    #[must_use]
    pub fn new() -> Self {
        Self {
            entries: Vec::new(),
        }
    }

    /// Register a handler for a pattern (`register`, factory.py L88-106).
    ///
    /// The sort is by priority descending and is stable, so within one priority the registration
    /// order is what a caller gets, and re-registering the same handler appends a second entry.
    pub fn register(&mut self, pattern: &str, handler: &str, priority: i32) {
        self.entries.push(Entry {
            pattern: pattern.to_string(),
            handler: handler.to_string(),
            priority,
        });
        self.entries
            .sort_by_key(|entry| std::cmp::Reverse(entry.priority));
    }

    /// Every registration, in resolution order.
    #[must_use]
    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    /// The handlers matching a key, in resolution order (`get_handlers`, factory.py L108-115).
    #[must_use]
    pub fn handlers(&self, key: &CompositeKey) -> Vec<String> {
        self.entries
            .iter()
            .filter(|entry| key.matches(&entry.pattern))
            .map(|entry| entry.handler.clone())
            .collect()
    }

    /// The routing decision for an event, with every handler accepting it.
    #[must_use]
    pub fn plan(&self, event: &Event, profile: &Profile) -> Routing {
        self.plan_with(event, profile, &AcceptAll)
    }

    /// The routing decision for an event (`dispatch`, factory.py L144-214), without running any
    /// handler.
    ///
    /// In order, as the reference does it:
    ///
    /// 1. An event of another type is not routed at all: success, no handlers, an empty diff.
    /// 2. An unparsable or missing state key is a failure naming the key.
    /// 3. The diff is computed before the node is read (L166-167), so a handler's decision is made
    ///    against the diff even when the node does not parse.
    /// 4. A handler whose [`Validity`] says no is skipped and is not recorded.
    /// 5. A created or updated event calls its hook only when the content parses as a node; a
    ///    deleted event always gets `on_delete`, with the previous node when that parses and with
    ///    nothing when it does not.
    /// 6. A handler that gets no hook at all is still recorded as executed (gotcha 11).
    #[must_use]
    pub fn plan_with(&self, event: &Event, profile: &Profile, validity: &dyn Validity) -> Routing {
        if !event.is_node_event(profile) {
            return Routing::not_routed(event);
        }
        let Some(key) = event.composite_key() else {
            let shown = event.state_key.as_deref().map_or("None", |key| key);
            return Routing::failed(
                event,
                Error::new(
                    Code::UnparsableStateKey,
                    format!("Cannot parse composite key from state_key '{shown}'"),
                ),
            );
        };

        let diff = event.diff();
        let node = event.node(profile);
        let previous_node = event.previous_node(profile);

        let mut steps = Vec::new();
        let mut skipped = Vec::new();
        let mut recorded = Vec::new();
        for entry in &self.entries {
            if !key.matches(&entry.pattern) {
                continue;
            }
            if !validity.validate(&entry.handler, event) {
                skipped.push(entry.handler.clone());
                continue;
            }
            let hook = if diff.is_created {
                node.as_ref().map(|_| Hook::Create)
            } else if diff.is_deleted {
                Some(Hook::Delete)
            } else if diff.is_updated {
                node.as_ref().map(|_| Hook::Update)
            } else {
                None
            };
            if let Some(hook) = hook {
                steps.push(Step {
                    handler: entry.handler.clone(),
                    hook,
                });
            }
            recorded.push(entry.handler.clone());
        }

        Routing {
            event_id: event.event_id.clone(),
            key: Some(key),
            diff,
            node,
            previous_node,
            steps,
            skipped,
            recorded,
            error: None,
        }
    }
}

/// What the dispatcher would do with one event, and what it would report.
#[derive(Debug, Clone, PartialEq)]
pub struct Routing {
    event_id: String,
    key: Option<CompositeKey>,
    diff: StateTransitionDiff,
    node: Option<Node>,
    previous_node: Option<Node>,
    steps: Vec<Step>,
    skipped: Vec<String>,
    recorded: Vec<String>,
    error: Option<Error>,
}

impl Routing {
    fn not_routed(event: &Event) -> Self {
        Self {
            event_id: event.event_id.clone(),
            key: None,
            diff: StateTransitionDiff::none(),
            node: None,
            previous_node: None,
            steps: Vec::new(),
            skipped: Vec::new(),
            recorded: Vec::new(),
            error: None,
        }
    }

    fn failed(event: &Event, error: Error) -> Self {
        Self {
            event_id: event.event_id.clone(),
            key: None,
            diff: StateTransitionDiff::none(),
            node: None,
            previous_node: None,
            steps: Vec::new(),
            skipped: Vec::new(),
            recorded: Vec::new(),
            error: Some(error),
        }
    }

    /// The event this decision is about.
    #[must_use]
    pub fn event_id(&self) -> &str {
        &self.event_id
    }

    /// The parsed key, when the event was routed.
    #[must_use]
    pub fn key(&self) -> Option<&CompositeKey> {
        self.key.as_ref()
    }

    /// The diff the decision was made against.
    #[must_use]
    pub fn diff(&self) -> &StateTransitionDiff {
        &self.diff
    }

    /// The node the content parses to, when it parses.
    #[must_use]
    pub fn node(&self) -> Option<&Node> {
        self.node.as_ref()
    }

    /// The previous node, when the previous content parses.
    #[must_use]
    pub fn previous_node(&self) -> Option<&Node> {
        self.previous_node.as_ref()
    }

    /// The handlers to run and the hook each one receives, in order.
    #[must_use]
    pub fn steps(&self) -> &[Step] {
        &self.steps
    }

    /// The handlers that matched and refused the event.
    #[must_use]
    pub fn skipped(&self) -> &[String] {
        &self.skipped
    }

    /// The handlers the reference would have recorded as executed, in order: every handler that
    /// matched and was not skipped, whether or not it received a hook (gotcha 11).
    #[must_use]
    pub fn recorded(&self) -> &[String] {
        &self.recorded
    }

    /// Why routing did not happen at all, when it did not.
    #[must_use]
    pub fn error(&self) -> Option<&Error> {
        self.error.as_ref()
    }

    /// The result of running the whole plan without a handler failing.
    #[must_use]
    pub fn result(&self) -> DispatchResult {
        DispatchResult {
            event_id: self.event_id.clone(),
            key: self.key.clone(),
            diff: self.diff.clone(),
            executed: self.recorded.clone(),
            success: self.error.is_none(),
            error: self.error.clone(),
        }
    }

    /// The result of running the plan where one handler failed.
    ///
    /// The reference appends a handler's name *after* its hook returns (factory.py L196), so a
    /// failing handler is not in the list: only the ones that already completed are. A name this
    /// plan never recorded cannot have failed, and every recorded name is then reported.
    #[must_use]
    pub fn fail_at(&self, handler: &str, error: Error) -> DispatchResult {
        let executed = match self.recorded.iter().position(|name| name == handler) {
            Some(position) => self.recorded.iter().take(position).cloned().collect(),
            None => self.recorded.clone(),
        };
        DispatchResult {
            event_id: self.event_id.clone(),
            key: self.key.clone(),
            diff: self.diff.clone(),
            executed,
            success: false,
            error: Some(error),
        }
    }
}

/// What dispatching one event answers (`DispatchResult`, factory.py L19-43).
#[derive(Debug, Clone, PartialEq)]
pub struct DispatchResult {
    event_id: String,
    key: Option<CompositeKey>,
    diff: StateTransitionDiff,
    executed: Vec<String>,
    success: bool,
    error: Option<Error>,
}

impl DispatchResult {
    /// The event's identifier.
    #[must_use]
    pub fn event_id(&self) -> &str {
        &self.event_id
    }

    /// The parsed key, when one was parsed.
    #[must_use]
    pub fn key(&self) -> Option<&CompositeKey> {
        self.key.as_ref()
    }

    /// The diff the handlers acted on.
    #[must_use]
    pub fn diff(&self) -> &StateTransitionDiff {
        &self.diff
    }

    /// The handlers that completed, in order.
    #[must_use]
    pub fn executed(&self) -> &[String] {
        &self.executed
    }

    /// Whether dispatch completed.
    #[must_use]
    pub fn is_success(&self) -> bool {
        self.success
    }

    /// Why it did not.
    #[must_use]
    pub fn error(&self) -> Option<&Error> {
        self.error.as_ref()
    }
}
