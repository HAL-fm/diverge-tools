# fanout-ledger

Per-target write fan-out, and the ledger of where a submission actually landed. One
submission is written to several independent targets, and each target is its own write: one
target refusing must never block, roll back or hide another target's acceptance. This crate
holds that fan-out, the retry decision around it, and the per-target answer a caller reads
afterwards.

## Inputs and outputs

`fan_out(&[Target], &BTreeMap<Target, P>, &mut impl WriterSource<P>, &RetryPolicy, &mut impl
Sleeper) -> Result<Ledger, Refusal>`:

- `Target::parse(text)` validates an identifier once, at the boundary: not empty, at most
  `MAX_TARGET_BYTES`, printable ASCII without spaces, no leading or trailing `/`.
- `RetryPolicy::new(max_attempts, DoublingBackoff::new(Delay::from_millis(n)), Markers::new([..]))`.
  `max_attempts` counts total attempts, so a value of 3 writes at most three times.
- `Markers` is the caller's vocabulary of transient substrings, matched case-insensitively
  against a failure's detail.
- `Ledger` answers `status() -> SubmissionStatus`, `counts()`, `requested()`, `results()`,
  `result_for(&Target)`, `accepted()`, `unreported()` and `len()`. Each `TargetResult` is
  `Outcome::Accepted` with a receipt, `Outcome::Refused` with a detail, `Outcome::Skipped`,
  or `Outcome::Unreported`, and it names the `Stage` that stopped.

`SubmissionStatus` is derived from the rows every time it is asked for: `Pending` for an
empty request or one with no result at all, `Posted` when every requested target accepted,
`Partial` when some did, `Failed` when none did and every target has a result. `Partial` is
a state of its own, because a target that already accepted is published whatever happens to
the rest.

## Refusal codes

| code | means |
|---|---|
| `malformed_target` | a target identifier that is empty, too long, not printable ASCII, or begins or ends with `/` |
| `duplicate_target` | one target listed twice, so one submission would be written there twice |
| `duplicate_result` | two rows for one target, so the aggregate would have to pick a winner |
| `unexpected_result` | a row about a target nobody requested |
| `inconsistent_attempts` | an acceptance or a failure with no attempt behind it, or a skip or an unreported row claiming one |
| `empty_detail` | a refusal or a skip with nothing to say about why |
| `empty_receipt` | an acceptance with no address |
| `zero_attempts` | a policy that would never attempt a write |
| `empty_marker` | a marker that is empty or only whitespace |
| `invalid_marker` | a marker that is not printable ASCII, is too long, or carries surrounding whitespace |
| `duplicate_marker` | the same marker twice, which would make "which marker matched" ambiguous |

## Seams the caller supplies

- `BackendWriter<P>`: one write to one target, `write(&Target, &P) -> Result<String, Failure>`.
- `WriterSource<P>`: `writer_for(&Target) -> Result<&mut dyn BackendWriter<P>, Failure>`,
  called once per attempt.
- `Sleeper`: `sleep(Delay)`. The crate never sleeps on its own, so a retry test costs no wall
  clock.
- `Backoff`: `delay(attempt)`. `DoublingBackoff` is the in-crate curve; jitter, a cap or a
  budget computed from a clock belong in an implementation of this trait.
- `Markers` and `RetryPolicy`: what counts as transient and how many attempts are allowed.

No socket, file, environment variable, process, clock, timer or executor is touched, and
targets are attempted one after another - a caller that wants concurrency drives several
ledgers, which gives the same rows because the ledger is sorted by target.

## Example

This is the crate's doctest, so it runs under `cargo test -p fanout-ledger --doc`.

```rust
use std::collections::BTreeMap;

use fanout_ledger::{
    BackendWriter, Delay, DoublingBackoff, Failure, Markers, RetryPolicy, Sleeper, SubmissionStatus,
    Target, WriterSource, fan_out,
};

struct Direct;

impl BackendWriter<String> for Direct {
    fn write(&mut self, target: &Target, payload: &String) -> Result<String, Failure> {
        Ok(format!("https://{target}/post/{}", payload.len()))
    }
}

struct One {
    writer: Direct,
}

impl WriterSource<String> for One {
    fn writer_for(&mut self, _target: &Target) -> Result<&mut dyn BackendWriter<String>, Failure> {
        Ok(&mut self.writer)
    }
}

struct NoWait;

impl Sleeper for NoWait {
    fn sleep(&mut self, _delay: Delay) {}
}

fn main() -> Result<(), fanout_ledger::Refusal> {
    let target = Target::parse("social.example")?;
    let mut payloads = BTreeMap::new();
    payloads.insert(target.clone(), "hello".to_owned());

    // The vocabulary is the caller's, not the crate's.
    let markers = Markers::new(["timeout", "connection", "429"])?;
    let policy = RetryPolicy::new(3, DoublingBackoff::new(Delay::from_millis(200)), markers)?;

    let ledger = fan_out(
        &[target],
        &payloads,
        &mut One { writer: Direct },
        &policy,
        &mut NoWait,
    )?;
    assert_eq!(ledger.status(), SubmissionStatus::Posted);
    assert!(ledger.unreported().next().is_none());
    Ok(())
}
```
