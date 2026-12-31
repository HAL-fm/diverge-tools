# decision-cache-hysteresis

Two mechanisms that keep an agent from doing the same thing twice by accident: a bounded cache of
the decisions it has already made, and a per-pair cooldown that holds back a repeat action. They are
separate types because they answer separate questions, and they are meant to be used together.

## Inputs and outputs

- `DecisionCache::new(bound: usize)`; `get(&K) -> Option<&V>`; `put(K, V) -> PutOutcome<K, V>`. The
  outcome is `Inserted`, `Replaced { previous }`, `Evicted { key, value }` or `NotStored { value }`,
  so a caller can tell "stored" from "stored by dropping something else". Recency is a logical
  sequence number, not a timestamp, so eviction never consults a clock.
- `Hysteresis::new(cooldown: Duration, capacity: usize) -> Result<Self, Refusal>`;
  `record_action(&dyn Clock, subject: &str, fault: &str)`;
  `is_action_suppressed_by_hysteresis(&dyn Clock, subject: &str, fault: &str) -> bool`;
  `remaining_suppression(...) -> Option<Duration>`.
- `len()`, `is_empty()` on both; `TestClock` is the one `Clock` implementation shipped here.

The record is keyed by `(subject, fault)`, never by the subject alone, so a cooldown on one fault
class never suppresses another fault on the same subject. The window is half-open: a suppression
recorded at `t` holds while `t <= now < t + cooldown`, and at exactly `t + cooldown` the action is
allowed again. A clock that steps backwards cannot end a cooldown.

A bound of zero on the cache is a defined configuration - nothing is stored and `put` hands the
value back - so a bound computed from a setting can be passed through without a special case.

## Refusal codes

| code | what it means |
|---|---|
| `zero-cooldown` | the cooldown was zero, which would suppress nothing |
| `zero-capacity` | the record capacity was zero, which would suppress nothing |

Both come from `Hysteresis::new`. Nothing else refuses: a zero cache bound is a configuration, not
an error. A zero cooldown or capacity would silently disable the mechanism rather than bound it,
which is why they are refused instead.

## Seams the caller supplies

- `Clock` - the only thing that knows what time it is, taken by every method that needs the time.
  `TestClock` moves to exactly the instants a test chooses.
- The cooldown, the record capacity and the cache bound - declared by the caller, because they
  describe a deployment's transport and not this crate's opinion.
- No store. Nothing is persisted: a cache and a cooldown live as long as the value that holds them,
  and a caller that needs the cooldown to survive a restart stores the instant its own way.

## Example

```rust
use std::time::Duration;

use decision_cache_hysteresis::{DecisionCache, Hysteresis, PutOutcome, TestClock};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // The cache answers "what did I decide last time?", bounded, with a defined zero.
    let mut cache = DecisionCache::new(2);
    assert_eq!(cache.put("subject-7", "restart"), PutOutcome::Inserted);
    assert_eq!(cache.get(&"subject-7"), Some(&"restart"));

    // A fresh key at the bound evicts the least recently used one, and says which.
    assert_eq!(cache.put("subject-8", "hold"), PutOutcome::Inserted);
    assert!(matches!(
        cache.put("subject-9", "escalate"),
        PutOutcome::Evicted {
            key: "subject-7",
            value: "restart"
        }
    ));

    // The cooldown answers "may I act on this again yet?", for one (subject, fault) pair.
    let clock = TestClock::from_duration(Duration::ZERO);
    let mut hysteresis = Hysteresis::new(Duration::from_secs(300), 64)?;
    hysteresis.record_action(&clock, "subject-7", "fault:a");
    assert!(hysteresis.is_action_suppressed_by_hysteresis(&clock, "subject-7", "fault:a"));

    // Another fault on the same subject is a different pair, and is not held back.
    assert!(!hysteresis.is_action_suppressed_by_hysteresis(&clock, "subject-7", "fault:b"));

    // The window is half-open: at exactly the cooldown the action is allowed again.
    clock.advance(Duration::from_secs(300));
    assert!(!hysteresis.is_action_suppressed_by_hysteresis(&clock, "subject-7", "fault:a"));
    Ok(())
}
```
