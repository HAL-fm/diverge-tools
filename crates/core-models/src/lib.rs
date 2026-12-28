//! `core-models` -- the records of a state-event node, and the routing of one state event to the
//! handlers registered for its key.
//!
//! A composite key names a thing (a domain, a resource type and an optional instance) and is parsed
//! from the text a state event carries. A node is the record a state event holds: an identity, an
//! actor, a specification, a status and an optional signature, with a canonical form a signature can
//! cover. A state diff classifies one change as created, updated, deleted or nothing. A registry
//! answers which handlers match a key and which lifecycle hook each one receives.
//!
//! The crate owns the records and the **routing decision**. It does not own the handlers: they are
//! the caller's code, and a handler's effects are the caller's to perform. What comes back is a
//! plan -- the handler, the hook, the key and the diff -- that the caller runs, and a result shape
//! that matches the reference's `DispatchResult` for both the quiet and the failing case.
//!
//! ```
//! use core_models::{CompositeKey, Event, Hook, Map, Node, Profile, Registry, Value};
//!
//! # fn main() -> Result<(), core_models::Error> {
//! let profile = Profile::neutral();
//!
//! let key = CompositeKey::parse("k8s:deployment:prod")?;
//! assert_eq!(key.to_state_key("::"), "k8s::deployment::prod");
//! assert!(key.matches("k8s:deployment:*"));
//!
//! let mut content = Map::new();
//! content.insert("id", Value::text("urn:diverge:core.state:record:app.prod"));
//! content.insert("attributedTo", Value::text("@ops:hub.example"));
//!
//! let event = Event::new("$e1", "diverge.node", "!room:hub.example", "@ops:hub.example")
//!     .with_state_key("k8s:deployment:prod")
//!     .with_content(content);
//!
//! let mut registry = Registry::new();
//! registry.register("k8s:*", "DeploymentHandler", 10);
//! let routing = registry.plan(&event, &profile);
//! assert_eq!(routing.steps().len(), 1);
//! assert_eq!(routing.steps().first().map(|step| step.hook()), Some(Hook::Create));
//!
//! // The record, and the bytes a signature covers.
//! let node = Node::new(
//!     "urn:diverge:core.state:record:app.prod",
//!     "@ops:hub.example",
//!     &profile,
//! )?;
//! assert!(node.canonical_json().starts_with("{\"@context\":"));
//! # Ok(())
//! # }
//! ```
//!
//! # The seams
//!
//! Nothing here reads a clock, a file, a socket, an environment variable or a global. What a caller
//! supplies instead:
//!
//! - **The clock.** `published` and a signature's `timestamp` default to *the clock* in the
//!   reference (`published`, models.py L217-220; `SignatureModel.timestamp`, L131-134;
//!   `datetime.now(timezone.utc)` in both), so two constructions of the same record render
//!   different bytes. Here they are the caller's text, absent unless the caller sets them (gotcha
//!   9). A timestamp is never parsed, converted or normalised, because doing so would need a
//!   date-time dependency and would make the bytes depend on a parser.
//! - **Handler execution.** The caller runs the steps; [`Routing::result`] is the answer when every
//!   step completes, [`Routing::fail_at`] when one fails (gotcha 12).
//! - **Handler validation.** [`Validity`] answers whether a handler wants the event. It is a
//!   decision, not an effect, so the plan asks it before naming the handler.
//! - **Storage and transport.** An event, a node and a registry arrive as values.
//!
//! # The canonical form is not the shared signed-bytes rule
//!
//! [`Node::canonical_json`] implements the reference's own rule (`canonical_dict_for_signing` and
//! `canonical_json`, models.py L333-342, with `_normalize_for_canonical`, L345-353): names sorted,
//! compact separators, UTF-8 as it is, the signature removed, an absent model field left out. It
//! **keeps floats, keeps non-ASCII names, keeps the offset a timestamp was written with, and keeps
//! fields the record does not declare**. The workspace's `canonical-json` crate implements a
//! different rule that refuses floats and non-ASCII names, normalises timestamps to UTC and removes
//! the paths it is told about. The two overlap in sorting names and in separating tokens with `,`
//! and `:`, and nowhere else: bytes from one are not verifiable by the other (gotcha 8). This crate
//! does not depend on `canonical-json`, and no caller should sign these bytes as if they were that
//! rule's.
//!
//! # The deployment vocabulary arrives as a profile
//!
//! The names in the reference that belong to one operator are all here: the prefixes an identity and
//! an actor may carry, the urn root, the locator scheme and state type, the event type, the JSON-LD
//! context and the signature type. All of them are fields of [`Profile`], which defaults to neutral
//! `diverge:<role>:<id>` forms (gotcha 13). No operator's name is compiled into this crate.
//!
//! # The gotchas, and what each answer is
//!
//! 1. **Trailing key parts join with `-`** (`from_str`, models.py L85-91), so `a::b::c::d` and
//!    `a::b::c-d` are one key. Kept, because it is what the reference does, and *reported*:
//!    [`CompositeKey::parse_with_parts`] returns the parts as a list so a caller can see the
//!    collapse, and the collision is pinned by a test. Keeping the parts as a list *instead of*
//!    joining would break the reference's parsing, which is the crate's RED case.
//! 2. **The delimiter is chosen by the whole string**: one `::` anywhere and the string is split on
//!    `::` only, so `a::b:c` has the resource type `b:c` (models.py L74-77). Kept.
//! 3. **A key matches twice**, once with its instance and once as `domain:resource_type`
//!    (models.py L109-111), so the pattern `k8s:deployment` matches the key
//!    `k8s:deployment:prod-api`. Kept: it is how a two-part registration catches every instance of a
//!    resource type.
//! 4. **The registry was a class attribute** shared by the whole process (factory.py L86). Replaced
//!    by a [`Registry`] value the caller owns; the ordering rules (priority descending, ties in
//!    registration order, duplicates kept) are kept exactly.
//! 5. **The identity and actor checks are prefix checks, not shape checks** (models.py L240-250 and
//!    L252-260): an identity prefix on its own is accepted, and so is a bare `@`. Kept, and the
//!    refusal says "must start with" rather than pretending a shape was validated.
//! 6. **The two locator builders disagree about `!`**: one strips it (L262-267) and one adds it
//!    (L287-296). Kept, with names that say which is which: [`Node::build_locator_legacy`] strips,
//!    [`Node::build_locator`] adds.
//! 7. **An end anchor tolerates one trailing newline**, because Python's `$` matches before it
//!    (L310, L327). Kept, deliberately, in [`Node::parse_record_urn`] and [`Node::parse_locator`].
//! 8. **The canonical form is not the shared signed-bytes rule.** Documented above, not claimed.
//! 9. **No clock.** See the seams.
//! 10. **`true` and `1` are not a change** in the reference (models.py L404), because Python
//!     compares a boolean and a number by numeric value. Not kept: [`Value`] compares by type, so a
//!     boolean equals only a boolean and `true != 1`, while numeric forms such as `1 == 1.0` still
//!     compare equal. The reference's answer is pinned beside the port's in the test.
//! 11. **A handler is recorded even when it received no hook** (factory.py L196), because the
//!     reference appends the name outside the lifecycle branches. Kept: [`Routing::recorded`] is
//!     every handler that matched and was not skipped, and a test pins the create-with-unparsable-
//!     content case.
//! 12. **Handlers are effects.** Not run here; the plan is returned.
//! 13. **The vocabulary is data.** See the profile.
//!
//! # Determinism
//!
//! Nothing a caller can observe depends on a hash order, a clock, or a rendered string used as a
//! tie-break. Object names sort at render time in code point order; a handler's place comes from its
//! priority and, within one priority, its registration order; added and removed names keep the order
//! the caller's content carries, which is the reference's measured behaviour, and are the only
//! unsorted lists in the crate.

pub mod diff;
pub mod error;
pub mod event;
pub mod key;
pub mod node;
pub mod pattern;
pub mod profile;
pub mod routing;
pub mod value;

pub use diff::StateTransitionDiff;
pub use error::{Code, Error};
pub use event::Event;
pub use key::{CompositeKey, Instance};
pub use node::{Context, Node, NodeType, SIGNATURE_FIELD, SPEC_FIELD, Signature, Spec};
pub use profile::Profile;
pub use routing::{AcceptAll, DispatchResult, Entry, Hook, Registry, Routing, Step, Validity};
pub use value::{Map, Value};
