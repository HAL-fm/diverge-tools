# core-models

The records of a state-event node, and the routing of one state event to the handlers registered for
its key. A composite key names a thing (a domain, a resource type and an optional instance) and is
parsed from the text an event carries. A node is the record an event holds: an identity, an actor, a
specification, a status and an optional signature, with a canonical form a signature can cover. A
diff classifies one change as created, updated, deleted or nothing. A registry answers which handlers
match a key and which lifecycle hook each one receives. The crate owns the records and the routing
decision, not the handlers: what comes back is a plan the caller runs.

## Inputs and outputs

- `CompositeKey::parse(&str) -> Result<CompositeKey, Error>` reads `domain:resource:instance` or the
  double-colon form; `parse_with_parts` also returns the parts as a list, which is how the collapse
  of trailing parts into one hyphenated segment becomes visible. `matches(&str) -> bool` applies a
  shell-style pattern, and `to_state_key(delimiter)` / `to_colon_key()` write the key back.
- `Event::new(event_id, event_type, room_id, sender)` with `with_state_key`, `with_content(Map)` and
  `with_previous_content`. `diff()` returns a `StateTransitionDiff`; `node(&Profile)` and
  `previous_node(&Profile)` parse the content when it parses.
- `StateTransitionDiff::compute(Option<&Map>, Option<&Map>) -> StateTransitionDiff` carries
  `is_created`, `is_updated`, `is_deleted`, `added_keys`, `modified_keys`, `removed_keys`,
  `spec_changed` and `signature_changed`.
- `Node::new(id, attributed_to, &Profile) -> Result<Node, Error>` validates on the way in;
  `canonical_json() -> String` is the bytes a signature covers, and `to_value()` is the same record
  as a `Value`.
- `Registry::new()`, `register(pattern, handler, priority)`, and `plan(&Event, &Profile) -> Routing`.
  `plan_with` takes a `Validity` as well. `Routing` answers `steps()` (each `Step` has `handler()`
  and `hook()`), `skipped()`, `recorded()`, `key()`, `diff()`, `node()`, `previous_node()` and
  `error()`, and turns into a `DispatchResult` through `result()` or `fail_at(handler, error)`.
- `Profile::neutral()` supplies the deployment vocabulary: identity and actor prefixes, the urn root,
  the locator scheme and state type, the event type, the JSON-LD context and the signature type.

## Refusal codes

`Error::code()` returns a `Code`, and `Code::as_str()` is the stable string. The message beside it is
the reference's wording and is not a contract.

| code | means |
|---|---|
| `key-empty` | The key string was empty or absent. |
| `key-format` | The key string carries neither `:` nor `::`. |
| `key-parts` | The key string was only delimiters. |
| `key-segment` | A domain, resource type or instance was blank, or a domain or resource type was not text. |
| `identity` | The node identity does not start with an accepted prefix. |
| `actor` | The actor does not start with an accepted prefix. |
| `urn-empty` | A state urn was asked for with no kind or no name part. |
| `urn-part` | A state urn part contained a delimiter. |
| `record-urn` | The urn is not a record urn under the profile's root and kind. |
| `record-urn-name` | The record urn's name has no `domain.slug`. |
| `locator` | The locator is not a state locator under the profile's scheme. |
| `state-key` | A state event's `state_key` could not be parsed. |
| `node-shape` | A document does not have the shape a node needs. |

## Seams the caller supplies

- `Profile` - every deployment name, as data, defaulting to neutral `diverge:<role>:<id>` forms.
- The clock - `published` and a signature's `timestamp` are caller text, absent unless set. Nothing
  here parses, converts or normalises a timestamp.
- Handler execution - the caller runs the steps. `Routing::result()` is the answer when every step
  completes and `Routing::fail_at(handler, error)` is the answer when one fails.
- `Validity` - a handler's own answer to "do I want this event", asked before the handler is named.
- Storage and transport - an event, a node and a registry arrive as values; a `Registry` is a value
  the caller owns rather than process-wide state.

## Example

The block is the crate's own doctest, reproduced verbatim: the lines beginning with `#` are
rustdoc's hidden wrapper, so the whole block runs as written under `cargo test --doc`.

```rust
use core_models::{CompositeKey, Event, Hook, Map, Node, Profile, Registry, Value};

# fn main() -> Result<(), core_models::Error> {
let profile = Profile::neutral();

let key = CompositeKey::parse("k8s:deployment:prod")?;
assert_eq!(key.to_state_key("::"), "k8s::deployment::prod");
assert!(key.matches("k8s:deployment:*"));

let mut content = Map::new();
content.insert("id", Value::text("urn:diverge:core.state:record:app.prod"));
content.insert("attributedTo", Value::text("@ops:hub.example"));

let event = Event::new("$e1", "diverge.node", "!room:hub.example", "@ops:hub.example")
    .with_state_key("k8s:deployment:prod")
    .with_content(content);

let mut registry = Registry::new();
registry.register("k8s:*", "DeploymentHandler", 10);
let routing = registry.plan(&event, &profile);
assert_eq!(routing.steps().len(), 1);
assert_eq!(routing.steps().first().map(|step| step.hook()), Some(Hook::Create));

// The record, and the bytes a signature covers.
let node = Node::new(
    "urn:diverge:core.state:record:app.prod",
    "@ops:hub.example",
    &profile,
)?;
assert!(node.canonical_json().starts_with("{\"@context\":"));
# Ok(())
# }
```
