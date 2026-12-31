# cloudevent-sign

A lifecycle event wrapped in a CloudEvents 1.0 envelope, signed over the envelope's canonical bytes,
and delivered to as many sinks as an operator registers. Signer and verifier live in one crate on
purpose: two implementations that do not share the exact canonicalisation agree only on the fixtures
somebody tried. A sink that fails is reported with its own message and never blocks the others, so a
consumer that is down cannot stall the producer that emitted the event.

## Inputs and outputs

- `Event::new(name, outcome, tenant, system, procedure)` builds an emission; `outcome` is
  `Outcome::Ok` or `Outcome::Failed`, and `detail` plus `data` are optional fields on the struct.
  `Event::line()` and `Event::parse_line(&str)` are the tab-separated feed form.
- `envelope::envelope(&Event, &Spec, &dyn Clock, &dyn IdSource) -> Result<Envelope, Error>` produces
  the attribute set. `Envelope` carries `id`, `source`, `kind`, `time`, `subject`,
  `datacontenttype`, `data` and any `extensions`.
- `Spec::new(prefix)` sets the source prefix (it must be absolute and end in `/`, so `source` is
  `prefix/tenant/system`) and declares `application/json`; `without_datacontenttype()` drops that
  attribute.
- `Record::sign(&Event, &Spec, &dyn Clock, &dyn IdSource, &dyn Signer) -> Result<Record, Error>`
  builds, canonicalises and signs in one call. `Record::verify(&dyn Verifier)` recomputes the bytes
  from the parsed envelope rather than from the text it arrived in.
- `Record::to_json()` and `Record::from_json(&str)` are the one-line feed form;
  `canonical_text()` and `is_canonical_text(&str)` answer the stronger question of whether the line
  itself is in canonical form.
- `Fanout::subscribe(Box<dyn Sink>) -> bool`, `Fanout::publish(&Record) -> Vec<Failure>`: one
  `Failure` per sink that refused, in registration order.
- `HmacSha256::new(&[u8]) -> Result<HmacSha256, Error>` implements both `Signer` and `Verifier`, with
  a constant-time comparison and a key that is zeroed on drop.

## Refusal codes

`Error` is a typed enum; each variant is one way a signer or verifier can say no. There are no string
codes, so a caller matches on the variant and reads `Display` for a log line.

| variant | means |
|---|---|
| `Empty(&'static str)` | A required field was empty. |
| `Attribute { name, problem }` | An attribute was missing, of the wrong type, or unusable. |
| `SpecVersion(String)` | `specversion` was not `1.0`. |
| `Time(String)` | A `time` this crate would not have written. |
| `Outcome(String)` | The outcome was neither `ok` nor `failed`. |
| `Algorithm(String)` | An algorithm name this crate does not implement. |
| `Signature(String)` | A signature was not 64 hexadecimal characters. |
| `Key` | The signing key was missing or empty. |
| `Shape(&'static str)` | A record did not have the shape a record has. |
| `Line(String)` | A feed line was not a feed line. |
| `Canonical(canonical_json::Error)` | The payload could not be canonicalised, for any reason that crate gives. |
| `Mismatch` | The signature does not match the canonical bytes. |

`SinkError::new(message)` is the failure a sink reports; `Fanout::publish` returns them, it does not
swallow them.

## Seams the caller supplies

- `Clock` - the wall clock, one call returning epoch seconds. `FixedClock(i64)` is the deterministic
  stub.
- `IdSource` - the event id. `Counter::new(prefix)` is the deterministic stub.
- `Signer` and `Verifier` - the two sides of the signature, kept apart because their failure modes
  differ: a signer can fail because it has no key, a verifier because the bytes and the tag disagree.
  A key held in a custody backend implements `Signer` and stays out of this crate.
- `Sink` - `name()` and `deliver(&Record)`.

No secret store, socket, file or environment variable is read here. One rule for implementors of
`Signer`, taken from the reference: never mint a key you cannot persist, because a key lost between
calls produces signatures no verifier can recompute and the failure looks exactly like a tampered
event.

## Example

```rust
use cloudevent_sign::envelope::{Counter, FixedClock, Spec};
use cloudevent_sign::sign::HmacSha256;
use cloudevent_sign::{Event, Outcome, Record};

let spec = Spec::new("/events/").expect("an absolute prefix");
let event = Event::new(
    "procedure.finished",
    Outcome::Ok,
    "tenant-a",
    "system-a",
    "diverge:procedure:deploy",
);
let clock = FixedClock(1_767_225_600);
let ids = Counter::new("evt");
let signer = HmacSha256::new(b"a key the caller already holds").expect("a non-empty key");

let record = Record::sign(&event, &spec, &clock, &ids, &signer).expect("a signed record");
assert_eq!(record.envelope.source, "/events/tenant-a/system-a");
record.verify(&signer).expect("the tag covers these bytes");

// The line is canonical, so the same record renders the same bytes.
let line = record.to_json().expect("canonical bytes");
let parsed = Record::from_json(&line).expect("a feed line");
parsed.verify(&signer).expect("recomputed from the envelope, not the text");
```
