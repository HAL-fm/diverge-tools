//! Starting a session: the record a start creates, and the three ways it can be refused.
//!
//! The rule is the reference's `StartSession` (L95-156). Every test here cites the line it pins.

use std::collections::BTreeMap;

use stream_session_ledger::{
    DEFAULT_RESOLUTION, Effect, Error, Instant, Ledger, SessionStatus, StartRequest, Telemetry,
};

fn at(secs: i64) -> Instant {
    Instant::from_secs(secs)
}

fn request(id: &str) -> StartRequest {
    StartRequest::new(id, "t1", "a1")
}

fn error_of(outcome: Result<impl std::fmt::Debug, Error>) -> Error {
    outcome.expect_err("the call is refused")
}

// ported: reference StartSession L95-156 - the record a start creates.
#[test]
fn a_start_provisions_the_session() {
    let ledger = Ledger::new();
    let now = at(1_700_000_000);
    let outcome = ledger
        .start(&request("s1"), now)
        .expect("an empty ledger accepts a start");

    assert_eq!(outcome.session.session_id, "s1");
    assert_eq!(outcome.session.tenant_id, "t1");
    assert_eq!(outcome.session.agent_id, "a1");
    assert_eq!(outcome.session.status, SessionStatus::Provisioned);
    // L125-126: creation and the last heartbeat are the instant of the start.
    assert_eq!(outcome.session.created_at, now);
    assert_eq!(outcome.session.last_heartbeat, now);
    // L127-136: zero metrics, and the resolution defaulted when one was not supplied.
    assert_eq!(outcome.session.metrics.bitrate_kbps, 0);
    assert_eq!(outcome.session.metrics.fps, 0.0);
    assert_eq!(outcome.session.metrics.dropped_frames, 0);
    assert_eq!(outcome.session.metrics.duration_seconds, 0.0);
    assert_eq!(outcome.session.metrics.resolution, DEFAULT_RESOLUTION);
    assert!(outcome.session.metrics.codec.is_empty());
    assert_eq!(outcome.session.recording_uri, None);
    assert!(outcome.session.metadata.is_empty());

    // L142 and L148: the stream is registered and announced, in that order.
    assert_eq!(
        outcome.effects,
        vec![
            Effect::Provision {
                tenant_id: "t1".to_owned(),
                agent_id: "a1".to_owned(),
                session_id: "s1".to_owned(),
            },
            Effect::Announce {
                tenant_id: "t1".to_owned(),
                agent_id: "a1".to_owned(),
                session_id: "s1".to_owned(),
            },
        ]
    );

    assert_eq!(outcome.ledger.len(), 1);
    assert_eq!(outcome.ledger.get("s1"), Some(outcome.session.clone()));
    // The ledger is a value: the one the caller started from is untouched.
    assert!(ledger.is_empty());
}

// vector: L96-98 - an empty tenant or an empty agent is refused, with the reference's message.
#[test]
fn a_start_refuses_an_empty_tenant_or_agent() {
    let ledger = Ledger::new();

    let no_tenant = error_of(ledger.start(&StartRequest::new("s1", "", "a1"), at(1)));
    assert_eq!(no_tenant, Error::TenantAndAgentRequired);
    assert_eq!(no_tenant.to_string(), "tenantId and agentId are required");
    assert_eq!(no_tenant.code(), "tenant_and_agent_required");

    let no_agent = error_of(ledger.start(&StartRequest::new("s1", "t1", ""), at(1)));
    assert_eq!(no_agent, Error::TenantAndAgentRequired);

    let neither = error_of(ledger.start(&StartRequest::new("s1", "", ""), at(1)));
    assert_eq!(neither, Error::TenantAndAgentRequired);

    assert!(ledger.is_empty());
}

// vector: L96 tests `== ""` and nothing else - a tenant of whitespace is a tenant.
#[test]
fn a_whitespace_only_tenant_is_accepted() {
    let outcome = Ledger::new()
        .start(&StartRequest::new("s1", "   ", "a1"), at(1))
        .expect("only the empty string is refused (L96)");
    assert_eq!(outcome.session.tenant_id, "   ");
    assert_eq!(outcome.session.status, SessionStatus::Provisioned);
}

// vector: L134-136 - a supplied resolution is kept as it was.
#[test]
fn a_start_keeps_the_resolution_it_was_given() {
    let mut request = request("s1");
    request.resolution = "1280x720".to_owned();
    let outcome = Ledger::new()
        .start(&request, at(1))
        .expect("a start with a resolution");
    assert_eq!(outcome.session.metrics.resolution, "1280x720");
    // The rest of the metrics stay zero: a start measures nothing.
    assert_eq!(
        Telemetry {
            resolution: String::new(),
            ..outcome.session.metrics.clone()
        },
        Telemetry::ZERO
    );
}

// vector: L134-136 - the default resolution is a constant of the record, with no estate meaning.
#[test]
fn a_start_without_a_resolution_gets_the_documented_default() {
    assert_eq!(DEFAULT_RESOLUTION, "1920x1080");
    let outcome = Ledger::new()
        .start(&request("s1"), at(1))
        .expect("a start without a resolution");
    assert_eq!(outcome.session.metrics.resolution, "1920x1080");
}

// gotcha 5: L131 stored the caller's own map, so a caller could edit a session's metadata after the
// fact. Metadata is copied on the way in.
#[test]
fn metadata_is_copied_on_the_way_in() {
    let mut metadata = BTreeMap::new();
    metadata.insert("run".to_owned(), "7".to_owned());
    let mut start = request("s1");
    start.metadata = metadata.clone();

    let outcome = Ledger::new()
        .start(&start, at(1))
        .expect("a start with metadata");
    metadata.insert("run".to_owned(), "8".to_owned());
    metadata.insert("extra".to_owned(), "x".to_owned());

    let stored = outcome.ledger.get("s1").expect("the session is stored");
    assert_eq!(stored.metadata.len(), 1);
    assert_eq!(stored.metadata.get("run").map(String::as_str), Some("7"));
}

// gotcha 1: L138 assigns into the map with no existence check, so a repeated id replaces the stored
// session - across tenants, and even after it closed - and returns success. Refused here.
#[test]
fn a_duplicate_session_id_is_refused() {
    let now = at(1_000);
    let first = Ledger::new()
        .start(&request("s1"), now)
        .expect("the first start");
    let live = first
        .ledger
        .heartbeat("s1", &Telemetry::new(60.0, 0), at(1_010))
        .expect("a healthy heartbeat");

    let duplicate = error_of(live.ledger.start(&request("s1"), at(1_020)));
    assert_eq!(
        duplicate,
        Error::DuplicateSession {
            session_id: "s1".to_owned()
        }
    );
    assert_eq!(duplicate.code(), "duplicate_session");
    // Nothing of the first session was lost.
    let stored = live.ledger.get("s1").expect("the first session survives");
    assert_eq!(stored.status, SessionStatus::Live);
    assert_eq!(stored.created_at, now);
    assert_eq!(stored.metrics.fps, 60.0);

    // The same id for another tenant is a duplicate too: the reference replaced the record whatever
    // tenant asked, and a second tenant must not be able to take a session id away.
    let mut other_tenant = request("s1");
    other_tenant.tenant_id = "t2".to_owned();
    assert_eq!(
        error_of(live.ledger.start(&other_tenant, at(1_020))),
        Error::DuplicateSession {
            session_id: "s1".to_owned()
        }
    );
}

// gotcha 3: L101-103 minted an id from the clock when one was missing, and never checked it. Here
// the id is required; the crate reads no clock and mints nothing.
#[test]
fn a_start_without_a_session_id_is_refused() {
    let error = error_of(Ledger::new().start(&StartRequest::new("", "t1", "a1"), at(1)));
    assert_eq!(error, Error::SessionIdRequired);
    assert_eq!(error.code(), "session_id_required");
    assert!(error.to_string().contains("session id is required"));
}

// gotcha 8: L108 joined the three ids with `-`, so tenant `a-b` with agent `c` rendered the same key
// as tenant `a` with agent `b-c`. Ids are separate here: they are stored and returned as given, and
// a tenant that contains the delimiter cannot be confused with another tenant.
#[test]
fn ids_are_never_joined_so_a_delimiter_inside_one_cannot_be_confused() {
    let first = Ledger::new()
        .start(&StartRequest::new("s1", "a-b", "c"), at(1))
        .expect("a tenant containing a dash");
    let both = first
        .ledger
        .start(&StartRequest::new("s2", "a", "b-c"), at(1))
        .expect("an agent containing a dash");

    assert_eq!(
        both.ledger.list("a-b").len(),
        1,
        "the tenant is compared whole"
    );
    assert_eq!(both.ledger.list("a").len(), 1);
    let stored = both.ledger.get("s2").expect("the second session");
    assert_eq!(stored.tenant_id, "a");
    assert_eq!(stored.agent_id, "b-c");
    assert_eq!(
        both.effects[0],
        Effect::Provision {
            tenant_id: "a".to_owned(),
            agent_id: "b-c".to_owned(),
            session_id: "s2".to_owned(),
        }
    );
}
