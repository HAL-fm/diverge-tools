//! Expiry: a sweep at a supplied instant, and the boundary at exactly the span.
//!
//! The rule is the reference's watchdog (`StartWatchdog`, L259-279) and the sweep it runs
//! (`sweepExpired`, L281-311), rewritten as one call that takes the instant and returns the effects
//! instead of starting a ticker and revoking channels itself.

use stream_session_ledger::{
    AlertCause, AlertLevel, Effect, Error, Instant, Ledger, SessionStatus, StartRequest, Ttl,
};

fn at(secs: i64) -> Instant {
    Instant::from_secs(secs)
}

fn started() -> Ledger {
    Ledger::new()
        .start(&StartRequest::new("s1", "t1", "a1"), at(1_000))
        .expect("an empty ledger accepts a start")
        .ledger
}

fn revoke() -> Effect {
    Effect::Revoke {
        tenant_id: "t1".to_owned(),
        agent_id: "a1".to_owned(),
        session_id: "s1".to_owned(),
    }
}

fn expiry_alert() -> Effect {
    Effect::Alert {
        tenant_id: "t1".to_owned(),
        agent_id: "a1".to_owned(),
        session_id: "s1".to_owned(),
        level: AlertLevel::Warning,
        cause: AlertCause::SessionExpired,
    }
}

// ported: reference StartWatchdog L259-279 with sweepExpired L281-311, rewritten as a sweep at a
// supplied instant - no ticker, no goroutine, and the revoke and alert it performed inline
// (L298-309) returned as effects.
#[test]
fn a_stale_session_is_expired_by_a_sweep() {
    let outcome = started()
        .sweep(at(1_031), Ttl::from_secs(30))
        .expect("a sweep with a positive span");

    assert_eq!(outcome.expired.len(), 1);
    assert_eq!(outcome.expired[0].session_id, "s1");
    assert_eq!(outcome.expired[0].status, SessionStatus::Expired);
    assert_eq!(outcome.effects, vec![revoke(), expiry_alert()]);
    assert_eq!(
        outcome.ledger.get("s1").map(|s| s.status),
        Some(SessionStatus::Expired)
    );
}

// vector: L286 - the test is strictly `now - last > ttl`, so at exactly the span nothing happens and
// one nanosecond later the session expires.
#[test]
fn a_session_exactly_at_its_span_is_left_alone_and_a_nanosecond_later_is_not() {
    let ledger = started();

    let on_the_line = ledger
        .sweep(at(1_030), Ttl::from_secs(30))
        .expect("a sweep at exactly the span");
    assert!(on_the_line.expired.is_empty());
    assert!(on_the_line.effects.is_empty());
    assert_eq!(
        on_the_line.ledger.get("s1").map(|s| s.status),
        Some(SessionStatus::Provisioned)
    );

    let a_nanosecond_later = ledger
        .sweep(Instant::from_parts(1_030, 1), Ttl::from_secs(30))
        .expect("a sweep one nanosecond past the span");
    assert_eq!(a_nanosecond_later.expired.len(), 1);
}

// vector: L285 - only live, provisioned and degraded sessions are eligible, so a closed one is never
// moved and never re-alerted.
#[test]
fn a_closed_session_is_never_expired() {
    let closed = started()
        .end("s1", "media.example/rec/s1.mp4")
        .expect("an end");
    let outcome = closed
        .ledger
        .sweep(at(9_999_999), Ttl::from_secs(30))
        .expect("a sweep far past the span");
    assert!(outcome.expired.is_empty());
    assert!(outcome.effects.is_empty());
    assert_eq!(
        outcome.ledger.get("s1").map(|s| s.status),
        Some(SessionStatus::Closed)
    );
}

// vector: L285 - a live session and a degraded one are both eligible, and a second sweep finds
// nothing left to do.
#[test]
fn a_live_session_and_a_degraded_session_are_both_sweepable() {
    let ledger = Ledger::new()
        .start(&StartRequest::new("s1", "t1", "a1"), at(1_000))
        .expect("a start")
        .ledger
        .start(&StartRequest::new("s2", "t1", "a1"), at(1_000))
        .expect("a second start")
        .ledger;
    let live = ledger
        .heartbeat(
            "s1",
            &stream_session_ledger::Telemetry::new(30.0, 0),
            at(1_010),
        )
        .expect("a healthy heartbeat");
    let degraded = live
        .ledger
        .heartbeat(
            "s2",
            &stream_session_ledger::Telemetry::new(2.0, 0),
            at(1_010),
        )
        .expect("a degraded heartbeat");
    assert_eq!(
        degraded.ledger.get("s2").map(|s| s.status),
        Some(SessionStatus::Degraded)
    );

    let once = degraded
        .ledger
        .sweep(at(1_041), Ttl::from_secs(30))
        .expect("a sweep");
    let ids: Vec<&str> = once
        .expired
        .iter()
        .map(|session| session.session_id.as_str())
        .collect();
    assert_eq!(ids, ["s1", "s2"]);

    let twice = once
        .ledger
        .sweep(at(1_100), Ttl::from_secs(30))
        .expect("a second sweep");
    assert!(twice.expired.is_empty());
    assert!(twice.effects.is_empty());
}

// gotcha 7: the reference's watchdog turned a non-positive span into thirty seconds (L260-262) while
// its own sweep, called directly with a negative span, expired a session of age zero. A span is
// unsigned here, so a negative one cannot be written down; a zero one is refused.
#[test]
fn a_zero_span_is_refused() {
    let error = started()
        .sweep(at(1_000), Ttl::from_nanos(0))
        .expect_err("a span of no time");
    assert_eq!(error, Error::TtlNotPositive);
    assert_eq!(error.code(), "ttl_not_positive");
    assert_eq!(error.to_string(), "a ttl must be positive");

    // And the reference's fallback is a value the caller applies, never one the sweep picks.
    assert_eq!(Ttl::DEFAULT, Ttl::from_secs(30));
    assert_eq!(Ttl::DEFAULT.nanos(), 30_000_000_000);
}

// A sweep that expires nothing is the common answer, and it changes nothing.
#[test]
fn a_sweep_that_expires_nothing_leaves_the_ledger_untouched() {
    let ledger = started();
    let outcome = ledger
        .sweep(at(1_000), Ttl::from_secs(30))
        .expect("a sweep");
    assert_eq!(outcome.ledger, ledger);
}

// Determinism of a sweep: sessions are visited in session-id order, so the effects do not depend on
// the order the sessions were inserted.
#[test]
fn accumulated_effects_are_ordered_by_session_id_not_by_insertion() {
    let forwards = Ledger::new()
        .start(&StartRequest::new("s1", "t1", "a1"), at(1_000))
        .expect("a start")
        .ledger
        .start(&StartRequest::new("s2", "t1", "a1"), at(1_000))
        .expect("a second start")
        .ledger;
    let backwards = Ledger::new()
        .start(&StartRequest::new("s2", "t1", "a1"), at(1_000))
        .expect("a start")
        .ledger
        .start(&StartRequest::new("s1", "t1", "a1"), at(1_000))
        .expect("a second start")
        .ledger;

    let first = forwards
        .sweep(at(1_031), Ttl::from_secs(30))
        .expect("a sweep");
    let second = backwards
        .sweep(at(1_031), Ttl::from_secs(30))
        .expect("a sweep");
    assert_eq!(first, second);

    let kinds: Vec<(&str, &str)> = first
        .effects
        .iter()
        .map(|effect| (effect.kind(), effect.session_id()))
        .collect();
    assert_eq!(
        kinds,
        [
            ("revoke", "s1"),
            ("alert", "s1"),
            ("revoke", "s2"),
            ("alert", "s2"),
        ]
    );
}

// Checked arithmetic: an instant at the far end of the range cannot overflow the comparison, in
// either direction.
#[test]
fn extreme_instants_do_not_overflow_the_comparison() {
    let early = Ledger::new()
        .start(
            &StartRequest::new("s1", "t1", "a1"),
            Instant::from_secs(i64::MIN),
        )
        .expect("a start at the bottom of the range")
        .ledger;
    let expired = early
        .sweep(Instant::from_secs(i64::MAX), Ttl::from_secs(30))
        .expect("a sweep at the top of the range");
    assert_eq!(expired.expired.len(), 1);

    // The other way round the age is negative, so nothing is stale: no wrap, no expiry.
    let late = Ledger::new()
        .start(
            &StartRequest::new("s1", "t1", "a1"),
            Instant::from_secs(i64::MAX),
        )
        .expect("a start at the top of the range")
        .ledger;
    let fresh = late
        .sweep(Instant::from_secs(i64::MIN), Ttl::from_secs(30))
        .expect("a sweep at the bottom of the range");
    assert!(fresh.expired.is_empty());
}
