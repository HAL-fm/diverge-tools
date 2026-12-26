//! The synthetic roundtrip: recorded, and judged by exactly the same rule as any other measurement.
//!
//! The point of these tests is that there is nothing special about a loopback in the adjudication. It
//! gets no discount, no warning band of its own and no shortcut past freshness - what it gets is an
//! origin, so that a report can say what the evidence was.

use bridge_health::{
    BridgeId, Declaration, Endpoint, FleetVerdict, Instant, Latency, Level, Measurement, Origin,
    ProbeTable, Status, Thresholds, Window,
};

const NOW: Instant = Instant::from_secs(1_700_000_000);
const DEGRADE_MS: u64 = 20;
const OFFLINE_MS: u64 = 200;

fn bridge(name: &str) -> BridgeId {
    BridgeId::parse(name).expect("a bridge identifier")
}

fn thresholds() -> Thresholds {
    Thresholds::new(
        Latency::from_millis(DEGRADE_MS),
        Latency::from_millis(OFFLINE_MS),
    )
    .expect("ordered thresholds")
}

fn table(bridge: &BridgeId) -> ProbeTable {
    ProbeTable::new(vec![Declaration::new(
        bridge.clone(),
        Endpoint::parse("tcp://bridge.internal:7001").expect("an endpoint"),
        thresholds(),
        Window::from_secs(30),
    )])
    .expect("one declaration")
}

fn loopback(name: &str, status: u16, micros: u64, at: Instant) -> Measurement {
    Measurement::loopback(
        bridge(name),
        Status::new(status).expect("a status code"),
        Latency::from_micros(micros),
        at,
    )
}

fn probe(name: &str, status: u16, micros: u64, at: Instant) -> Measurement {
    Measurement::probe(
        bridge(name),
        Status::new(status).expect("a status code"),
        Latency::from_micros(micros),
        at,
    )
}

#[test]
fn a_loopback_is_recorded_with_its_origin() {
    let measured = loopback("payments-a", 200, 400, NOW);
    assert_eq!(measured.origin(), Origin::Loopback);
    assert_eq!(measured.origin().as_str(), "loopback");
    assert_eq!(measured.bridge().as_str(), "payments-a");
    assert_eq!(measured.status().code(), 200);
    assert_eq!(measured.latency().micros(), 400);
    assert_eq!(measured.observed_at(), NOW);
    assert_eq!(probe("payments-a", 200, 400, NOW).origin(), Origin::Probe);
}

#[test]
fn a_loopback_and_a_probe_with_the_same_fields_reach_the_same_level() {
    // The grid is deliberately wide: a success on each side of both thresholds, and four non-success
    // codes at two latencies. Every pair has to land on the same level, because the rule does not
    // consult the origin at all.
    for status in [200, 204, 404, 500] {
        for micros in [0, 1, 19_999, 20_000, 20_001, 199_999, 200_000, 900_000] {
            let from_probe = thresholds().adjudicate(probe("payments-a", status, micros, NOW));
            let from_loopback =
                thresholds().adjudicate(loopback("payments-a", status, micros, NOW));
            assert_eq!(
                from_probe.level(),
                from_loopback.level(),
                "status {status} at {micros}us was judged differently by origin"
            );
            assert_eq!(
                thresholds().level(&probe("payments-a", status, micros, NOW)),
                thresholds().level(&loopback("payments-a", status, micros, NOW))
            );
        }
    }
}

#[test]
fn a_loopback_gets_no_shortcut_past_a_failed_status() {
    // A bridge that answers its own roundtrip with a rejection is offline, exactly as a probed one
    // would be. "It answered" is not the question; "did it answer as a bridge" is.
    let verdict = thresholds().adjudicate(loopback("payments-a", 503, 50, NOW));
    assert_eq!(verdict.level(), Level::Offline);
}

#[test]
fn a_loopback_gets_no_shortcut_past_a_latency_threshold() {
    let degraded = thresholds().adjudicate(loopback("payments-a", 200, 20_000, NOW));
    let offline = thresholds().adjudicate(loopback("payments-a", 200, 200_000, NOW));
    assert_eq!(degraded.level(), Level::Degraded);
    assert_eq!(offline.level(), Level::Offline);
}

#[test]
fn a_loopback_gets_no_shortcut_past_freshness() {
    let declared = table(&bridge("payments-a"));
    let stale = loopback("payments-a", 200, 400, NOW.plus_secs(-31));
    let report = declared.report(&[stale], NOW);
    assert_eq!(report.verdict(), FleetVerdict::NotHealthy);
    assert_eq!(report.entries()[0].code(), "stale");
    assert!(!report.entries()[0].is_healthy());
}

#[test]
fn a_fresh_healthy_loopback_is_a_fresh_healthy_measurement() {
    let declared = table(&bridge("payments-a"));
    let report = declared.report(&[loopback("payments-a", 200, 400, NOW.plus_secs(-1))], NOW);

    assert_eq!(report.verdict(), FleetVerdict::Healthy);
    assert!(report.entries()[0].is_healthy());
    assert_eq!(report.entries()[0].code(), "healthy");
    // A loopback adjudicated by the same rule and accepted by the same freshness gate is still
    // distinguishable from a probe, and the report says which bridges rest on it.
    assert_eq!(
        report.loopback_only(),
        vec![&bridge("payments-a")],
        "a healthy loopback is named as loopback evidence"
    );
}

#[test]
fn a_probe_is_not_loopback_evidence() {
    let declared = table(&bridge("payments-a"));
    let report = declared.report(&[probe("payments-a", 200, 400, NOW)], NOW);

    assert_eq!(report.verdict(), FleetVerdict::Healthy);
    assert!(report.loopback_only().is_empty());
    assert_eq!(
        report.entries()[0]
            .measurement()
            .expect("a measurement")
            .origin(),
        Origin::Probe
    );
}

#[test]
fn a_newer_probe_supersedes_an_older_loopback() {
    // The loopback is not kept alive by its origin: the selection rule is newest wins.
    let declared = table(&bridge("payments-a"));
    let report = declared.report(
        &[
            loopback("payments-a", 200, 400, NOW.plus_secs(-5)),
            probe("payments-a", 200, 500, NOW),
        ],
        NOW,
    );
    assert!(report.loopback_only().is_empty());
    assert_eq!(
        report.entries()[0]
            .measurement()
            .expect("a measurement")
            .origin(),
        Origin::Probe
    );
}

#[test]
fn a_loopback_only_healthy_bridge_does_not_cover_an_unmeasured_one() {
    // A whole fleet of loopbacks that answer themselves says nothing about a bridge nobody measured,
    // and the report keeps saying so.
    let first = Declaration::new(
        bridge("payments-a"),
        Endpoint::parse("tcp://bridge.internal:7001").expect("an endpoint"),
        thresholds(),
        Window::from_secs(30),
    );
    let second = Declaration::new(
        bridge("payments-b"),
        Endpoint::parse("tcp://bridge.internal:7002").expect("an endpoint"),
        thresholds(),
        Window::from_secs(30),
    );
    let declared = ProbeTable::new(vec![first, second]).expect("two declarations");

    let report = declared.report(&[loopback("payments-a", 200, 400, NOW)], NOW);
    assert_eq!(report.verdict(), FleetVerdict::NotHealthy);
    assert_eq!(report.entries()[1].code(), "unmeasured");
    assert_eq!(report.not_healthy().len(), 1);
    assert_eq!(report.not_healthy()[0].bridge().as_str(), "payments-b");
}
