//! The ledger as a value: copies, ordering, and the same calls giving the same sessions.

use std::collections::BTreeMap;

use stream_session_ledger::{Instant, Ledger, SessionStatus, StartRequest, Telemetry, Ttl};

fn at(secs: i64) -> Instant {
    Instant::from_secs(secs)
}

fn started(ids: &[&str]) -> Ledger {
    let mut ledger = Ledger::new();
    for id in ids {
        ledger = ledger
            .start(&StartRequest::new(id, "t1", "a1"), at(1_000))
            .expect("an empty ledger accepts a start")
            .ledger;
    }
    ledger
}

// gotcha 5: L155, L190, L231, L242 and L252 all returned the stored pointer. Every session comes
// back as a copy, so a caller cannot move a stored status without a transition.
#[test]
fn returned_sessions_are_copies() {
    let ledger = started(&["s1"]);

    let mut fetched = ledger.get("s1").expect("the session is stored");
    fetched.status = SessionStatus::Closed;
    fetched.metrics.fps = 999.0;
    fetched
        .metadata
        .insert("edited".to_owned(), "after the fact".to_owned());
    assert_eq!(
        ledger.get("s1").map(|s| s.status),
        Some(SessionStatus::Provisioned)
    );

    let mut listed = ledger.list("");
    let first = listed.first_mut().expect("one session is listed");
    first.status = SessionStatus::Expired;
    assert_eq!(
        ledger.get("s1").map(|s| s.status),
        Some(SessionStatus::Provisioned)
    );

    // The same holds for the session a transition hands back.
    let outcome = ledger
        .heartbeat("s1", &Telemetry::new(30.0, 0), at(1_010))
        .expect("a healthy heartbeat");
    let mut returned = outcome.session;
    returned.status = SessionStatus::Degraded;
    assert_eq!(
        outcome.ledger.get("s1").map(|s| s.status),
        Some(SessionStatus::Live)
    );
}

// vector: L245-256 returned Go map order, which is no order at all. The list is ordered by session
// id and does not depend on the order the sessions were inserted.
#[test]
fn list_is_sorted_by_session_id_whatever_the_insertion_order() {
    let forwards = started(&["s1", "s2", "s3"]);
    let backwards = started(&["s3", "s2", "s1"]);

    let ids: Vec<String> = forwards
        .list("")
        .into_iter()
        .map(|session| session.session_id)
        .collect();
    assert_eq!(ids, ["s1", "s2", "s3"]);
    assert_eq!(forwards.list(""), backwards.list(""));
}

// vector: L251 - an empty tenant lists every session, otherwise only that tenant's.
#[test]
fn list_filters_by_tenant_and_an_empty_tenant_means_every_session() {
    let ledger = Ledger::new()
        .start(&StartRequest::new("s1", "t1", "a1"), at(1))
        .expect("a start")
        .ledger
        .start(&StartRequest::new("s2", "t2", "a1"), at(1))
        .expect("a start")
        .ledger;

    assert_eq!(ledger.len(), 2);
    assert_eq!(ledger.list("").len(), 2);
    let tenant_one: Vec<String> = ledger
        .list("t1")
        .into_iter()
        .map(|session| session.session_id)
        .collect();
    assert_eq!(tenant_one, ["s1"]);
    assert!(ledger.list("t3").is_empty());
    assert_eq!(ledger.get("s3"), None);
}

// Determinism: the same calls at the same instants give the same sessions, so a lifecycle can be
// replayed. Nothing in the crate reads a clock, a map's iteration order or a rendered string.
#[test]
fn the_same_calls_at_the_same_instants_give_the_same_sessions() {
    fn lifecycle() -> Ledger {
        let mut metadata = BTreeMap::new();
        metadata.insert("run".to_owned(), "7".to_owned());
        let mut start = StartRequest::new("s1", "t1", "a1");
        start.metadata = metadata;

        let ledger = Ledger::new()
            .start(&start, at(1_000))
            .expect("a start")
            .ledger
            .start(&StartRequest::new("s2", "t1", "a1"), at(1_001))
            .expect("a second start")
            .ledger;
        let live = ledger
            .heartbeat("s1", &Telemetry::new(30.0, 0), at(1_010))
            .expect("a heartbeat")
            .ledger
            .heartbeat("s2", &Telemetry::new(8.0, 400), at(1_011))
            .expect("a degraded heartbeat")
            .ledger;
        let closed = live.end("s2", "media.example/rec/s2.mp4").expect("an end");
        closed
            .ledger
            .sweep(at(1_041), Ttl::from_secs(30))
            .expect("a sweep")
            .ledger
    }

    let once = lifecycle();
    let twice = lifecycle();
    assert_eq!(once, twice);
    assert_eq!(once.list(""), twice.list(""));

    // And the record of what happened is the same, field by field.
    let first = once.get("s1").expect("s1");
    let second = twice.get("s1").expect("s1");
    assert_eq!(first.status, second.status);
    assert_eq!(first.created_at, second.created_at);
    assert_eq!(first.last_heartbeat, second.last_heartbeat);
    assert_eq!(first.metrics, second.metrics);
    assert_eq!(first.metadata, second.metadata);
    assert_eq!(first.recording_uri, second.recording_uri);
}

// The status wire forms are the reference's (L19-23), and parse round-trips them.
#[test]
fn statuses_round_trip_through_their_wire_form() {
    for status in SessionStatus::ALL {
        assert_eq!(SessionStatus::parse(status.as_str()), Some(status));
        assert_eq!(status.to_string(), status.as_str());
    }
    assert_eq!(SessionStatus::Provisioned.as_str(), "PROVISIONED");
    assert_eq!(SessionStatus::Live.as_str(), "LIVE");
    assert_eq!(SessionStatus::Degraded.as_str(), "DEGRADED");
    assert_eq!(SessionStatus::Closed.as_str(), "CLOSED");
    assert_eq!(SessionStatus::Expired.as_str(), "EXPIRED");
    assert_eq!(SessionStatus::parse("Live"), None);
    assert!(SessionStatus::Closed.is_terminal());
    assert!(SessionStatus::Expired.is_terminal());
    assert!(!SessionStatus::Live.is_terminal());
    assert!(SessionStatus::Provisioned.is_sweepable());
    assert!(SessionStatus::Live.is_sweepable());
    assert!(SessionStatus::Degraded.is_sweepable());
    assert!(!SessionStatus::Closed.is_sweepable());
    assert!(!SessionStatus::Expired.is_sweepable());
}
