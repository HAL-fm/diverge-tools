# payload-boundary

What a judgement gate is permitted to transmit. A raw event envelope becomes `GateState` in exactly
one place, the message text is reachable only through `sanitize_message`, and the state serialises
an allow-list of fields, so a field added to the envelope later cannot ride along by being copied.
Two modes: structured fields only, or structured fields plus a capped, redacted preview.

## Inputs and outputs

`derive_state(&serde_json::Value, Mode)` returns a `GateState`; `GateState::to_json` returns the
allow-listed object, with every key present and absent values as `null`, so the canonical form
cannot differ between deployments. `sanitize_message(&str)` returns the text with a private-key body,
an internal address, a credential and a path prefix removed. `preview(&str)` returns the sanitised,
catalogue-redacted, capped preview, or `None` when the redaction catalogue cannot be built.
`state_fingerprint(&GateState)` returns the SHA-256 of the canonical form and `field_names(Mode)`
lists the allow-listed keys for a mode.

## Refusal codes

This crate has no stable string codes: `Error` is `UnknownMode { mode }` or `Malformed { detail }`,
and there is no `code` method to route on. A caller matches the variant, which means adding a variant
is a breaking change and no refusal can be renamed underneath a routing table.

| variant | meaning |
|---|---|
| `UnknownMode` | the mode text is neither `structured_only` nor `sanitized_content`; never read as the narrower one |
| `Malformed` | the envelope is not an object, a nested section is not an object, or a field the state reads has the wrong type |

`Mode::parse` returns `None` rather than a fallback, so an unrecognised mode name in a policy is a
refusal and not a silent widening.

## Seams the caller supplies

The mode is an argument with no `Default`, so the wider mode is only ever selected by naming it. The
envelope is the caller's JSON, and the crate does not coerce: a string where a boolean belongs is a
malformed envelope, not a `false`. The redaction catalogue comes from the `redact` crate's defaults;
if it cannot be built the preview is dropped entirely rather than falling back to the three local
rules, because text the catalogue never saw is not a preview. Nothing here sends anything.

## Example

```rust
use payload_boundary::{derive_state, field_names, state_fingerprint, Mode};
use serde_json::json;

fn main() -> Result<(), payload_boundary::Error> {
    let envelope = json!({
        "tenant_id": "t-7",
        "event_meta": {
            "is_error": true,
            "status_code": 503,
            "raw_message": "upstream 192.0.2.7 refused token=abc123 for /srv/app/api"
        },
        "host_meta": { "container": "worker" }
    });

    let state = derive_state(&envelope, Mode::StructuredOnly)?;
    assert!(state.is_error);
    assert_eq!(state.status_code, Some(503));
    assert!(state.sanitized_preview.is_none());

    let wider = derive_state(&envelope, Mode::SanitizedContent)?;
    let preview = wider.sanitized_preview.clone().unwrap_or_default();
    assert!(!preview.contains("192.0.2.7"));
    assert!(!preview.contains("abc123"));

    // The mode is part of the fingerprint, so the two states cannot collapse in a cache window.
    assert_ne!(state_fingerprint(&state)?, state_fingerprint(&wider)?);
    assert!(field_names(Mode::StructuredOnly).contains(&"tenant_id"));
    assert!(field_names(Mode::SanitizedContent).contains(&"sanitized_preview"));
    Ok(())
}
```
