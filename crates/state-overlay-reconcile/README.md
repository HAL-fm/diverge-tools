# state-overlay-reconcile

A declared base overlaid by a sparse set of in-flight changes, and the two passes that drain it.
Declared is written only by a projection, never by a client. Backflow is a delta: only the keys
something changed that the base has not confirmed, where absence means "fall through to declared",
which is why a deletion has to be an explicit tombstone rather than a missing entry. A read resolves
each key from backflow when it is there and otherwise from declared, and hides what a tombstone names.
Every entry leaves the overlay by exactly one of two passes: a projection that agrees confirms it, a
projection that overwrote it rejects it, and the sweep rejects whatever nobody confirmed in time.

## Inputs and outputs

- `Key::parse(&str) -> Result<Key, Error>` - non-empty, at most `MAX_KEY_LEN` (255) bytes of
  printable ASCII (0x21 to 0x7e), and no leading or trailing `/`.
- `State::new()` with public `declared`, `backflow` and `version`; `declare(key, value)`,
  `overlay(key, Entry)`, `confirm(key)`, `reject(key, Reason)`, `resolve()`, `pending()`,
  `is_pending()`.
- `Entry::value(value, added_at: Timestamp, authored_version: u64)` and `Entry::delete(added_at,
  authored_version)`, with `is_delete()` and `value_of()`.
- `project(&mut State, declared: BTreeMap<String, String>, version: u64) -> Result<Vec<Rejection>,
  Error>` replaces declared wholesale and drains what it confirmed or overwrote.
- `sweep(&mut State, now: Timestamp, max_age: Duration) -> Vec<Rejection>` drops every entry at or
  past the bound. `resolve(&State) -> BTreeMap<String, String>` is the free-function form of a read.
- `Reconciler::new(store, max_age)` with `resolve()`, `project(declared, version)`, `sweep(now)`,
  `overlay(key, entry)`, `confirm(key)` and `reject(key, reason)`, each of which loads, applies,
  compares and saves.
- `Rejection { key, entry, reason }`, where `Reason` is `Overwritten` or `Unconfirmed` and
  `Reason::as_str()` is `overwritten` or `unconfirmed`.

## Refusal codes

`Error::code()` - one code per way a pass is refused.

| code | means |
|---|---|
| `malformed_key` | A state key was empty, padded, over the length bound, or began or ended with `/`. |
| `stale_projection` | A projection did not advance the version, including a replay of the version already held. |
| `stale_overlay` | An entry was authored against a version the state is no longer at. |
| `conflict` | Another writer moved the state between the load and the save; the pass was dropped. |
| `store` | The store could not be read or written. |

## Seams the caller supplies

- `StateStore` - `load() -> Result<(State, StoreRevision), StoreError>` and
  `save(&State, expected: StoreRevision) -> Result<bool, StoreError>`. A save is conditional on the
  revision the caller loaded and must not write when the store has moved, so two passes cannot both
  win. `MemoryStore` is the in-memory default with the same compare-and-swap.
- The clock - `Timestamp` is a value (`from_secs`, `shifted_secs`, `shifted_nanos`, `age_nanos`), and
  `sweep` takes `now` as an argument. There is no `now()` call in the crate.
- The bound - `Duration` is passed to `Reconciler::new` rather than read from configuration. Note the
  comparison is `>=`: an entry exactly at the bound is swept, which is the reference's behaviour and
  is pinned because an operator reading "one hour" will assume otherwise.

The revision a store hands out is the compare-and-swap token, not the projection version: every pass
writes, while the projection version moves only when a projection lands, so a version-keyed swap
would let two sweeps both succeed.

## Example

```rust
use std::collections::BTreeMap;
use std::time::Duration;

use state_overlay_reconcile::{Entry, MemoryStore, Reason, Reconciler, State, Timestamp};

let mut base = State::new();
base.declare("app/theme", "light").expect("a key");
let reconciler = Reconciler::new(MemoryStore::new(base), Duration::from_secs(3_600));

// An in-flight change is what a read sees, until a projection speaks.
reconciler
    .overlay("app/theme", Entry::value("dark", Timestamp::from_secs(1_000), 0))
    .expect("an entry authored against the current version");
assert_eq!(
    reconciler
        .resolve()
        .expect("a read")
        .get("app/theme")
        .map(String::as_str),
    Some("dark")
);

// A projection that agrees confirms the entry: the value moved from overlay to base.
let mut declared = BTreeMap::new();
declared.insert("app/theme".to_owned(), "dark".to_owned());
assert!(
    reconciler
        .project(declared, 1)
        .expect("a projection that advances")
        .is_empty()
);
assert_eq!(reconciler.store().snapshot().pending(), 0);

// An entry nobody confirms leaves by the sweep, and the view snaps back to the base.
reconciler
    .overlay(
        "app/accent",
        Entry::value("warm", Timestamp::from_secs(2_000), 1),
    )
    .expect("an entry authored against the current version");
let swept = reconciler
    .sweep(Timestamp::from_secs(2_000 + 3_600))
    .expect("a sweep");
assert_eq!(swept.first().map(|rejection| rejection.reason), Some(Reason::Unconfirmed));
assert_eq!(reconciler.resolve().expect("a read").get("app/accent"), None);
```
