//! The typed-class vectors: what a name selects, what a name hides, and what falls through.

mod support;

use anecdote_render::{Anecdote, Decision, Event, FaultClass, Request, Selector, synthesize};
use support::{event, render, render_class, templates};

/// Render with both a decision and an explicit class.
fn render_both(event: &Event<'_>, failure: &str, decision: &Decision<'_>) -> Anecdote {
    synthesize(
        &Request::new(event, &templates(), "")
            .with_fault_class(failure)
            .with_decision(decision),
    )
    .expect("the vector renders")
}

#[test]
fn a_typed_class_beats_the_marker_order() {
    let ambiguous = "could not connect to server: token signature invalid";
    let anecdote = render_class(&event(ambiguous), "auth_security_rejection");
    assert_eq!(anecdote.anecdote_id, "AUTH_SECURITY_REJECTION");
    assert_eq!(
        anecdote.selector,
        Selector::ExplicitClass(FaultClass::AuthSecurityRejection)
    );
}

#[test]
fn an_explicit_class_beats_the_decisions_class() {
    let ambiguous = "could not connect to server: token signature invalid";
    let decision = Decision {
        fault_class: Some("auth_security_rejection"),
        ..Decision::default()
    };
    let anecdote = render_both(&event(ambiguous), "runtime_panic", &decision);
    assert_eq!(anecdote.anecdote_id, "RUNTIME_PANIC");
    assert_eq!(
        anecdote.selector,
        Selector::ExplicitClass(FaultClass::RuntimePanic)
    );
}

#[test]
fn an_unknown_class_falls_through_to_the_markers() {
    // Measured: an explicit class the table does not carry behaves as though none was given, so a
    // database message is still a database fault.
    let anecdote = render_class(&event("pq: too many connections"), "no_such");
    assert_eq!(anecdote.anecdote_id, "DB_CONNECTION_EXHAUSTION");
    assert_eq!(
        anecdote.selector,
        Selector::Pattern(FaultClass::DbConnectionExhaustion),
        "the marker scan chose it, so the misspelt name is visible"
    );
}

#[test]
fn an_unknown_class_hides_the_decisions_class() {
    // Measured on the reference: the explicit name wins the `or`, then fails to resolve, and the
    // decision's class is never consulted -- so a message nothing matches is generic rather than a
    // panic. Kept for parity; the selector says `generic`.
    let decision = Decision {
        fault_class: Some("runtime_panic"),
        ..Decision::default()
    };
    let anecdote = render_both(
        &event("disk quota exceeded on volume /mnt/storage"),
        "no_such",
        &decision,
    );
    assert_eq!(anecdote.anecdote_id, "GENERIC_APPLICATION_FAULT");
    assert_eq!(anecdote.selector, Selector::Generic);
    // The same decision, with no explicit name, does select the panic template.
    let inherited = synthesize(
        &Request::new(
            &event("disk quota exceeded on volume /mnt/storage"),
            &templates(),
            "",
        )
        .with_decision(&decision),
    )
    .expect("the vector renders");
    assert_eq!(inherited.anecdote_id, "RUNTIME_PANIC");
    assert_eq!(
        inherited.selector,
        Selector::DecisionClass(FaultClass::RuntimePanic)
    );
}

#[test]
fn an_identifier_is_not_a_class_name() {
    // The table is keyed by the lower-case names; the upper-case identifier is not a key.
    let anecdote = render_class(&event("pq: too many connections"), "OOM_MEMORY_CEILING");
    assert_eq!(anecdote.anecdote_id, "DB_CONNECTION_EXHAUSTION");
    assert_eq!(
        anecdote.selector,
        Selector::Pattern(FaultClass::DbConnectionExhaustion)
    );
    let unmatched = render_class(
        &event("arbitrary application log text"),
        "OOM_MEMORY_CEILING",
    );
    assert_eq!(unmatched.anecdote_id, "GENERIC_APPLICATION_FAULT");
}

#[test]
fn an_empty_class_falls_back_to_the_decision() {
    // Measured: an empty string is not a name, so the decision's class is consulted.
    let ambiguous = "could not connect to server: token signature invalid";
    let decision = Decision {
        fault_class: Some("auth_security_rejection"),
        ..Decision::default()
    };
    let anecdote = render_both(&event(ambiguous), "", &decision);
    assert_eq!(anecdote.anecdote_id, "AUTH_SECURITY_REJECTION");
    assert_eq!(
        anecdote.selector,
        Selector::DecisionClass(FaultClass::AuthSecurityRejection)
    );
}

#[test]
fn an_unclassified_name_beats_a_matching_marker() {
    let anecdote = render_class(&event("panic: nil dereference"), "unclassified");
    assert_eq!(anecdote.anecdote_id, "UNCLASSIFIED_RUNTIME_FAULT");
    assert_eq!(anecdote.selector, Selector::Unclassified);
    assert!(!anecdote.action_required);
}

#[test]
fn an_unclassified_name_beats_the_decisions_class() {
    let decision = Decision {
        fault_class: Some("runtime_panic"),
        evaluated: true,
        ..Decision::default()
    };
    let anecdote = render_both(&event("panic: nil dereference"), "unclassified", &decision);
    assert_eq!(anecdote.anecdote_id, "UNCLASSIFIED_RUNTIME_FAULT");
    assert_eq!(anecdote.selector, Selector::Unclassified);
}

#[test]
fn a_class_name_is_case_sensitive() {
    for name in ["Runtime_Panic", "RUNTIME_PANIC", "runtime panic"] {
        let anecdote = render(&event("arbitrary application log text"), "");
        assert_eq!(anecdote.anecdote_id, "GENERIC_APPLICATION_FAULT");
        let typed = render_class(&event("arbitrary application log text"), name);
        assert_eq!(
            typed.anecdote_id, "GENERIC_APPLICATION_FAULT",
            "name {name:?} is not a name"
        );
        assert_eq!(typed.selector, Selector::Generic);
    }
}
