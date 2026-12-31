# bridge-health

Health of a bridge, adjudicated from measurements that were taken rather than from configuration or
intent. A measurement and the thresholds that judge it both arrive from the caller; what comes back
is a verdict that carries the measurement it came from. The crate also adjudicates a synthetic
loopback roundtrip by the same rule, and reports over a declared fleet of bridges.

## Inputs and outputs

The caller declares a fleet, supplies measurements and one instant:

- `BridgeId::parse(&str) -> Result<BridgeId, Refusal>` and
  `Endpoint::parse(&str) -> Result<Endpoint, Refusal>` name a bridge and its probe endpoint.
- `Thresholds::new(degrade_from: Latency, offline_from: Latency) -> Result<Thresholds, Refusal>`
  declares where a bridge starts to be slow and where it has stopped being usable.
  `adjudicate(Measurement) -> Adjudication` turns one measurement into `Level::Healthy`,
  `Level::Degraded` or `Level::Offline`.
- `Measurement::probe(bridge, Status, Latency, observed_at: Instant)` is what a probe the caller ran
  produced. `Measurement::loopback(...)` is a roundtrip a bridge made against itself; both carry
  `Origin` and are judged identically.
- `Declaration::new(bridge, endpoint, thresholds, Window::from_secs(n))` is one declared bridge, and
  `ProbeTable::new(vec![Declaration]) -> Result<ProbeTable, Refusal>` is the fleet.
- `ProbeTable::report(&[Measurement], now: Instant) -> FleetReport`. The report carries one
  `BridgeHealth` per declaration in declaration order (`entries()`), a `verdict() -> FleetVerdict`,
  the `not_healthy()` entries, the `undeclared()` measurements, and `loopback_only()`, which names
  every bridge whose healthy verdict rests on loopback evidence alone.

`BridgeHealth::code()` is one of `healthy`, `degraded`, `offline`, `stale` or `unmeasured`, and a
stale entry carries a `Staleness` saying why it is not evidence. A bridge that is not declared at all
is reported as an `Unknown` under `undeclared()` and is never healthy anywhere.

## Refusal codes

| code | what it means |
|---|---|
| `malformed_bridge` | a bridge identifier that is empty, too long, not printable ASCII, or begins or ends with `/` |
| `malformed_endpoint` | an endpoint with no scheme, no host after it, whitespace, a control byte, or more than `MAX_ENDPOINT_LEN` bytes |
| `malformed_status` | a status code outside `100..=599`, so not a status code at all |
| `malformed_thresholds` | a zero threshold, or a degrade threshold that is not below the offline threshold |
| `duplicate_declaration` | two declarations for one bridge, so its thresholds and window would be ambiguous |

A refusal is not a verdict: it means nothing was adjudicated, so no caller gets a health statement
either way. Two other stable codes come back from a report rather than from a refusal: an entry's
`code()` is one of `healthy`, `degraded`, `offline`, `stale`, `unmeasured`, and a stale entry carries
a `Staleness` whose `code()` is `older_than_window` or `ahead_of_instant`.

## Seams the caller supplies

The crate owns no seam and needs none, because it performs nothing. A probe is a side effect, so it
belongs to the caller and what arrives here is the measurement the probe produced; there is no
prober trait, no client and no socket. Time is a supplied `Instant` rather than a clock, so a report
is a function of its inputs and can be replayed at the instant it was recorded. That is safe because
there is no ambient authority left to default: no threshold, window, endpoint or hostname exists in
the crate, and a missing one is refused rather than filled in.

## Example

This is the crate's own doctest, verbatim.

```rust
use bridge_health::{
    BridgeId, Declaration, Endpoint, FleetVerdict, Instant, Latency, Measurement, Origin,
    ProbeTable, Refusal, Status, Thresholds, Window,
};

fn main() -> Result<(), Refusal> {
    let bridge = BridgeId::parse("payments-a")?;
    let endpoint = Endpoint::parse("tcp://bridge.internal:7001")?;
    // The thresholds are the caller's: 20ms is where a bridge starts to be slow, 200ms is where it
    // has stopped being usable. Nothing in this crate supplies either number.
    let thresholds = Thresholds::new(Latency::from_millis(20), Latency::from_millis(200))?;
    let table = ProbeTable::new(vec![Declaration::new(
        bridge.clone(),
        endpoint,
        thresholds,
        Window::from_secs(30),
    )])?;

    let now = Instant::from_secs(1_700_000_000);
    let measured = Measurement::probe(
        bridge.clone(),
        Status::OK,
        Latency::from_millis(4),
        now.plus_secs(-2),
    );

    // One measurement, adjudicated on its own.
    let verdict = thresholds.adjudicate(measured.clone());
    assert!(verdict.is_healthy());
    assert_eq!(verdict.measurement().origin(), Origin::Probe);

    // The same measurement inside a report over the declared fleet.
    let report = table.report(&[measured], now);
    assert_eq!(report.verdict(), FleetVerdict::Healthy);
    assert!(report.undeclared().is_empty());
    Ok(())
}
```
