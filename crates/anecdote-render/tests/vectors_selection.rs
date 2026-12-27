//! The selection vectors: one message, one identifier.
//!
//! These are the reference's answers, measured by driving its `synthesize_anecdote` over each
//! message. The template table supplies the two bridge markers the reference's own vocabulary
//! named; every other vector matches on the compiled phrases.

mod support;

use anecdote_render::{FaultClass, Selector};
use support::{event, render};

/// (message, identifier, selector)
const VECTORS: [(&str, &str, Selector); 14] = [
    (
        "pq: too many connections",
        "DB_CONNECTION_EXHAUSTION",
        Selector::Pattern(FaultClass::DbConnectionExhaustion),
    ),
    (
        "fatal error: runtime: out of memory",
        "OOM_MEMORY_CEILING",
        Selector::Pattern(FaultClass::OomMemoryCeiling),
    ),
    (
        "401 unauthorized: jwt expired",
        "AUTH_SECURITY_REJECTION",
        Selector::Pattern(FaultClass::AuthSecurityRejection),
    ),
    (
        "504 gateway timeout",
        "UPSTREAM_TIMEOUT",
        Selector::Pattern(FaultClass::UpstreamTimeout),
    ),
    (
        "panic: nil dereference",
        "RUNTIME_PANIC",
        Selector::Pattern(FaultClass::RuntimePanic),
    ),
    (
        "bridge sync failed",
        "BRIDGE_SYNC_FAULT",
        Selector::Pattern(FaultClass::BridgeSyncFault),
    ),
    (
        "bridge=relay",
        "BRIDGE_SYNC_FAULT",
        Selector::Pattern(FaultClass::BridgeSyncFault),
    ),
    (
        "bridge_classifier=bridge_error",
        "BRIDGE_SYNC_FAULT",
        Selector::Pattern(FaultClass::BridgeSyncFault),
    ),
    (
        "chatbridge request rejected",
        "BRIDGE_SYNC_FAULT",
        Selector::Pattern(FaultClass::BridgeSyncFault),
    ),
    (
        "disk quota exceeded on volume /mnt/storage",
        "GENERIC_APPLICATION_FAULT",
        Selector::Generic,
    ),
    (
        "could not connect to server: token signature invalid",
        "DB_CONNECTION_EXHAUSTION",
        Selector::Pattern(FaultClass::DbConnectionExhaustion),
    ),
    (
        "fatal error: something",
        "RUNTIME_PANIC",
        Selector::Pattern(FaultClass::RuntimePanic),
    ),
    (
        "OOM killer",
        "OOM_MEMORY_CEILING",
        Selector::Pattern(FaultClass::OomMemoryCeiling),
    ),
    (
        "boom boom",
        "OOM_MEMORY_CEILING",
        Selector::Pattern(FaultClass::OomMemoryCeiling),
    ),
];

#[test]
fn every_selection_vector_reproduces() {
    for (message, expected, selector) in VECTORS {
        let anecdote = render(&event(message), "");
        assert_eq!(anecdote.anecdote_id, expected, "message {message:?}");
        assert_eq!(anecdote.selector, selector, "message {message:?}");
    }
}

#[test]
fn an_empty_message_is_generic() {
    let anecdote = render(&event(""), "");
    assert_eq!(anecdote.anecdote_id, "GENERIC_APPLICATION_FAULT");
    assert_eq!(anecdote.selector, Selector::Generic);
}

#[test]
fn the_declared_order_decides_an_ambiguous_message() {
    // Both the database class and the authentication class have a marker in this message. The
    // database class is declared first, so it wins -- which is why the typed fault class exists.
    let ambiguous = "could not connect to server: token signature invalid";
    assert_eq!(
        render(&event(ambiguous), "").anecdote_id,
        "DB_CONNECTION_EXHAUSTION"
    );
    // The other order in the same message proves both markers really are present: the
    // authentication class alone fires on the second half.
    assert_eq!(
        render(&event("token signature invalid"), "").anecdote_id,
        "AUTH_SECURITY_REJECTION"
    );
}

#[test]
fn the_memory_class_precedes_the_panic_class() {
    // The message carries a memory marker and a panic marker.
    let message = "fatal error: runtime: out of memory";
    assert_eq!(
        render(&event(message), "").anecdote_id,
        "OOM_MEMORY_CEILING"
    );
    assert_eq!(
        render(&event("fatal error: something"), "").anecdote_id,
        "RUNTIME_PANIC"
    );
}

#[test]
fn matching_is_case_insensitive() {
    for message in [
        "OOM killer",
        "oom killer",
        "Oom Killer",
        "PANIC: nil",
        "Panic: nil",
    ] {
        let anecdote = render(&event(message), "");
        assert_ne!(
            anecdote.selector,
            Selector::Generic,
            "message {message:?} matches"
        );
    }
    assert_eq!(
        render(&event("OOM KILLER"), "").anecdote_id,
        "OOM_MEMORY_CEILING"
    );
    assert_eq!(render(&event("PANIC:"), "").anecdote_id, "RUNTIME_PANIC");
}

#[test]
fn matching_is_a_substring_test() {
    // `oom` inside another word is a match. Kept for parity: the typed fault class is the
    // intended way past it.
    for message in ["boom boom", "room", "zoom call", "ogham"] {
        // `ogham` has no `oom`; the case is here to show the test is a substring and not a word.
        let matched = message.contains("oom");
        let anecdote = render(&event(message), "");
        assert_eq!(
            anecdote.selector == Selector::Pattern(FaultClass::OomMemoryCeiling),
            matched,
            "message {message:?}"
        );
    }
}
