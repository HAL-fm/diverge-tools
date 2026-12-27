//! The template-selection checks, ported from the reference's own selection test.
//!
//! Every check cites the reference function and the lines it covers. The wording is neutral: the
//! reference's fixture named one deployment's tenant and container, and the same facts are named
//! here in the crate's own vocabulary.

mod support;

use anecdote_render::{
    Anecdote, Decision, Event, FaultClass, Request, Selector, Verbosity, synthesize,
};
use support::{event, render, render_class, templates};

/// Render with a decision and no explicit class.
fn render_decision(event: &Event<'_>, decision: &Decision<'_>) -> Anecdote {
    synthesize(&Request::new(event, &templates(), "").with_decision(decision))
        .expect("the vector renders")
}

// ported: synthesize_anecdote L131-136 -- the offline fallback. The marker scan is first match wins
// in declared order, so an ambiguous message is the database class because that class comes first.
#[test]
fn ambiguous_message_falls_to_the_first_declared_class() {
    let ambiguous = "could not connect to server: token signature invalid";
    let anecdote = render(&event(ambiguous), "");
    assert_eq!(anecdote.anecdote_id, "DB_CONNECTION_EXHAUSTION");
    assert_eq!(
        anecdote.selector,
        Selector::Pattern(FaultClass::DbConnectionExhaustion),
        "the marker scan chose it, not a judgement"
    );
}

// ported: synthesize_anecdote L119-129 -- a typed fault class selects its template and breaks the
// first-match order: the same ambiguous message is an authentication fault when a judgement says so.
#[test]
fn typed_fault_class_selects_the_authentication_template() {
    let ambiguous = "could not connect to server: token signature invalid";
    let anecdote = render_class(&event(ambiguous), "auth_security_rejection");
    assert_eq!(anecdote.anecdote_id, "AUTH_SECURITY_REJECTION");
    assert_eq!(
        anecdote.selector,
        Selector::ExplicitClass(FaultClass::AuthSecurityRejection)
    );
    assert!(
        anecdote.headline.contains("Authentication / Security"),
        "headline names the authentication template: {}",
        anecdote.headline
    );
}

// ported: synthesize_anecdote L119 -- the class a decision carries selects exactly as an explicit
// class does.
#[test]
fn decision_fault_class_drives_template_selection() {
    let ambiguous = "could not connect to server: token signature invalid";
    let decision = Decision {
        fault_class: Some("auth_security_rejection"),
        ..Decision::default()
    };
    let anecdote = render_decision(&event(ambiguous), &decision);
    assert_eq!(anecdote.anecdote_id, "AUTH_SECURITY_REJECTION");
    assert_eq!(
        anecdote.selector,
        Selector::DecisionClass(FaultClass::AuthSecurityRejection)
    );
}

// ported: synthesize_anecdote L122-124 -- the literal `unclassified` selects the distinct
// unrecognised template and never a generic status narrative.
#[test]
fn unclassified_selects_the_unrecognised_template() {
    let novel = "disk quota exceeded on volume /mnt/storage";
    let anecdote = render_class(&event(novel), "unclassified");
    assert_eq!(anecdote.anecdote_id, "UNCLASSIFIED_RUNTIME_FAULT");
    assert!(
        anecdote.headline.contains("Unrecognized Runtime Fault"),
        "headline announces an unrecognised fault: {}",
        anecdote.headline
    );
    assert!(
        anecdote.narrative.contains("unclassified runtime event"),
        "narrative cites an unclassified runtime event: {}",
        anecdote.narrative
    );
}

// ported: synthesize_anecdote L174, L195-205 -- a novel event asks for no action.
#[test]
fn unclassified_asks_for_no_action() {
    let novel = "disk quota exceeded on volume /mnt/storage";
    let anecdote = render_class(&event(novel), "unclassified");
    assert!(!anecdote.action_required);
}

// ported: synthesize_anecdote L76-93, L124-129 -- every class name in the table maps to its
// identifier, with an arbitrary message, because the class is what selects.
#[test]
fn every_class_name_maps_to_its_identifier() {
    let message = "arbitrary application log text";
    let cases = [
        ("db_connection_exhaustion", "DB_CONNECTION_EXHAUSTION"),
        ("oom_memory_ceiling", "OOM_MEMORY_CEILING"),
        ("auth_security_rejection", "AUTH_SECURITY_REJECTION"),
        ("upstream_timeout", "UPSTREAM_TIMEOUT"),
        ("runtime_panic", "RUNTIME_PANIC"),
        ("bridge_sync_fault", "BRIDGE_SYNC_FAULT"),
    ];
    for (failure, expected) in cases {
        let anecdote = render_class(&event(message), failure);
        assert_eq!(
            anecdote.anecdote_id, expected,
            "class {failure} selects {expected}"
        );
        assert_eq!(anecdote.selector.class(), FaultClass::from_name(failure));
    }
}

// ported: synthesize_anecdote L207-208 -- executive verbosity rewrites the narrative for a
// semantically selected template too.
#[test]
fn executive_verbosity_applies_to_a_typed_selection() {
    let ambiguous = "could not connect to server: token signature invalid";
    let event = event(ambiguous);
    let anecdote = synthesize(
        &Request::new(&event, &templates(), "")
            .with_fault_class("upstream_timeout")
            .with_verbosity(Verbosity::Executive),
    )
    .expect("the vector renders");
    assert!(
        anecdote
            .narrative
            .to_lowercase()
            .contains("upstream dependency delay"),
        "executive narrative names the selected template: {}",
        anecdote.narrative
    );
}
