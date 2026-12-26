//! The adjudication rule: declared thresholds and a status code, in that order of precedence.
//!
//! Every test here is about one measurement and no fleet: this is the rule the report is built on, and
//! it is checked on its own so that a report failure can never be explained by "the thresholds were a
//! bit off" without one of these failing too.

use bridge_health::{
    Adjudication, BridgeId, Instant, Latency, Level, Measurement, Origin, Refusal, Status,
    Thresholds,
};

fn bridge(name: &str) -> BridgeId {
    BridgeId::parse(name).expect("a bridge identifier")
}

fn thresholds(degrade_ms: u64, offline_ms: u64) -> Thresholds {
    Thresholds::new(
        Latency::from_millis(degrade_ms),
        Latency::from_millis(offline_ms),
    )
    .expect("ordered, non-zero thresholds")
}

fn measurement(name: &str, status: u16, micros: u64) -> Measurement {
    Measurement::probe(
        bridge(name),
        Status::new(status).expect("a status code"),
        Latency::from_micros(micros),
        Instant::from_secs(1_700_000_000),
    )
}

fn level(name: &str, status: u16, micros: u64) -> Level {
    thresholds(20, 200).level(&measurement(name, status, micros))
}

#[test]
fn a_success_inside_the_degrade_threshold_is_healthy() {
    assert_eq!(level("payments-a", 200, 4_000), Level::Healthy);
    assert_eq!(level("payments-a", 204, 19_999), Level::Healthy);
}

#[test]
fn a_success_at_the_degrade_threshold_is_degraded() {
    // Inclusive at the boundary: a measurement exactly at the threshold is already degraded. A
    // boundary that moves between releases is a threshold nobody can plan against.
    assert_eq!(level("payments-a", 200, 20_000), Level::Degraded);
    assert_eq!(level("payments-a", 200, 20_001), Level::Degraded);
}

#[test]
fn a_success_at_the_offline_threshold_is_offline() {
    assert_eq!(level("payments-a", 200, 200_000), Level::Offline);
    assert_eq!(level("payments-a", 200, 199_999), Level::Degraded);
}

#[test]
fn a_slow_success_past_the_offline_threshold_is_offline() {
    assert_eq!(level("payments-a", 200, 5_000_000), Level::Offline);
}

#[test]
fn a_non_success_status_is_offline_however_fast_it_answered() {
    // A fast rejection is not health. The status is checked before the latency, so a one microsecond
    // 503 cannot borrow the speed of its own failure.
    for status in [300, 301, 400, 401, 404, 429, 500, 503, 599] {
        assert_eq!(
            level("payments-a", status, 1),
            Level::Offline,
            "status {status} adjudicated to healthy"
        );
        assert_eq!(
            level("payments-a", status, 1),
            thresholds(20, 200)
                .adjudicate(measurement("payments-a", status, 1))
                .level()
        );
    }
}

#[test]
fn only_a_2xx_status_is_a_success() {
    for status in [200, 201, 204, 226, 299] {
        assert!(
            Status::new(status).expect("a status code").is_success(),
            "status {status} should be a success"
        );
    }
    for status in [100, 199, 300, 304, 400, 500, 599] {
        assert!(
            !Status::new(status).expect("a status code").is_success(),
            "status {status} should not be a success"
        );
    }
}

#[test]
fn a_status_code_outside_the_range_is_refused() {
    for status in [0, 1, 99, 600, 999, u16::MAX] {
        let refusal = Status::new(status).expect_err("not a status code");
        assert_eq!(refusal.code(), "malformed_status");
        match refusal {
            Refusal::MalformedStatus { found } => assert_eq!(found, status),
            other => panic!("expected a malformed status, got {other}"),
        }
    }
}

#[test]
fn the_verdict_carries_the_measurement_it_came_from() {
    let measured = measurement("payments-a", 200, 5_000);
    let verdict = thresholds(20, 200).adjudicate(measured.clone());

    assert_eq!(verdict.level(), Level::Healthy);
    assert!(verdict.is_healthy());
    assert_eq!(verdict.measurement(), &measured);
    assert_eq!(verdict.measurement().bridge().as_str(), "payments-a");
    assert_eq!(verdict.measurement().status().code(), 200);
    assert_eq!(verdict.measurement().latency().micros(), 5_000);
    assert_eq!(
        verdict.measurement().observed_at(),
        Instant::from_secs(1_700_000_000)
    );
    assert_eq!(verdict.measurement().origin(), Origin::Probe);
    assert_eq!(verdict.into_measurement(), measured);
}

#[test]
fn every_level_hands_back_the_measurement_it_judged() {
    let measured = measurement("payments-a", 200, 250_000);
    match thresholds(20, 200).adjudicate(measured.clone()) {
        Adjudication::Offline(carried) => assert_eq!(carried, measured),
        other => panic!("expected an offline verdict, got {other}"),
    }
}

#[test]
fn thresholds_are_data_with_no_default_anywhere() {
    // Nothing in this crate supplies a threshold: the zeros are refused rather than replaced, and a
    // pair with no degraded band is refused rather than silently collapsed.
    let zero = Latency::from_micros(0);
    let one_hundred_ms = Latency::from_millis(100);
    assert_eq!(
        Thresholds::new(zero, one_hundred_ms)
            .expect_err("no default is substituted")
            .code(),
        "malformed_thresholds"
    );
    assert_eq!(
        Thresholds::new(one_hundred_ms, zero)
            .expect_err("no default is substituted")
            .code(),
        "malformed_thresholds"
    );
    let two_hundred_ms = Latency::from_millis(200);
    assert_eq!(
        Thresholds::new(two_hundred_ms, one_hundred_ms)
            .expect_err("the pair is inverted")
            .code(),
        "malformed_thresholds"
    );
    assert_eq!(
        Thresholds::new(one_hundred_ms, one_hundred_ms)
            .expect_err("the pair has no degraded band")
            .code(),
        "malformed_thresholds"
    );
}

#[test]
fn thresholds_keep_what_was_declared() {
    let declared = thresholds(20, 200);
    assert_eq!(declared.degrade_from(), Latency::from_millis(20));
    assert_eq!(declared.offline_from(), Latency::from_millis(200));
    assert!(declared.to_string().contains("degraded at 20000us"));
    // The narrowest legal band is one microsecond wide.
    let narrow = Thresholds::new(Latency::from_micros(1), Latency::from_micros(2))
        .expect("a one microsecond band");
    assert_eq!(
        narrow.level(&Measurement::probe(
            bridge("payments-a"),
            Status::OK,
            Latency::from_micros(1),
            Instant::EPOCH,
        )),
        Level::Degraded
    );
}

#[test]
fn latencies_are_integer_microseconds() {
    assert_eq!(Latency::from_millis(3).micros(), 3_000);
    assert_eq!(Latency::from_millis(3).millis(), 3);
    assert_eq!(Latency::from_micros(3_500).millis(), 3);
    assert_eq!(Latency::from_micros(0).micros(), 0);
    assert!(Latency::from_micros(1) < Latency::from_micros(2));
    assert_eq!(
        Latency::from_millis(u64::MAX).micros(),
        u64::MAX,
        "a millisecond count too large for microseconds saturates rather than wrapping"
    );
}

#[test]
fn levels_are_ordered_from_least_to_most_severe() {
    // The report relies on this to resolve two measurements at one instant; it is stated here so a
    // reordering of the enum cannot change a verdict quietly.
    assert!(Level::Healthy < Level::Degraded);
    assert!(Level::Degraded < Level::Offline);
    assert_eq!(Level::Healthy.max(Level::Offline), Level::Offline);
    assert!(Level::Healthy.is_healthy());
    assert!(!Level::Degraded.is_healthy());
    assert!(!Level::Offline.is_healthy());
    assert_eq!(Level::Degraded.as_str(), "degraded");
}
