# quota-enforcer

Tier caps enforced against a reading, an age and a cap. A `Context` carries a tenant's tier and the
readings that describe its current use; a `Metric` is one reading with the unit it is counted in and
the instant it was sampled; an `Enforcer` holds a staleness bound and a tier table and answers one
question at a time. Anything a cap cannot be computed from is refused rather than defaulted, because
an outage that reads as zero usage is an outage that grants every request.

## Inputs and outputs

- `Metric::new(value: f64, unit, as_of)` is one reading, with `as_of` as the RFC 3339 text the
  producer sent. The three faults it can carry stay separate: no unit, no timestamp, and an
  unreadable timestamp are three different refusals.
- `Context::new("alpha", "starter")` is a tenant and its tier; `.with("channels", metric)` adds a
  reading under the metric name. `unknown: bool` is set by a producer whose telemetry source is down.
  `resolved_tier()` applies the empty-tier default, `metric_names()` and `enforced()` read it back.
- `TierTable::new([(name, TierLimits), ...])` is the caps as data, and `TierTable::baseline()` is the
  four tiers a deployment without a database behaves as. `get(tier)` and `names()` read it.
- `Enforcer::new(max_staleness: Duration, Option<TierTable>)` holds the bound and the table; a zero
  bound becomes `DEFAULT_MAX_STALENESS`.
- `validate(Option<&Context>, now: Timestamp) -> Result<(), Refusal>` checks the outage flag and every
  reading's shape, value, unit and age. Then `evaluate_channels`, `evaluate_streams` and
  `evaluate_storage` answer one capped request each, and `evaluate(metric, requested)` dispatches by
  metric name.
- `Metric::check(name, Option<Kind>, max_staleness, now) -> Result<MetricCheck, Refusal>` is one
  reading's check on its own; `MetricCheck::stale` reports age without raising it.
- `Kind::from_name(name)`, `Kind::name()` and `Kind::unit()` are the three metrics this crate knows.

A `nxt_active` of zero or less means "no new ones; check the stored reading", and a positive one is the
total the caller is asking for. The cap comparison truncates toward zero, as the reference did, so a
total exactly at the cap passes.

## Refusal codes

| code | what it means |
|---|---|
| `missing_unit` | a reading has no unit |
| `missing_as_of` | a reading has no sampling instant |
| `invalid_as_of` | a reading's sampling instant is not RFC 3339 |
| `stale_context` | a reading is older than the staleness bound |
| `unknown_context` | the producer's telemetry source is down, which is never zero usage |
| `missing_telemetry` | a limit decision needed a reading that was not there |
| `invalid_value` | a value was negative, not a number, or infinite |
| `unit_mismatch` | a reading's unit is not the one its metric is counted in |
| `no_limits_for_tier` | the tier table has no caps for the tenant's tier |
| `tier_limit_exceeded` | the request would take the tenant past its cap |

`is_limit_refusal()` separates the one cap breach from every refusal to decide, which is the split a
front end needs in order to answer "too many" differently from "cannot say". Two fail-opens are named
rather than dressed up: `Enforcer::evaluate` answers `Ok` for a metric name this crate does not
enforce, so `Kind::from_name` is the check to make first; and a `None` context means "no quota decision
to make", which is the caller's choice rather than a typo to catch.

## Seams the caller supplies

There is no trait, and two injected values plus one argument:

- the staleness bound and the tier table, both constructor arguments to `Enforcer::new`;
- `now: Timestamp` on every call, so there is no clock in the crate at all;
- the readings themselves, assembled by whatever produces telemetry, in a `Context` the caller builds.

That is safe because the crate decides and does not measure: it cannot read a clock, so it cannot
disagree with the producer about the time, and every way a reading can be unusable has a code rather
than a default. The tier table is the caller's because a cap this crate invented would be one a
deployment enforces by accident.

## Example

This is the crate's own doctest, verbatim.

```rust
use std::time::Duration;

use quota_enforcer::{Context, Enforcer, Metric, Refusal, TierLimits, TierTable, Timestamp};

fn main() -> Result<(), Refusal> {
    let tiers = TierTable::new([(
        "starter",
        TierLimits {
            max_channels: 3,
            max_storage: 5_000,
            max_streams: 2,
        },
    )]);
    let enforcer = Enforcer::new(Duration::from_secs(300), Some(tiers));

    // The reading and the instant it is judged at both come from the caller.
    let now = Timestamp::from_secs(1_800_000_000);
    let context = Context::new("alpha", "starter")
        .with("channels", Metric::new(2.0, "channels", "2027-01-15T08:00:00Z"));

    assert!(enforcer.evaluate_channels(Some(&context), 3, now).is_ok());

    // A total exactly at the cap passes; one more is a coded refusal.
    let over = enforcer.evaluate_channels(Some(&context), 4, now).expect_err("over the cap");
    assert_eq!(over.code(), "tier_limit_exceeded");
    assert!(over.is_limit_refusal());

    // A unit that is not the metric's own is refused before any comparison happens.
    let wrong_unit = Context::new("alpha", "starter")
        .with("channels", Metric::new(1.0, "tokens", "2027-01-15T08:00:00Z"));
    let refused = enforcer
        .evaluate_channels(Some(&wrong_unit), 1, now)
        .expect_err("tokens are not channels");
    assert_eq!(refused.code(), "unit_mismatch");
    Ok(())
}
```
