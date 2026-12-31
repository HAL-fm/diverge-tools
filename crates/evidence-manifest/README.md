# evidence-manifest

A manifest asserts what a payload is: its digest, media type, size, creation time, producer,
retention class and location. The payload itself lives somewhere else, and only the manifest and its
digest belong in version control, so anyone holding the repository can read the claim and anyone
holding the bytes can check it without asking the producer for either. Two checks are kept apart on
purpose. A signature over the manifest says the document is attributable; it says nothing about
whether the bytes still hash to the digest the manifest cites, because those bytes are not inside the
signed document. Folding the two into one answer is how a rotted payload gets reported as a bad key.

## Inputs and outputs

- `Contract::new(schema, AddressRule, ParticipantRule, RetentionTable) -> Contract` is the whole of a
  deployment's vocabulary: the schema id a manifest must declare, the scheme and digest algorithm an
  artifact id carries, the namespace and kinds a producer id may use, and the retention classes.
- `Parts::new(artifact_id, media_type, size_bytes, created_at, Producer, Retention, Storage)` with
  `with_requester`, `with_reviewers`, `with_source_event` and `with_notes`.
- `Manifest::new(&Contract, Parts) -> Result<Manifest, Error>` validates on the way in, so a producer
  learns what is wrong before anything is signed. `Manifest::to_value()`, `from_value(&Value)`,
  `canonical() -> Result<Vec<u8>, Error>`, `digest(&AddressRule)`, `published_signature()`.
- `sign::sign(&Manifest, &dyn Signer, key_id, scope) -> Result<SignatureBlock, Error>` returns the
  block to publish beside the document.
- `sign::verify(&Manifest, &SignatureBlock, &dyn Verifier, &Policy, &Contract) -> Result<(), Error>`
  checks the signature; `sign::verify_published` checks a tag the document itself carries in
  `storage.signed_manifest`.
- `payload::verify(&Manifest, &Contract, &[u8]) -> Result<(), Error>` checks the digest and then the
  size, in constant time; `payload::digest_of(&[u8]) -> String` is the lowercase hex form.
- `verify_evidence(...)` runs both checks in order and lets whichever refuses name itself.
- `Retention::assign(&RetentionTable, name)` applies a class's default window; `assign_with_window`
  records a deliberate deviation. `RetentionTable::from_value(&Value)` loads a registry document.

## Refusal codes

`Error::code()` - one code per way a manifest stops being evidence.

| code | means |
|---|---|
| `missing_field` | A required field was absent or empty. |
| `missing_producer` | The producer is absent, or one of its two references is empty. |
| `missing_digest` | The artifact id is absent or empty, so there is nothing to check against. |
| `missing_signature` | The document publishes no signature. |
| `missing_key` | The signing key was missing or empty. |
| `missing_retention_window` | A classed retention carries no window. |
| `unexpected_retention_window` | The marker carries a window, so an unclassified artifact has a keep time. |
| `not_content_addressed` | The artifact id is not a content address: a claim about bytes rather than a citation of them. |
| `bad_participant` | A participant reference is not spelled the way the deployment spells one. |
| `unknown_retention` | The retention name is not registered in the table. |
| `unknown_schema` | The document declares a schema id the contract does not accept. |
| `unknown_scope` | The signature declares a scope the policy does not accept. |
| `unknown_algorithm` | The algorithm is not implemented, or not the one the policy configured. |
| `invalid_timestamp` | A timestamp is not an RFC 3339 date-time. |
| `schema_violation` | The document does not conform to the contract's shape. |
| `bad_signature` | The tag does not cover these bytes. |
| `payload_digest_mismatch` | The payload does not hash to the digest the manifest cites. |
| `payload_size_mismatch` | The payload's length is not the length the manifest records. |
| `malformed_payload` | A field was of the wrong type, or a document cannot be canonicalised. |

## Seams the caller supplies

- `Signer` - `algorithm()` and `sign(key_id, canonical)`. A custody backend wires itself in here; the
  crate ships `HmacSha256` for tests and for deployments that hold a symmetric key deliberately.
- `Verifier` - `verify(key_id, canonical, signature)`. No `algorithm()`: the algorithm is the
  signer's identity and the policy's decision.
- The contract's four pieces of data - schema id, address rule, participant rule and retention table -
  so no deployment name is compiled in, and a document written for one contract is not silently
  accepted by another.
- The instant and the size - `created_at` and `size_bytes` are arguments, because this crate owns no
  clock and reads no files.

Nothing here reads an environment variable, opens a socket or asks a secret manager for anything.

## Example

```rust
use evidence_manifest::retention::{RetentionClass, RetentionTable};
use evidence_manifest::sign::{Algorithm, HmacSha256, Policy, sign, verify};
use evidence_manifest::{
    AddressRule, Contract, Manifest, Parts, ParticipantRule, Producer, Retention, Storage,
    payload,
};

let contract = Contract::new(
    "example.artifact/v1",
    AddressRule::new("artifact", "sha256"),
    ParticipantRule::new("diverge", ["agent", "place"]),
    RetentionTable::new("example.retention/v1")
        .with_class(RetentionClass::new("standard", "P2Y")),
);

let bytes = b"the payload the manifest is about";
let artifact_id = format!("{}{}", contract.address.prefix(), payload::digest_of(bytes));
let retention = Retention::assign(&contract.retention, "standard").expect("a class");
let manifest = Manifest::new(
    &contract,
    Parts::new(
        artifact_id,
        "text/plain",
        bytes.len() as u64,
        "2026-01-02T03:04:05Z",
        Producer::new("diverge:agent:writer", "diverge:place:site-a"),
        retention,
        Storage::new("object", "evidence/2026/01/receipt.txt"),
    ),
)
.expect("a manifest that is evidence");

// The signature covers the manifest's canonical bytes, and is published beside it.
let signer = HmacSha256::new(b"a key the caller holds").expect("a non-empty key");
let block = sign(&manifest, &signer, "key-1", "manifest").expect("a signature block");
let policy = Policy::new("manifest", Algorithm::HmacSha256, "key-1");
verify(&manifest, &block, &signer, &policy, &contract).expect("the tag covers these bytes");

// The payload digest is a separate check: a different payload is a different answer.
payload::verify(&manifest, &contract, bytes).expect("the bytes hash to the cited address");
let other = payload::verify(&manifest, &contract, b"other bytes").expect_err("a mismatch");
assert_eq!(other.code(), "payload_digest_mismatch");
```
