//! Ending a session: the close, the recording location, and the two cases the reference allowed.
//!
//! The rule is the reference's `EndSession` (L193-232).

use stream_session_ledger::{
    AlertCause, AlertLevel, Effect, Error, Instant, Ledger, SessionStatus, StartRequest, Telemetry,
    Ttl,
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

// ported: reference EndSession L193-232 - the close, the location, and the three side effects the
// reference performed inline (L211, L217, L226).
#[test]
fn an_end_closes_the_session_and_keeps_the_named_location() {
    let live = started()
        .heartbeat("s1", &Telemetry::new(30.0, 0), at(1_010))
        .expect("a healthy heartbeat");
    let outcome = live
        .ledger
        .end("s1", "media.example/rec/s1.mp4")
        .expect("an end on a live session");

    assert_eq!(outcome.session.status, SessionStatus::Closed);
    assert_eq!(
        outcome.session.recording_uri.as_deref(),
        Some("media.example/rec/s1.mp4")
    );
    assert_eq!(
        outcome.effects,
        vec![
            Effect::Archive {
                tenant_id: "t1".to_owned(),
                agent_id: "a1".to_owned(),
                session_id: "s1".to_owned(),
                recording_uri: Some("media.example/rec/s1.mp4".to_owned()),
            },
            Effect::Revoke {
                tenant_id: "t1".to_owned(),
                agent_id: "a1".to_owned(),
                session_id: "s1".to_owned(),
            },
            Effect::Alert {
                tenant_id: "t1".to_owned(),
                agent_id: "a1".to_owned(),
                session_id: "s1".to_owned(),
                level: AlertLevel::Info,
                cause: AlertCause::SessionEnded,
            },
        ]
    );
    assert_eq!(outcome.ledger.get("s1"), Some(outcome.session.clone()));
}

// vector: L201-206 - the end does not touch the last heartbeat, so the record still says when the
// stream last spoke.
#[test]
fn an_end_leaves_the_last_heartbeat_alone() {
    let live = started()
        .heartbeat("s1", &Telemetry::new(30.0, 0), at(1_010))
        .expect("a healthy heartbeat");
    let outcome = live
        .ledger
        .end("s1", "media.example/rec/s1.mp4")
        .expect("an end");
    assert_eq!(outcome.session.last_heartbeat, at(1_010));
    assert_eq!(outcome.session.created_at, at(1_000));
}

// gotcha 9: L204-206 built a default location from the media host. There is no host in this crate,
// so an end with no location leaves it to the caller and says so in the effect.
#[test]
fn an_end_without_a_location_leaves_it_to_the_caller() {
    let outcome = started().end("s1", "").expect("an end with no location");
    assert_eq!(outcome.session.recording_uri, None);
    assert_eq!(
        outcome.effects[0],
        Effect::Archive {
            tenant_id: "t1".to_owned(),
            agent_id: "a1".to_owned(),
            session_id: "s1".to_owned(),
            recording_uri: None,
        }
    );
}

// gotcha 6: L201-206 has no status check, so ending a closed session succeeds again and replaces the
// location. Kept: an operator ending a stream that already stopped is the ordinary case. What is not
// kept is the silence - a second end is a second archive effect for the caller to see.
#[test]
fn ending_a_closed_session_again_replaces_the_location() {
    let first = started()
        .end("s1", "media.example/rec/s1-a.mp4")
        .expect("the first end");
    assert_eq!(first.session.status, SessionStatus::Closed);

    let second = first
        .ledger
        .end("s1", "media.example/rec/s1-b.mp4")
        .expect("a second end on a closed session");
    assert_eq!(second.session.status, SessionStatus::Closed);
    assert_eq!(
        second.session.recording_uri.as_deref(),
        Some("media.example/rec/s1-b.mp4")
    );
    assert_eq!(
        second.effects[0],
        Effect::Archive {
            tenant_id: "t1".to_owned(),
            agent_id: "a1".to_owned(),
            session_id: "s1".to_owned(),
            recording_uri: Some("media.example/rec/s1-b.mp4".to_owned()),
        }
    );

    // And an end with no location clears it, because that is what replacing it with nothing means.
    let third = second
        .ledger
        .end("s1", "")
        .expect("a third end on a closed session");
    assert_eq!(third.session.recording_uri, None);
}

// gotcha 6: the reference had no status check here either, so an expired session could be closed.
// Kept, and pinned: expiry is a sweep's finding, and closing is the caller's decision.
#[test]
fn ending_an_expired_session_closes_it() {
    let swept = started()
        .sweep(at(1_031), Ttl::from_secs(30))
        .expect("a sweep");
    assert_eq!(swept.expired.len(), 1);

    let outcome = swept
        .ledger
        .end("s1", "media.example/rec/s1.mp4")
        .expect("an end on an expired session");
    assert_eq!(outcome.session.status, SessionStatus::Closed);
    assert_eq!(
        outcome.ledger.get("s1").map(|s| s.status),
        Some(SessionStatus::Closed)
    );
}

// vector: L194-199 - an end on a session this ledger does not hold.
#[test]
fn an_end_on_an_unknown_session_is_refused() {
    let error = started()
        .end("s9", "media.example/rec/s9.mp4")
        .expect_err("an unknown session");
    assert_eq!(
        error,
        Error::NotFound {
            session_id: "s9".to_owned()
        }
    );
    assert_eq!(error.to_string(), "session s9 not found");
}
