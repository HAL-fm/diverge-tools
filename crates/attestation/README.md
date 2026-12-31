# attestation

A record that an act happened, written as a citation of evidence rather than as a second copy of
the act. The evidence is an artifact held somewhere that keeps it and named by its content address;
the activity record says who acted, on what, when, and is the thing a reader can find and address.
Because that division is the point, the crate refuses an object that is not a content address: if
the evidence is not held, it cannot be cited, and a record that only asserts the act is a claim.

## Inputs and outputs

The caller supplies a `Vocabulary` - a `Context` (the ActivityStreams IRI, the extension name and
its IRI), an activity id prefix, an `ActorRule` (namespace plus kind) and an `AddressRule` (scheme
plus digest algorithm) - and then, per record, the actor, the object, an `ActivityType`, the
activity's own id and an RFC 3339 `published` timestamp.

`Activity::build` returns `Activity`, whose fields are public (`context`, `id`, `kind`, `actor`,
`object`, `published`, `target`, `to`, `cc`). `validate` returns `Result<(), Error>`, `digest`
returns the 64-character digest the object carries, `canonical` returns the canonical JSON bytes a
signature covers, and `to_value` returns a `canonical_json::Value` in the contract's shape.
`Activity::from_value` reads that shape back and refuses an unrecognised key rather than dropping it.

Signing is separate: `sign::HmacSha256::new(key)` gives a `Signer` and a `Verifier` over the
canonical bytes, producing and checking a `Signature`. A `SignatureBlock` (key id, tag, scope,
algorithm, optional key version) is published beside the record, never inside it.

## Refusal codes

Every refusal is `Error` with a stable `code`:

| code | meaning |
|---|---|
| `missing_field` | a required field (`@context`, `id`, `type`, `actor`, `object`, `published`) is absent or empty |
| `schema_violation` | not the contract's shape: wrong type, unrecognised key, a recipient or target that is not a URI |
| `unknown_type` | the `type` is outside the contract's nine-value enum |
| `bad_actor` | the actor does not match the vocabulary's actor rule |
| `not_an_attestation` | the object is not a content address, so the record is a claim |
| `invalid_timestamp` | `published` is not RFC 3339 with a real date and time of day |
| `bad_signature` | the tag does not cover these bytes, or is not 64 hexadecimal characters |
| `unknown_algorithm` | the algorithm is not one this crate implements |
| `unknown_scope` | the signature block declares a scope this deployment does not accept |
| `malformed_payload` | a field was the wrong type, or the record cannot be canonicalised |
| `missing_key` | the signing key was empty |
| `missing_signature` | the record carries no signature block |

## Seams the caller supplies

- The vocabulary: context array, id prefix, actor rule and address rule all arrive as `Vocabulary`.
  The crate ships no namespace and no prefix, so a deployment that is not the one this was ported
  from uses the same crate.
- The signing key: `HmacSha256` holds a key the caller supplies and zeroes it on drop. A deployment
  with a custody service implements `Signer` and `Verifier` instead.
- The clock and the identifier: `Activity::build` takes the id and the timestamp as arguments. The
  crate owns no clock and no random source, so the same call twice produces the same record.

Nothing here reads a file, a socket, an environment variable or a clock.

## Example

```rust
use attestation::{
Activity, ActivityType, ActorRule, AddressRule, Context, HmacSha256, Signer, Verifier,
Vocabulary, DEFAULT_SCOPE,
};

fn main() -> Result<(), attestation::Error> {
    let vocabulary = Vocabulary::new(
    Context::new(
    "https://www.w3.org/ns/activitystreams",
    "diverge",
    "https://example.com/ns#",
    ),
    "diverge:activity:",
    ActorRule::new("diverge", "participant"),
    AddressRule::new("sha256", "sha256"),
    );

    let activity = Activity::build(
    &vocabulary,
    "diverge:participant:ana",
    "sha256://sha256/0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
    ActivityType::Create,
    "diverge:activity:a-1",
    "2026-12-26T10:00:00Z",
    )?
    .with_to(["https://example.com/audience"]);

    activity.validate(&vocabulary)?;
    assert_eq!(
    activity.digest(&vocabulary)?,
    "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"
    );

    // The signature covers the canonical bytes; the block is published beside the record.
    let key = HmacSha256::new(b"a-key-the-caller-holds")?;
    let bytes = activity.canonical()?;
    let signature = key.sign("diverge:key:1", &bytes)?;
    key.verify("diverge:key:1", &bytes, &signature)?;
    assert_eq!(DEFAULT_SCOPE, "activity.canonical/v1");

    // An object that is not a content address is a claim, and is refused.
    let claim = Activity::build(
    &vocabulary,
    "diverge:participant:ana",
    "https://example.com/evidence",
    ActivityType::Create,
    "diverge:activity:a-2",
    "2026-12-26T10:00:00Z",
    );
    assert_eq!(claim.unwrap_err().code(), "not_an_attestation");
    Ok(())
}
```
