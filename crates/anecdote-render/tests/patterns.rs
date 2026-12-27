//! The marker matchers against the reference's alternations.
//!
//! The matchers are hand-written rather than compiled from a pattern engine: every reference
//! alternation is a list of literal substrings, so a case-insensitive substring test is the whole
//! rule. These vectors are what shows the two agree -- each phrase the reference listed, a near
//! miss the reference did not accept, the case-insensitive form, and the substring case the story
//! pinned (`oom` inside another word).

mod support;

use anecdote_render::{FaultClass, Templates};
use support::templates;

/// Does the table recognise this message as this class?
fn recognises(class: FaultClass, message: &str, table: &Templates) -> bool {
    table.recognizes(class, message)
}

#[test]
fn every_database_phrase_matches() {
    let table = Templates::neutral();
    for message in [
        "too many connections",
        "connection refused",
        "pool exhausted",
        "could not connect to server",
        "connection timeout",
        "remaining connection slots",
        "deadlock detected",
        "connection reset by peer",
    ] {
        assert!(
            recognises(FaultClass::DbConnectionExhaustion, message, &table),
            "{message:?}"
        );
    }
}

#[test]
fn every_memory_phrase_matches() {
    let table = Templates::neutral();
    for message in [
        "out of memory",
        "oom",
        "killed process",
        "cannot allocate memory",
        "memory cgroup out of memory",
        "fatal error: runtime: out of memory",
    ] {
        assert!(
            recognises(FaultClass::OomMemoryCeiling, message, &table),
            "{message:?}"
        );
    }
}

#[test]
fn every_authentication_phrase_matches() {
    let table = Templates::neutral();
    for message in [
        "jwt expired",
        "token signature invalid",
        "unauthorized",
        "401 unauthorized",
        "permission denied",
        "access_denied",
        "tls handshake error",
        "bad certificate",
        "forbidden",
        "403 forbidden",
    ] {
        assert!(
            recognises(FaultClass::AuthSecurityRejection, message, &table),
            "{message:?}"
        );
    }
}

#[test]
fn every_upstream_phrase_matches() {
    let table = Templates::neutral();
    for message in [
        "gateway timeout",
        "504 gateway",
        "502 bad gateway",
        "upstream request timeout",
        "deadline exceeded",
        "timed out",
        "context deadline exceeded",
    ] {
        assert!(
            recognises(FaultClass::UpstreamTimeout, message, &table),
            "{message:?}"
        );
    }
}

#[test]
fn every_panic_phrase_matches() {
    let table = Templates::neutral();
    for message in [
        "panic: nil dereference",
        "fatal error: something",
        "segmentation fault",
        "segfault",
        "nullpointerexception",
        "uncaught exception",
        "core dumped",
    ] {
        assert!(
            recognises(FaultClass::RuntimePanic, message, &table),
            "{message:?}"
        );
    }
}

#[test]
fn the_bridge_structural_markers_match() {
    let table = Templates::neutral();
    for message in ["bridge sync failed", "bridge=relay", "BRIDGE=relay"] {
        assert!(
            recognises(FaultClass::BridgeSyncFault, message, &table),
            "{message:?}"
        );
    }
    // `bridge=` with no word run is not a marker.
    assert!(!recognises(FaultClass::BridgeSyncFault, "bridge=", &table));
    assert!(!recognises(FaultClass::BridgeSyncFault, "bridge", &table));
}

#[test]
fn the_deployments_bridge_vocabulary_is_the_callers() {
    let neutral = Templates::neutral();
    for message in [
        "chatbridge request rejected",
        "bridge_classifier=bridge_error",
    ] {
        assert!(
            !recognises(FaultClass::BridgeSyncFault, message, &neutral),
            "{message:?} is deployment vocabulary, not a compiled marker"
        );
    }
    let table = templates();
    for message in [
        "chatbridge request rejected",
        "bridge_classifier=bridge_error",
    ] {
        assert!(
            recognises(FaultClass::BridgeSyncFault, message, &table),
            "{message:?} matches once the caller supplies the marker"
        );
    }
}

#[test]
fn a_near_miss_does_not_match() {
    let table = Templates::neutral();
    let misses = [
        (FaultClass::DbConnectionExhaustion, "too many connection"),
        (FaultClass::DbConnectionExhaustion, "connection reset"),
        (FaultClass::DbConnectionExhaustion, "timeout"),
        (FaultClass::OomMemoryCeiling, "outofmemory"),
        (FaultClass::AuthSecurityRejection, "authorized"),
        (FaultClass::AuthSecurityRejection, "jwt valid"),
        (FaultClass::UpstreamTimeout, "deadline"),
        (FaultClass::UpstreamTimeout, "timeout"),
        (FaultClass::RuntimePanic, "panic"),
        (FaultClass::RuntimePanic, "fatal error"),
    ];
    for (class, message) in misses {
        assert!(
            !recognises(class, message, &table),
            "{message:?} is not a {class:?} marker"
        );
    }
}

#[test]
fn matching_is_case_insensitive() {
    let table = Templates::neutral();
    let cases = [
        (
            FaultClass::DbConnectionExhaustion,
            "PQ: TOO MANY CONNECTIONS",
        ),
        (FaultClass::OomMemoryCeiling, "OOM Killer"),
        (FaultClass::AuthSecurityRejection, "401 UNAUTHORIZED"),
        (FaultClass::UpstreamTimeout, "504 GATEWAY"),
        (FaultClass::RuntimePanic, "PANIC: NIL"),
        (FaultClass::BridgeSyncFault, "Bridge Sync Failed"),
    ];
    for (class, message) in cases {
        assert!(recognises(class, message, &table), "{message:?}");
    }
}

#[test]
fn a_marker_matches_inside_another_word() {
    let table = Templates::neutral();
    for message in ["boom", "boom boom", "room", "zoom"] {
        assert!(
            recognises(FaultClass::OomMemoryCeiling, message, &table),
            "{message:?} carries `oom`"
        );
    }
    assert!(!recognises(FaultClass::OomMemoryCeiling, "ogham", &table));
}

#[test]
fn a_marker_matches_anywhere_in_a_long_line() {
    let table = Templates::neutral();
    let line = "2026-10-31 level=error component=scheduler retry=2 pq: too many connections";
    assert!(recognises(FaultClass::DbConnectionExhaustion, line, &table));
    let multiline = "first line\nsecond line: panic: nil dereference";
    assert!(recognises(FaultClass::RuntimePanic, multiline, &table));
}

#[test]
fn an_empty_marker_is_not_stored() {
    let table = Templates::neutral().with_marker(FaultClass::RuntimePanic, "");
    assert!(
        table.markers(FaultClass::RuntimePanic).is_none(),
        "an empty marker would match every line, so it is not stored"
    );
    assert!(!recognises(
        FaultClass::RuntimePanic,
        "an ordinary line",
        &table
    ));
}
