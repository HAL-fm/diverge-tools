//! The port against the reference's own answers.
//!
//! `scripts/ref-quota` carries the reference package byte-for-byte and runs a fixed table of cases through
//! it at a pinned instant. `tests/vectors/reference.json` is that run. Each `check` below names the case,
//! the answer the **reference** gave (asserted against the file, so a regenerated vector that changes is a
//! test failure rather than a silently updated expectation) and the answer the **port** gives, so every
//! deliberate divergence is visible on one line.
//!
//! Regenerate with:
//!     cd scripts/ref-quota && go run . > ../../crates/quota-enforcer/tests/vectors/reference.json

use std::collections::BTreeMap;
use std::time::Duration;

use quota_enforcer::{Context, Enforcer, Metric, Refusal, TierTable, Timestamp};

const NOW: &str = "2026-01-01T00:00:00Z";

fn vectors() -> BTreeMap<String, String> {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/vectors/reference.json");
    let text = std::fs::read_to_string(path).expect("the reference vectors");
    let value: serde_json::Value = serde_json::from_str(&text).expect("valid json");
    let cases = value["cases"].as_array().expect("a case list");
    cases
        .iter()
        .map(|case| {
            (
                case["case"].as_str().expect("a name").to_owned(),
                case["outcome"].as_str().expect("an outcome").to_owned(),
            )
        })
        .collect()
}

fn now() -> Timestamp {
    Timestamp::parse_rfc3339(NOW).expect("the pinned instant")
}

fn enforcer() -> Enforcer {
    Enforcer::new(Duration::from_secs(300), None)
}

fn at(offset_seconds: i64) -> String {
    Timestamp::from_secs(now().secs() + offset_seconds).to_string()
}

fn code(result: Result<(), Refusal>) -> String {
    match result {
        Ok(()) => "ok".to_owned(),
        Err(refusal) => refusal.code().to_owned(),
    }
}

/// Assert the reference's recorded answer and the port's answer for one case.
fn check(reference: &BTreeMap<String, String>, case: &str, recorded: &str, port: &str) {
    let found = reference
        .get(case)
        .unwrap_or_else(|| panic!("the reference has no case {case:?}"));
    assert_eq!(found, recorded, "the reference's answer for {case} moved");
    assert_eq!(
        port, recorded,
        "the port disagrees with the reference on {case}"
    );
}

/// Assert that the port deliberately diverges: the reference's recorded answer and the port's are different.
fn diverges(
    reference: &BTreeMap<String, String>,
    case: &str,
    recorded: &str,
    port: &str,
    why: &str,
) {
    let found = reference
        .get(case)
        .unwrap_or_else(|| panic!("the reference has no case {case:?}"));
    assert_eq!(found, recorded, "the reference's answer for {case} moved");
    assert_ne!(port, recorded, "{case} no longer diverges: {why}");
}

fn context(tier: &str, metrics: &[(&str, Metric)]) -> Context {
    let mut context = Context::new("tenant-1", tier);
    context.as_of = at(0);
    for (name, metric) in metrics {
        context = context.with(*name, metric.clone());
    }
    context
}

fn channels(value: f64, unit: &str, as_of: &str) -> Metric {
    Metric::new(value, unit, as_of)
}

#[test]
fn the_port_reproduces_the_reference_case_for_case() {
    let reference = vectors();
    let enforcer = enforcer();

    // --- a reading's shape --------------------------------------------------
    let fresh = context("free", &[("channels", channels(1.0, "channels", &at(0)))]);
    check(
        &reference,
        "valid_metric",
        "ok",
        &code(enforcer.validate(Some(&fresh), now())),
    );
    let no_unit = context("free", &[("channels", channels(1.0, "", &at(0)))]);
    check(
        &reference,
        "missing_unit",
        "missing_unit",
        &code(enforcer.validate(Some(&no_unit), now())),
    );
    let no_as_of = context("free", &[("channels", channels(1.0, "channels", ""))]);
    check(
        &reference,
        "missing_as_of",
        "missing_as_of",
        &code(enforcer.validate(Some(&no_as_of), now())),
    );
    let bad_as_of = context(
        "free",
        &[("channels", channels(1.0, "channels", "not-a-timestamp"))],
    );
    check(
        &reference,
        "invalid_as_of",
        "invalid_as_of",
        &code(enforcer.validate(Some(&bad_as_of), now())),
    );

    // --- staleness ----------------------------------------------------------
    let stale = context(
        "free",
        &[("channels", channels(1.0, "channels", &at(-600)))],
    );
    check(
        &reference,
        "stale_metric",
        "stale_context",
        &code(enforcer.validate(Some(&stale), now())),
    );
    let exactly = context(
        "free",
        &[("channels", channels(1.0, "channels", &at(-300)))],
    );
    check(
        &reference,
        "stale_at_exact_bound",
        "ok",
        &code(enforcer.validate(Some(&exactly), now())),
    );
    let past = context(
        "free",
        &[(
            "channels",
            channels(1.0, "channels", "2025-12-31T23:54:59.999999999Z"),
        )],
    );
    check(
        &reference,
        "stale_one_nanosecond_past",
        "stale_context",
        &code(enforcer.validate(Some(&past), now())),
    );
    let future = context(
        "free",
        &[("channels", channels(1.0, "channels", &at(3600)))],
    );
    check(
        &reference,
        "future_timestamp",
        "ok",
        &code(enforcer.validate(Some(&future), now())),
    );

    // --- outage and a missing context --------------------------------------
    let mut outage = context("free", &[("channels", channels(0.0, "channels", &at(0)))]);
    outage.unknown = true;
    check(
        &reference,
        "outage_unknown",
        "unknown_context",
        &code(enforcer.evaluate_channels(Some(&outage), 1, now())),
    );
    check(
        &reference,
        "nil_context",
        "ok",
        &code(enforcer.validate(None, now())),
    );
    let no_metrics = context("free", &[]);
    check(
        &reference,
        "nil_metrics",
        "ok",
        &code(enforcer.validate(Some(&no_metrics), now())),
    );

    // --- a missing reading --------------------------------------------------
    // The reference reads a missing reading as zero. This port refuses, because "no telemetry" and
    // "nothing used" are different facts and only one of them is safe to act on.
    diverges(
        &reference,
        "missing_reading_channels",
        "ok",
        &code(enforcer.evaluate_channels(Some(&no_metrics), 0, now())),
        "a missing reading used to read as zero",
    );
    diverges(
        &reference,
        "missing_reading_storage",
        "ok",
        &code(enforcer.evaluate_storage(Some(&no_metrics), 1_000_000, now())),
        "a missing storage reading used to read as zero bytes",
    );

    // --- caps ---------------------------------------------------------------
    let at_cap = context("free", &[("channels", channels(1.0, "channels", &at(0)))]);
    check(
        &reference,
        "channels_at_cap",
        "ok",
        &code(enforcer.evaluate_channels(Some(&at_cap), 1, now())),
    );
    check(
        &reference,
        "channels_above_cap",
        "tier_limit_exceeded",
        &code(enforcer.evaluate_channels(Some(&at_cap), 2, now())),
    );
    let fractional_reading = context("free", &[("channels", channels(1.9, "channels", &at(0)))]);
    check(
        &reference,
        "reading_truncated",
        "ok",
        &code(enforcer.evaluate_channels(Some(&fractional_reading), 0, now())),
    );
    check(
        &reference,
        "channels_fractional_1_9",
        "ok",
        &code(enforcer.evaluate_channels(Some(&at_cap), 1, now())),
    );
    let over = context("free", &[("channels", channels(5.0, "channels", &at(0)))]);
    check(
        &reference,
        "channels_from_reading",
        "tier_limit_exceeded",
        &code(enforcer.evaluate_channels(Some(&over), 0, now())),
    );

    let five_gb: i64 = 5 * 1024 * 1024 * 1024;
    let near = context(
        "starter",
        &[(
            "storage",
            channels(five_gb as f64 - 1000.0, "bytes", &at(0)),
        )],
    );
    check(
        &reference,
        "storage_under_cap",
        "ok",
        &code(enforcer.evaluate_storage(Some(&near), 500, now())),
    );
    check(
        &reference,
        "storage_over_cap",
        "tier_limit_exceeded",
        &code(enforcer.evaluate_storage(Some(&near), 2000, now())),
    );
    let exactly_full = context(
        "starter",
        &[("storage", channels(five_gb as f64, "bytes", &at(0)))],
    );
    check(
        &reference,
        "storage_exactly_at_cap",
        "ok",
        &code(enforcer.evaluate_storage(Some(&exactly_full), 0, now())),
    );

    let unknown_tier = context(
        "platinum",
        &[("channels", channels(1.0, "channels", &at(0)))],
    );
    check(
        &reference,
        "unknown_tier",
        "no_limits_for_tier",
        &code(enforcer.evaluate_channels(Some(&unknown_tier), 1, now())),
    );
    let empty_tier = context("", &[("channels", channels(1.0, "channels", &at(0)))]);
    check(
        &reference,
        "empty_tier_is_free",
        "tier_limit_exceeded",
        &code(enforcer.evaluate_channels(Some(&empty_tier), 2, now())),
    );

    // --- values the reference does not guard --------------------------------
    let negative = context("free", &[("channels", channels(-5.0, "channels", &at(0)))]);
    diverges(
        &reference,
        "negative_reading",
        "ok",
        &code(enforcer.evaluate_channels(Some(&negative), 0, now())),
        "a negative reading used to pass every cap",
    );
    diverges(
        &reference,
        "negative_request",
        "ok",
        &code(enforcer.evaluate_channels(Some(&at_cap), -3, now())),
        "a negative request used to be below every cap",
    );
    let nan = context(
        "free",
        &[("channels", channels(f64::NAN, "channels", &at(0)))],
    );
    diverges(
        &reference,
        "nan_reading",
        "ok",
        &code(enforcer.evaluate_channels(Some(&nan), 0, now())),
        "int64(NaN) is zero on the reference's platform",
    );
    let infinite = context(
        "free",
        &[("channels", channels(f64::INFINITY, "channels", &at(0)))],
    );
    diverges(
        &reference,
        "infinite_reading",
        "ok",
        &code(enforcer.evaluate_channels(Some(&infinite), 0, now())),
        "the reference never checked for infinity",
    );

    // --- the generic dispatcher --------------------------------------------
    check(
        &reference,
        "evaluate_channels",
        "tier_limit_exceeded",
        &code(enforcer.evaluate(Some(&at_cap), "channels", 2.0, now())),
    );
    let streams = context("free", &[("streams", channels(99.0, "streams", &at(0)))]);
    diverges(
        &reference,
        "evaluate_streams",
        "ok",
        &code(enforcer.evaluate(Some(&streams), "streams", 99.0, now())),
        "the reference's dispatcher had no case for a stream cap its table carried",
    );
    check(
        &reference,
        "evaluate_unknown_metric",
        "ok",
        &code(enforcer.evaluate(Some(&at_cap), "tokens", 1e9, now())),
    );
}

#[test]
fn a_unit_that_is_not_the_metrics_own_is_refused() {
    // The reference accepted any non-empty unit, so one channel counted as one "token".
    let reference = vectors();
    let mismatched = context("free", &[("channels", channels(1.0, "tokens", &at(0)))]);
    diverges(
        &reference,
        "unit_mismatch",
        "ok",
        &code(enforcer().validate(Some(&mismatched), now())),
        "any non-empty unit used to pass",
    );
    assert!(matches!(
        enforcer().validate(Some(&mismatched), now()),
        Err(Refusal::UnitMismatch {
            expected: "channels",
            ..
        })
    ));
}

#[test]
fn the_vector_file_covers_every_case_the_harness_runs() {
    // A case added to the harness without a line above would be a vector nobody graded.
    let reference = vectors();
    assert_eq!(
        reference.len(),
        31,
        "the harness's case count moved: {reference:?}"
    );
    for required in [
        "valid_metric",
        "missing_unit",
        "stale_metric",
        "stale_at_exact_bound",
        "outage_unknown",
        "channels_above_cap",
        "storage_over_cap",
        "unknown_tier",
    ] {
        assert!(reference.contains_key(required), "{required} is missing");
    }
}

#[test]
fn the_tier_table_is_data_not_a_constant() {
    // Contract: the tier table is injectable. A deployment that sells a different tier shape supplies it.
    let table = TierTable::new([
        (
            "free",
            quota_enforcer::TierLimits {
                max_channels: 1,
                max_storage: 1024,
                max_streams: 1,
            },
        ),
        (
            "gold",
            quota_enforcer::TierLimits {
                max_channels: 7,
                max_storage: 4096,
                max_streams: 7,
            },
        ),
    ]);
    let enforcer = Enforcer::new(Duration::from_secs(300), Some(table.clone()));
    assert_eq!(enforcer.tiers(), &table);
    assert_eq!(table.get("gold").map(|limits| limits.max_channels), Some(7));
    assert_eq!(table.get("enterprise"), None);
    assert_eq!(
        table.names().collect::<Vec<_>>(),
        vec!["free".to_owned(), "gold".to_owned()]
    );

    let gold = context("gold", &[("channels", channels(7.0, "channels", &at(0)))]);
    assert_eq!(
        code(enforcer.evaluate_channels(Some(&gold), 7, now())),
        "ok"
    );
    assert_eq!(
        code(enforcer.evaluate_channels(Some(&gold), 8, now())),
        "tier_limit_exceeded"
    );
    // The baseline tiers are not in this table, so a tenant on one is refused rather than defaulted.
    let enterprise = context(
        "enterprise",
        &[("channels", channels(1.0, "channels", &at(0)))],
    );
    assert_eq!(
        code(enforcer.evaluate_channels(Some(&enterprise), 1, now())),
        "no_limits_for_tier"
    );
}

#[test]
fn a_zero_staleness_bound_defaults_to_five_minutes() {
    let enforcer = Enforcer::new(Duration::ZERO, None);
    assert_eq!(enforcer.max_staleness(), Duration::from_secs(300));
    let six_minutes = context(
        "free",
        &[("channels", channels(1.0, "channels", &at(-360)))],
    );
    assert_eq!(
        code(enforcer.validate(Some(&six_minutes), now())),
        "stale_context"
    );
}
