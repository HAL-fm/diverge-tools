# auth-context

A signed context that a command carries, and the verification that decides whether to act on
it. A command is not trusted because of who claims to have sent it or which channel it
arrived on: it is trusted because it carries a signature over a canonical payload, made by a
key this deployment recognises, for this audience, inside a short window, and because its
nonce has not been seen. The payload names the subject, the roles it claims, the command and
its parameters, and the scope that says what the signature means.

## Inputs and outputs

Building a context: `Claims::new(issuer, key_id, subject, audience, command)`, then
`.with_display`, `.with_roles`, `.with_parameter(key, Value)`, `.with_ids(txn_id, nonce)`,
`.with_validity(issued_at, ttl_s)`, `.with_scope`, `.with_principal` and `.with_tenant`.
`Claims::canonical() -> Result<Vec<u8>, Error>` is the scope line, a newline, then the claims
as canonical JSON. `Claims::sign(&dyn Signer) -> Result<Signed, Error>` refuses what cannot
verify: an empty issuer, subject, key id or nonce, and a window whose expiry is not after its
issue instant.

Verifying: `verify(&Signed, &dyn Verifier, &Policy<'_>, Option<&mut BTreeSet<String>>) ->
Result<Verified, Error>`. `Policy::new(scope, audience, now, IssuerRule, &CapabilityTable)`
carries the accepted scope, the audience the command must have arrived on, the caller's clock
in epoch seconds and the skew allowance (`.with_skew`). A `Verified` answers `command()`,
`parameters()`, `subject()`, `principal(scheme)` and the `Capabilities` its roles add up to
(`depth`, `context_cap_tokens`, `commands`, `granted_by`).

Wire shapes: `Claims::to_value`, `Signed::to_value`, `Signed::from_value`, and
`Signed::from_content(content, key)` when the context arrives inside a larger object under a
key the deployment chose.

## Refusal codes

| code | means |
|---|---|
| `missing_context` | the content carried nothing under the expected key |
| `unsupported_version` | the context's version is not `CONTRACT_VERSION` |
| `bad_issuer` | the issuer is empty or does not match the deployment's `IssuerRule` |
| `empty_subject` | the context names nobody |
| `wrong_audience` | the context was signed for another audience |
| `unknown_scope` | the scope inside the signed bytes is not the one this deployment accepts |
| `expired` | expiry plus skew is in the past; checked before the signature |
| `not_yet_valid` | the issue instant minus skew is in the future |
| `bad_signature` | the tag does not cover these bytes, or the key id is empty |
| `unknown_algorithm` | the algorithm is not one this crate implements or not the configured one |
| `malformed_payload` | a claim was absent, wrongly typed, unknown, or cannot be canonicalised |
| `missing_nonce` | the nonce is empty |
| `replayed` | the nonce is already in the caller's seen set |
| `command_not_allowed` | the roles add up to a capability set that does not allow the command |
| `missing_key` | the signing key was missing or empty |

## Seams the caller supplies

- `Signer` and `Verifier`: traits with `algorithm()`, `sign(key_id, canonical)` and
  `verify(key_id, canonical, signature)`. `HmacSha256::new(&[u8])` is the in-crate
  implementation; a custody service implements the traits instead and never releases a key.
- The clock: `Policy::now` is a field, in epoch seconds. Nothing here reads a wall clock.
- The nonce store: `verify` takes `Option<&mut BTreeSet<String>>`. Passing `None` skips replay
  detection, which is a decision, so it is an argument rather than a default.
- The role vocabulary: `CapabilityTable::new().with_grant(role, Grant::new(depth, tokens,
  commands)).with_default_role(role)`. A role list that grants nothing falls back to the
  default role, and `granted_by` stays empty so a consumer can tell the two apart.

## Example

This is the crate's doctest, so it runs under `cargo test -p auth-context --doc`.

```rust
use std::collections::BTreeSet;

use auth_context::{
    CapabilityTable, Claims, Grant, HmacSha256, IssuerRule, Policy, Signer, verify,
};

let table = CapabilityTable::new()
    .with_grant("operator", Grant::new(2, 4_096, vec!["deploy".to_owned()]));
let signer = HmacSha256::new(b"a key this example holds").expect("a non-empty key");
assert_eq!(signer.algorithm(), auth_context::Algorithm::HmacSha256);

let claims = Claims::new(
    "@operator:example.com",
    "key-1",
    "@operator:example.com",
    "room-a",
    "deploy",
)
.with_roles(["operator"])
.with_ids("txn-1", "nonce-1")
.with_validity(1_000_000, 120);
let signed = claims.sign(&signer).expect("a context that can verify as signed");

// The clock is a field on the policy, not a call.
let policy = Policy::new(
    auth_context::DEFAULT_SCOPE,
    "room-a",
    1_000_010,
    IssuerRule::new("@", "example.com"),
    &table,
);

let mut seen = BTreeSet::new();
let verified = verify(&signed, &signer, &policy, Some(&mut seen)).expect("a first use verifies");
assert_eq!(verified.command(), "deploy");
assert_eq!(verified.subject(), "@operator:example.com");
assert!(verified.capabilities.allows("deploy"));

// The same context again is a replay, and a replay carries its own code.
let replay = verify(&signed, &signer, &policy, Some(&mut seen))
    .expect_err("the nonce is now remembered");
assert_eq!(replay.code(), "replayed");
```
