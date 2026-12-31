# event-router

Translation of an emitter's event types and field names into a consumer's vocabulary, driven by data
the deployment owns. There are no built-in routes, because a built-in route is a hardcoded emitter
name; the lookup arrives through a source seam instead. An event type that is not in the table, or a
required field the payload does not carry, is a coded refusal rather than a payload that routes
nowhere.

## Inputs and outputs

- `EventMap::from_json(name, text) -> Result<EventMap, LoadError>` reads one mapping document.
  `name` appears in any error, so a caller with several documents can say which one failed.
  Two document shapes are accepted: an object of event type to route, and `{"routes": [...]}`, which
  is the form that can carry a `required` flag.
- `EventMap::load(&[&dyn MapSource]) -> Result<EventMap, LoadError>` composes a table from sources in
  order. A source that is absent contributes nothing; two sources that define one type identically
  are not a conflict, and two that disagree are refused.
- `EventMap::route(event_type, Option<&BTreeMap<String, Value>>) -> Result<Routed, Refusal>` translates
  one event. `Routed` carries `handler`, `action: Option<String>` and `fields: BTreeMap<String, String>`.
  `route_into` writes the same translation into the payload in place.
- `Route` is the route value: `Route::new("StorageEvent").with_action("join")`,
  `.with_field("objectId", "object_id")` and `.with_required_field(target, source)`.
  `EventMap::replace(event_type, route)` is the deliberate form of what a second source may not do,
  and returns the route it replaced.
- `get`, `contains`, `types`, `len`, `is_empty` and `to_json()` read the table back; `to_json()`
  renders the whole table in canonical bytes, in the array form.

A field is copied only when its source holds a non-empty string, so a number or a `null` in the
payload is left where it is rather than stringified. A route's `action` overwrites whatever the payload
carried. A `None` payload still routes, carrying the handler and the action.

## Refusal codes

`Refusal` is why an event could not be routed:

| code | what it means |
|---|---|
| `empty_event_type` | the event type was empty or whitespace only |
| `malformed_event_type` | the event type had surrounding whitespace, so it cannot be matched |
| `unmapped_event_type` | the table has no route for this type |
| `missing_field` | a field the route marks required was absent, or was not a non-empty string |

`LoadError` is why a mapping table could not be loaded: `source_unreadable`, `unparseable_mapping`,
`mapping_shape`, `no_handler`, `empty_name`, `duplicate_route`, `conflicting_route`. A source that is
present but unreadable is an error, not a source that is absent, because a broken configuration must
not fall back quietly to a table the operator did not write.

## Seams the caller supplies

`MapSource` is the one trait:

- `fn name(&self) -> &str`, for error reports.
- `fn read(&self) -> Result<Option<String>, SourceError>`, where `Ok(None)` means this source is not
  present and `Err` means it is present and unreadable.

`TextSource::new(name, text)` and `TextSource::absent(name)` cover a fixture and the "no map
configured" case; a file or a database row is the caller's own implementation. The payload is a
`BTreeMap<String, Value>` the caller already parsed, so the crate holds no parser of its own.

Reading the document stays with the caller because a path or a socket is ambient authority: the crate
opens nothing, so which file a deployment reads is a line somebody wrote rather than something the
library guessed. A source that returns `Ok(None)` leaves an empty table, and an empty table refuses
every lookup, so an unconfigured deployment fails visibly.

## Example

This is the crate's own doctest, verbatim.

```rust
use std::collections::BTreeMap;

use canonical_json::Value;
use event_router::{EventMap, TextSource};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // The mapping is data the deployment owns, read through a source seam.
    let document = TextSource::new(
        "routes",
        r#"{
          "routes": [
            {
              "type": "example.thing.created",
              "handler": "StorageEvent",
              "action": "join",
              "fields": {"objectId": {"source": "object_id", "required": true}}
            }
          ]
        }"#,
    );
    let map = EventMap::load(&[&document])?;
    assert_eq!(map.len(), 1);

    let mut payload: BTreeMap<String, Value> = BTreeMap::new();
    payload.insert("object_id".to_owned(), Value::Text("obj-1".to_owned()));

    let routed = map.route("example.thing.created", Some(&payload))?;
    assert_eq!(routed.handler, "StorageEvent");
    assert_eq!(routed.action.as_deref(), Some("join"));
    assert_eq!(routed.fields["objectId"], "obj-1");

    // A type with no route is a refusal, not a payload that routes nowhere.
    let unmapped = map
        .route("example.thing.deleted", Some(&payload))
        .expect_err("no route for that type");
    assert_eq!(unmapped.code(), "unmapped_event_type");

    // A required field the payload does not carry is refused, naming the source key it wanted.
    let empty: BTreeMap<String, Value> = BTreeMap::new();
    let missing = map
        .route("example.thing.created", Some(&empty))
        .expect_err("no object_id in the payload");
    assert_eq!(missing.code(), "missing_field");
    Ok(())
}
```
