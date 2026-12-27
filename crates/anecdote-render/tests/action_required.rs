//! The `action_required` checks, ported from the reference's own action-required test.
//!
//! Each check cites the reference function and the lines it covers. The reference adjudicated two
//! historical inconsistencies -- a critical memory class that asked for no action, and a medium
//! authentication class that did -- and these are the checks that record the adjudication.

mod support;

use anecdote_render::{Anecdote, Answer, Decision, Event, Request, synthesize};
use support::{event, render, templates};

/// Render with a decision.
fn with_decision(event: &Event<'_>, decision: &Decision<'_>) -> Anecdote {
    synthesize(&Request::new(event, &templates(), "").with_decision(decision))
        .expect("the vector renders")
}

/// A decision that ran and reports an action it took.
fn acting(reason: &'static str) -> Decision<'static> {
    Decision {
        evaluated: true,
        fault_class: Some("oom_memory_ceiling"),
        action: Some("restart_container"),
        reason_code: Some(reason),
        restart_would_help: Answer::Noul(0.90),
        restart_discards_state: Answer::Noul(0.05),
        ..Decision::default()
    }
}

// ported: synthesize_anecdote L175-181 -- a gate that satisfied its thresholds asks for action.
#[test]
fn gate_that_satisfies_thresholds_asks_for_action() {
    let event = event("fatal error: runtime: out of memory");
    let anecdote = with_decision(&event, &acting("thresholds_satisfied"));
    assert!(anecdote.action_required);
}

// ported: synthesize_anecdote L182-187 -- a gate that withheld the action does not.
#[test]
fn gate_that_withholds_the_action_asks_for_none() {
    let event = event("fatal error: runtime: out of memory");
    let decision = Decision {
        evaluated: true,
        fault_class: Some("oom_memory_ceiling"),
        action: Some("none"),
        reason_code: Some("threshold_failed"),
        restart_would_help: Answer::Noul(0.40),
        restart_discards_state: Answer::Noul(0.75),
        ..Decision::default()
    };
    let anecdote = with_decision(&event, &decision);
    assert!(!anecdote.action_required);
}

// ported: synthesize_anecdote L26-33, L174 -- the memory class's own default asks for no action,
// whatever its critical severity. Recorded, not tidied.
#[test]
fn memory_class_default_asks_for_no_action() {
    let anecdote = render(&event("fatal error: runtime: out of memory"), "");
    assert!(!anecdote.action_required);
    assert_eq!(anecdote.severity.as_str(), "CRITICAL");
}

// ported: synthesize_anecdote L175-181 -- under a gate reporting a safe restart, the memory class's
// answer flips to yes.
#[test]
fn gate_with_a_safe_restart_flips_the_memory_class_to_action() {
    let event = event("fatal error: runtime: out of memory");
    let decision = Decision {
        evaluated: true,
        fault_class: Some("oom_memory_ceiling"),
        action: Some("restart_container"),
        reason_code: Some("thresholds_satisfied"),
        ..Decision::default()
    };
    let anecdote = with_decision(&event, &decision);
    assert!(anecdote.action_required);
}

// ported: synthesize_anecdote L42, L174 -- the authentication class's own default asks for action.
#[test]
fn authentication_class_default_asks_for_action() {
    let anecdote = render(&event("401 unauthorized: jwt expired"), "");
    assert!(anecdote.action_required);
}

// ported: synthesize_anecdote L182-187 -- under a gate that says severity does not permit the
// action, the authentication class's answer flips to no.
#[test]
fn gate_severity_withholding_flips_the_authentication_class() {
    let event = event("401 unauthorized: jwt expired");
    let decision = Decision {
        evaluated: true,
        fault_class: Some("auth_security_rejection"),
        action: Some("none"),
        reason_code: Some("severity_not_permitted"),
        ..Decision::default()
    };
    let anecdote = with_decision(&event, &decision);
    assert!(!anecdote.action_required);
}

// ported: synthesize_anecdote L174 -- with no gate, the database class's default stands.
#[test]
fn database_class_default_stands_without_a_gate() {
    let anecdote = render(&event("pq: too many connections"), "");
    assert!(!anecdote.action_required);
}

// ported: synthesize_anecdote L174 -- with no gate, the panic class's default stands.
#[test]
fn panic_class_default_stands_without_a_gate() {
    let anecdote = render(&event("panic: nil dereference"), "");
    assert!(anecdote.action_required);
}
