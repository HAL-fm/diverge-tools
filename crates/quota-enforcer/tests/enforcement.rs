//! The ported test cases, at the seam.
//!
//! Every case below comes from `pkg/quota/quota_test.go` or `pkg/server/webhooks_quota_test.go`, named on
//! the test it was ported from. The webhook tests asserted HTTP statuses; the port carries their
//! *assertions* rather than their plumbing: a cap breach is a limit refusal and a context problem is not,
//! which is the 429-vs-422 split the webhook encoded, and a refusal returned before the reconciler is a
//! refusal a caller cannot have acted on.

use std::time::Duration;

use quota_enforcer::{Context, Enforcer, Kind, Metric, Refusal, TierLimits, Timestamp};

const NOW: &str = "2026-01-01T00:00:00Z";
const FIVE_MINUTES: Duration = Duration::from_secs(300);
const FIVE_GB: i64 = 5 * 1024 * 1024 * 1024;

fn now() -> Timestamp {
    Timestamp::parse_rfc3339(NOW).expect("the pinned instant")
}

fn at(offset_seconds: i64) -> String {
    Timestamp::from_secs(now().secs() + offset_seconds).to_string()
}

fn enforcer() -> Enforcer {
    Enforcer::new(FIVE_MINUTES, None)
}

fn context(tier: &str, metrics: &[(&str, Metric)]) -> Context {
    let mut context = Context::new("tenant-1", tier);
    context.as_of = at(0);
    for (name, metric) in metrics {
        context = context.with(*name, metric.clone());
    }
    context
}

fn channels(value: f64, as_of: &str) -> Metric {
    Metric::new(value, "channels", as_of)
}

// ported: pkg/quota/quota_test.go::TestResourceMetricValidation::ValidMetric
#[test]
fn a_fresh_reading_validates_and_is_not_stale() {
    let metric = Metric::new(1024.0, "bytes", at(0));
    let check = metric
        .check("storage", Some(Kind::Storage), FIVE_MINUTES, now())
        .expect("a valid reading");
    assert!(!check.stale);
}

// ported: pkg/quota/quota_test.go::TestResourceMetricValidation::RejectsMissingUnit
#[test]
fn a_reading_without_a_unit_is_refused() {
    let metric = Metric::new(1024.0, "", at(0));
    assert_eq!(
        metric.check("storage", Some(Kind::Storage), FIVE_MINUTES, now()),
        Err(Refusal::MissingUnit {
            metric: "storage".to_owned()
        })
    );
}

// ported: pkg/quota/quota_test.go::TestResourceMetricValidation::RejectsMissingAsOf
#[test]
fn a_reading_without_a_timestamp_is_refused() {
    let metric = Metric::new(1024.0, "bytes", "");
    assert_eq!(
        metric.check("storage", Some(Kind::Storage), FIVE_MINUTES, now()),
        Err(Refusal::MissingAsOf {
            metric: "storage".to_owned()
        })
    );
}

// ported: pkg/quota/quota_test.go::TestResourceMetricValidation::RejectsInvalidAsOf
#[test]
fn an_unreadable_timestamp_is_refused() {
    let metric = Metric::new(1024.0, "bytes", "not-a-timestamp");
    match metric.check("storage", Some(Kind::Storage), FIVE_MINUTES, now()) {
        Err(Refusal::InvalidAsOf { metric, as_of, .. }) => {
            assert_eq!(metric, "storage");
            assert_eq!(as_of, "not-a-timestamp");
        }
        other => panic!("expected an invalid asOf, got {other:?}"),
    }
}

// ported: pkg/quota/quota_test.go::TestResourceMetricValidation::FlagsStaleMetric
#[test]
fn a_stale_reading_is_flagged_without_being_an_error_at_this_layer() {
    let stale = Metric::new(5.0, "channels", at(-600));
    let check = stale
        .check("channels", Some(Kind::Channels), FIVE_MINUTES, now())
        .expect("staleness is not an error here");
    assert!(check.stale);
}

// ported: pkg/quota/quota_test.go::TestEnforcerStalenessAndOutage::FailClosedOnUnknownOutage
#[test]
fn an_outage_is_refused_rather_than_read_as_zero() {
    let mut context = context("free", &[("channels", channels(0.0, &at(0)))]);
    context.unknown = true;
    match enforcer().evaluate_channels(Some(&context), 1, now()) {
        Err(refusal @ Refusal::UnknownContext { .. }) => {
            assert_eq!(refusal.code(), "unknown_context");
            assert_eq!(refusal.tenant(), Some("tenant-1"));
            assert!(!refusal.is_limit_refusal());
        }
        other => panic!("expected an outage refusal, got {other:?}"),
    }
}

// ported: pkg/quota/quota_test.go::TestEnforcerStalenessAndOutage::FailClosedOnStaleContext
#[test]
fn a_stale_context_is_refused() {
    let context = context("free", &[("channels", channels(1.0, &at(-900)))]);
    match enforcer().evaluate_channels(Some(&context), 1, now()) {
        Err(refusal @ Refusal::Stale { .. }) => {
            assert_eq!(refusal.code(), "stale_context");
            assert_eq!(refusal.metric(), Some("channels"));
            assert!(!refusal.is_limit_refusal());
        }
        other => panic!("expected a stale refusal, got {other:?}"),
    }
}

// ported: pkg/quota/quota_test.go::TestTierBoundaryEnforcement::TenantAtBoundary_Passes
#[test]
fn a_tenant_at_the_boundary_passes() {
    let context = context("free", &[("channels", channels(1.0, &at(0)))]);
    assert_eq!(
        enforcer().evaluate_channels(Some(&context), 1, now()),
        Ok(())
    );
}

// ported: pkg/quota/quota_test.go::TestTierBoundaryEnforcement::TenantAboveBoundary_TypedRefusal
#[test]
fn a_tenant_above_the_boundary_gets_a_typed_refusal_naming_the_metric_and_the_cap() {
    let context = context("free", &[("channels", channels(1.0, &at(0)))]);
    let refusal = enforcer()
        .evaluate_channels(Some(&context), 2, now())
        .expect_err("a limit refusal");
    assert_eq!(refusal.tenant(), Some("tenant-1"));
    assert_eq!(refusal.code(), "tier_limit_exceeded");
    assert!(refusal.is_limit_refusal(), "a cap breach is the 429 case");
    match &refusal {
        Refusal::LimitExceeded {
            metric,
            limit,
            current,
            ..
        } => {
            assert_eq!(*metric, "channels");
            assert_eq!(*limit, 1);
            assert!((current - 2.0).abs() < f64::EPSILON);
        }
        other => panic!("expected a limit refusal, got {other:?}"),
    }
}

// ported: pkg/quota/quota_test.go::TestTierBoundaryEnforcement::StorageTierEnforcement
#[test]
fn storage_is_enforced_against_the_tier_cap() {
    let context = context(
        "starter",
        &[(
            "storage",
            Metric::new(FIVE_GB as f64 - 1000.0, "bytes", at(0)),
        )],
    );
    assert_eq!(
        enforcer().evaluate_storage(Some(&context), 500, now()),
        Ok(())
    );
    match enforcer().evaluate_storage(Some(&context), 2000, now()) {
        Err(Refusal::LimitExceeded { metric, limit, .. }) => {
            assert_eq!(metric, "storage");
            assert_eq!(limit, FIVE_GB);
        }
        other => panic!("expected a storage refusal, got {other:?}"),
    }
}

// --- from the webhook tests ------------------------------------------------

// ported: pkg/server/webhooks_quota_test.go::TestWebhooksQuotaEnforcement_HotPath::TenantAtBoundary_Passes
#[test]
fn a_channel_event_at_the_boundary_is_allowed_through() {
    let context = context("free", &[("channels", channels(1.0, &at(0)))]);
    // The webhook answered 202 and called the reconciler once. At this seam the assertion is that the
    // decision is "no refusal", so a caller acts.
    assert_eq!(
        enforcer().evaluate_channels(Some(&context), 1, now()),
        Ok(())
    );
}

// ported: pkg/server/webhooks_quota_test.go::TestWebhooksQuotaEnforcement_HotPath::TenantAboveBoundary_429TypedRefusal
#[test]
fn a_channel_event_above_the_boundary_is_a_limit_refusal_before_any_downstream_call() {
    let context = context("free", &[("channels", channels(1.0, &at(0)))]);
    let refusal = enforcer()
        .evaluate_channels(Some(&context), 2, now())
        .expect_err("a refusal");
    // 429 in the webhook: the caller reads the details block and does not reconcile.
    assert!(refusal.is_limit_refusal());
    match refusal {
        Refusal::LimitExceeded {
            tenant,
            tier,
            metric,
            current,
            limit,
            unit,
        } => {
            assert_eq!(tenant, "tenant-1");
            assert_eq!(tier, "free");
            assert_eq!(metric, "channels");
            assert!((current - 2.0).abs() < f64::EPSILON);
            assert_eq!(limit, 1);
            assert_eq!(unit, "channels");
        }
        other => panic!("expected a limit refusal, got {other:?}"),
    }
}

// ported: pkg/server/webhooks_quota_test.go::TestWebhooksQuotaEnforcement_HotPath::StorageTierLimit_429TypedRefusal
#[test]
fn a_storage_event_over_the_cap_is_a_limit_refusal() {
    let context = context(
        "starter",
        &[("storage", Metric::new(5_000_000_000.0, "bytes", at(0)))],
    );
    let refusal = enforcer()
        .evaluate_storage(Some(&context), 500_000_000, now())
        .expect_err("a refusal");
    assert!(refusal.is_limit_refusal());
    assert_eq!(refusal.metric(), Some("storage"));
}

// ported: pkg/server/webhooks_quota_test.go::TestWebhooksQuotaEnforcement_HotPath::MissingMetricUnit_422Refusal
#[test]
fn a_metric_without_a_unit_is_not_a_limit_refusal() {
    let context = context("free", &[("channels", Metric::new(1.0, "", at(0)))]);
    let refusal = enforcer()
        .evaluate_channels(Some(&context), 1, now())
        .expect_err("a refusal");
    // 422 in the webhook: refused, but not as a cap breach.
    assert!(!refusal.is_limit_refusal());
    assert_eq!(refusal.code(), "missing_unit");
}

// ported: pkg/server/webhooks_quota_test.go::TestWebhooksQuotaEnforcement_HotPath::StaleContext_422Refusal
#[test]
fn a_stale_context_is_not_a_limit_refusal() {
    let context = context("free", &[("channels", channels(1.0, &at(-1200)))]);
    let refusal = enforcer()
        .evaluate_channels(Some(&context), 1, now())
        .expect_err("a refusal");
    assert!(!refusal.is_limit_refusal());
    assert_eq!(refusal.code(), "stale_context");
}

// ported: pkg/server/webhooks_quota_test.go::TestWebhooksQuotaEnforcement_HotPath::TelemetryOutageUnknown_422FailClosed
#[test]
fn an_outage_on_the_hot_path_is_refused_before_any_downstream_call() {
    let mut context = context("free", &[("channels", channels(0.0, &at(0)))]);
    context.unknown = true;
    let refusal = enforcer()
        .evaluate_channels(Some(&context), 1, now())
        .expect_err("a refusal");
    assert!(!refusal.is_limit_refusal());
    assert_eq!(refusal.code(), "unknown_context");
}

// --- boundaries the reference's tests did not reach -----------------------

#[test]
fn the_staleness_boundary_is_strict() {
    let enforcer = enforcer();
    let exactly = context("free", &[("channels", channels(1.0, &at(-300)))]);
    assert_eq!(enforcer.validate(Some(&exactly), now()), Ok(()));

    let one_second_past = context("free", &[("channels", channels(1.0, &at(-301)))]);
    assert_eq!(
        enforcer
            .validate(Some(&one_second_past), now())
            .map_err(|r| r.code()),
        Err("stale_context")
    );
}

#[test]
fn a_timestamp_a_nanosecond_past_the_bound_is_stale() {
    // Seconds precision cannot express this boundary; the parser accepts a fraction, so the boundary is
    // tested where it actually falls.
    let fresh = Metric::new(1.0, "channels", "2025-12-31T23:55:00.000000001Z");
    assert!(
        !fresh
            .check("channels", Some(Kind::Channels), FIVE_MINUTES, now())
            .expect("a reading")
            .stale
    );
    let stale = Metric::new(1.0, "channels", "2025-12-31T23:54:59.999999999Z");
    assert!(
        stale
            .check("channels", Some(Kind::Channels), FIVE_MINUTES, now())
            .expect("a reading")
            .stale
    );
}

#[test]
fn the_cap_boundary_is_strict_and_truncating() {
    let enforcer = enforcer();
    let at_cap = context("free", &[("channels", channels(1.0, &at(0)))]);
    assert_eq!(enforcer.evaluate_channels(Some(&at_cap), 1, now()), Ok(()));
    assert_eq!(
        enforcer
            .evaluate_channels(Some(&at_cap), 2, now())
            .map_err(|r| r.code()),
        Err("tier_limit_exceeded")
    );

    // A reading of 1.9 truncates toward zero against a cap of 1, as the reference's `int64` cast did.
    let fractional = context("free", &[("channels", channels(1.9, &at(0)))]);
    assert_eq!(
        enforcer.evaluate_channels(Some(&fractional), 0, now()),
        Ok(())
    );
    // And storage exactly at the cap passes while one byte more does not.
    let full = context(
        "starter",
        &[("storage", Metric::new(FIVE_GB as f64, "bytes", at(0)))],
    );
    assert_eq!(enforcer.evaluate_storage(Some(&full), 0, now()), Ok(()));
    assert_eq!(
        enforcer
            .evaluate_storage(Some(&full), 1, now())
            .map_err(|r| r.code()),
        Err("tier_limit_exceeded")
    );
}

#[test]
fn a_future_timestamp_is_fresh() {
    // Clock skew: a producer whose clock runs fast must not have its readings refused, and the reference
    // accepted them. The cost is that a wildly future timestamp never expires, which the docs state.
    let enforcer = enforcer();
    for ahead in [1, 60, 86_400] {
        let context = context("free", &[("channels", channels(1.0, &at(ahead)))]);
        assert_eq!(
            enforcer.validate(Some(&context), now()),
            Ok(()),
            "{ahead}s ahead"
        );
    }
}

#[test]
fn a_negative_request_is_refused() {
    let context = context("free", &[("channels", channels(1.0, &at(0)))]);
    assert_eq!(
        enforcer()
            .evaluate_channels(Some(&context), -3, now())
            .map_err(|r| r.code()),
        Err("invalid_value")
    );
    assert_eq!(
        enforcer()
            .evaluate_storage(Some(&context), -1, now())
            .map_err(|r| r.code()),
        Err("invalid_value")
    );
}

#[test]
fn every_refusal_carries_a_stable_code() {
    // The codes are the contract a consumer routes on; a rename is a breaking change, so they are pinned.
    let refusals = [
        (Refusal::MissingUnit { metric: "m".into() }, "missing_unit"),
        (Refusal::MissingAsOf { metric: "m".into() }, "missing_as_of"),
        (
            Refusal::InvalidAsOf {
                metric: "m".into(),
                as_of: "x".into(),
                problem: "p",
            },
            "invalid_as_of",
        ),
        (
            Refusal::Stale {
                metric: "m".into(),
                as_of: "x".into(),
                max_staleness: FIVE_MINUTES,
            },
            "stale_context",
        ),
        (
            Refusal::UnknownContext { tenant: "t".into() },
            "unknown_context",
        ),
        (
            Refusal::MissingTelemetry {
                tenant: "t".into(),
                metric: "m".into(),
            },
            "missing_telemetry",
        ),
        (
            Refusal::InvalidValue {
                metric: "m".into(),
                value: "NaN".into(),
            },
            "invalid_value",
        ),
        (
            Refusal::UnitMismatch {
                metric: "m".into(),
                expected: "channels",
                found: "tokens".into(),
            },
            "unit_mismatch",
        ),
        (
            Refusal::NoLimitsForTier {
                tier: "gold".into(),
            },
            "no_limits_for_tier",
        ),
        (
            Refusal::LimitExceeded {
                tenant: "t".into(),
                tier: "free".into(),
                metric: "channels",
                current: 2.0,
                limit: 1,
                unit: "channels",
            },
            "tier_limit_exceeded",
        ),
    ];
    for (refusal, expected) in refusals {
        assert_eq!(refusal.code(), expected);
        assert!(!refusal.to_string().is_empty(), "{expected} has no message");
    }
}

#[test]
fn the_baseline_table_is_the_reference_table() {
    let table = quota_enforcer::TierTable::baseline();
    assert_eq!(
        table.get("free"),
        Some(TierLimits {
            max_channels: 1,
            max_storage: 500 * 1024 * 1024,
            max_streams: 1
        })
    );
    assert_eq!(
        table.get("starter"),
        Some(TierLimits {
            max_channels: 3,
            max_storage: FIVE_GB,
            max_streams: 3
        })
    );
    assert_eq!(
        table.get("pro"),
        Some(TierLimits {
            max_channels: 10,
            max_storage: 50 * 1024 * 1024 * 1024,
            max_streams: 10
        })
    );
    assert_eq!(
        table.get("enterprise"),
        Some(TierLimits {
            max_channels: 100,
            max_storage: 1024 * 1024 * 1024 * 1024,
            max_streams: 100
        })
    );
    assert_eq!(table.names().count(), 4);
}
