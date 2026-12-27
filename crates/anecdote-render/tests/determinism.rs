//! Determinism and purity: the same request renders the same bytes, and a render changes nothing.

mod support;

use anecdote_render::{Event, FaultClass, Request, Selector, Templates, Verbosity, synthesize};
use support::{event, render, templates};

/// Every string an anecdote carries, in order, so a comparison is by bytes and by presence.
fn rendered_strings(anecdote: &anecdote_render::Anecdote) -> Vec<String> {
    let mut out = vec![
        anecdote.anecdote_id.to_owned(),
        anecdote.selector.to_string(),
        anecdote.severity.as_str().to_owned(),
        anecdote.headline.clone(),
        anecdote.narrative.clone(),
        anecdote.sanitized_preview.clone(),
        anecdote.customer_impact.clone(),
        anecdote.resolution_guidance.clone(),
        anecdote.log_url.clone(),
        anecdote.action_required.to_string(),
    ];
    out.extend(anecdote.bulletins.iter().cloned());
    out
}

#[test]
fn the_same_request_renders_the_same_bytes() {
    let event = event("could not connect to server: token signature invalid");
    let table = templates();
    let first = synthesize(&Request::new(&event, &table, "a preview")).expect("the vector renders");
    let second =
        synthesize(&Request::new(&event, &table, "a preview")).expect("the vector renders");
    assert_eq!(first, second);
    assert_eq!(rendered_strings(&first), rendered_strings(&second));
}

#[test]
fn the_same_request_renders_the_same_bytes_with_a_missing_timestamp() {
    // The event that used to read the clock. Two renders, at whatever instant they happen, agree
    // byte for byte -- and the time is the marker, not a reading.
    //
    // Shown red before this landed: restoring the reference's wall-clock fallback in the missing
    // timestamp path made this check fail with `left: Some("Time: 16:37:44 UTC")` against
    // `right: Some("Time: just now")`, which is the regression it exists to catch.
    let event = Event::new("pq: too many connections").with_container("checkout");
    let table = templates();
    let first = synthesize(&Request::new(&event, &table, "")).expect("the vector renders");
    let second = synthesize(&Request::new(&event, &table, "")).expect("the vector renders");
    assert_eq!(rendered_strings(&first), rendered_strings(&second));
    assert_eq!(
        first.bulletins.get(1).map(String::as_str),
        Some("Time: just now"),
        "a missing timestamp is a fixed marker, never a clock reading"
    );
}

#[test]
fn the_executive_sentence_is_the_same_every_time() {
    let event = event("bridge=relay");
    let table = templates();
    let first = synthesize(&Request::new(&event, &table, "").with_verbosity(Verbosity::Executive))
        .expect("the vector renders");
    let second = synthesize(&Request::new(&event, &table, "").with_verbosity(Verbosity::Executive))
        .expect("the vector renders");
    assert_eq!(first.narrative, second.narrative);
}

#[test]
fn a_render_does_not_mutate_its_event() {
    let event = event("bridge=relay")
        .with_bridge_protocol("a-b")
        .with_timestamp("2026-10-31T01:02:03-05:00");
    let before = event.clone();
    let _ = render(&event, "a preview");
    assert_eq!(
        event, before,
        "the event is the caller's and is not touched"
    );
}

#[test]
fn a_render_does_not_mutate_its_template_table() {
    let table = templates();
    let before = table.clone();
    let event = event("chatbridge request rejected");
    let _ = synthesize(&Request::new(&event, &table, "")).expect("the vector renders");
    assert_eq!(table, before);
}

#[test]
fn the_marker_order_cannot_change_the_answer() {
    // The marker lists are sets, so two tables built from the same markers in a different order are
    // equal and render identically.
    let forward = Templates::neutral()
        .with_marker(FaultClass::BridgeSyncFault, "chatbridge")
        .with_marker(
            FaultClass::BridgeSyncFault,
            "bridge_classifier=bridge_error",
        );
    let reverse = Templates::neutral()
        .with_marker(
            FaultClass::BridgeSyncFault,
            "bridge_classifier=bridge_error",
        )
        .with_marker(FaultClass::BridgeSyncFault, "chatbridge");
    assert_eq!(forward, reverse);
    let event = event("chatbridge request rejected");
    let first = synthesize(&Request::new(&event, &forward, "")).expect("the vector renders");
    let second = synthesize(&Request::new(&event, &reverse, "")).expect("the vector renders");
    assert_eq!(first, second);
}

#[test]
fn a_repeated_marker_is_one_marker() {
    let once = Templates::neutral().with_marker(FaultClass::RuntimePanic, "core dumped");
    let twice = Templates::neutral()
        .with_marker(FaultClass::RuntimePanic, "core dumped")
        .with_marker(FaultClass::RuntimePanic, "CORE DUMPED");
    assert_eq!(
        once, twice,
        "case and repetition do not make a second marker"
    );
    assert_eq!(
        twice.markers(FaultClass::RuntimePanic).map(|set| set.len()),
        Some(1)
    );
}

#[test]
fn the_neutral_table_is_the_same_table_every_time() {
    assert_eq!(Templates::neutral(), Templates::default());
    assert_eq!(Templates::neutral(), Templates::neutral());
}

#[test]
fn every_selector_renders_a_stable_string() {
    let event = event("pq: too many connections");
    let table = templates();
    let pattern = synthesize(&Request::new(&event, &table, "")).expect("the vector renders");
    assert_eq!(
        pattern.selector.to_string(),
        "pattern:db_connection_exhaustion"
    );
    assert_eq!(pattern.selector.as_str(), "pattern");
    assert_eq!(
        pattern.selector.class(),
        Some(FaultClass::DbConnectionExhaustion)
    );
    assert_eq!(Selector::Generic.as_str(), "generic");
    assert_eq!(Selector::Unclassified.as_str(), "unclassified");
}

#[test]
fn the_bulletins_are_never_empty_and_never_sorted_by_a_rendered_string() {
    // Six bulletins at most, five at least, in a declared order that does not depend on their text.
    let event = event("bridge=relay");
    let anecdote = render(&event, "");
    assert!(anecdote.bulletins.len() >= 5);
    assert!(anecdote.bulletins.len() <= 6);
    assert_eq!(
        anecdote.bulletins.first().map(String::as_str),
        Some("Location: `checkout` on `node-01`")
    );
}
