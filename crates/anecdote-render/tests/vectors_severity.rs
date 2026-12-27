//! The severity vectors: the generic path reads the status code, every other path reads its
//! template.

mod support;

use anecdote_render::{Event, Field, RenderError, Severity};
use support::{event, refuse, render};

/// The severity of the generic path at one status code.
fn severity_at(status: i64) -> Severity {
    let event = event("arbitrary application log text").with_status(status);
    render(&event, "").severity
}

#[test]
fn the_generic_path_reads_the_status_code() {
    assert_eq!(severity_at(500), Severity::High);
    assert_eq!(severity_at(503), Severity::High);
    assert_eq!(severity_at(499), Severity::Medium);
    assert_eq!(severity_at(404), Severity::Medium);
    assert_eq!(severity_at(200), Severity::Medium);
    // The boundary itself: 500 is high, 499 is not.
    assert_eq!(severity_at(499), Severity::Medium);
    assert_eq!(severity_at(500), Severity::High);
    assert_eq!(severity_at(-1), Severity::Medium, "below 500 is medium");
    assert_eq!(severity_at(0), Severity::Medium);
}

#[test]
fn an_absent_status_is_500() {
    let event = Event::new("arbitrary application log text");
    let anecdote = render(&event, "");
    assert_eq!(anecdote.severity, Severity::High);
    assert!(
        anecdote.narrative.contains("status code 500"),
        "an absent status renders 500: {}",
        anecdote.narrative
    );
}

#[test]
fn the_generic_narrative_names_the_status() {
    for status in [200, 404, 500, 503] {
        let event = event("arbitrary application log text").with_status(status);
        let anecdote = render(&event, "");
        assert!(
            anecdote
                .narrative
                .contains(&format!("returned status code {status}")),
            "status {status} is in the narrative: {}",
            anecdote.narrative
        );
    }
}

#[test]
fn a_class_template_keeps_its_own_severity() {
    // The status code only decides the generic path; a matched class carries its template's
    // severity whatever the status says.
    let event = event("panic: nil dereference").with_status(200);
    let anecdote = render(&event, "");
    assert_eq!(anecdote.severity, Severity::High);
    assert!(anecdote.headline.starts_with("[HIGH] "));
}

#[test]
fn a_status_that_is_not_an_integer_is_refused() {
    // gotcha 4: the reference compared a string status and raised a `TypeError`, and compared a
    // boolean as 1 and interpolated `True`. Both are refused here with one stable code.
    for status in [Field::Text("500"), Field::Boolean(true), Field::Null] {
        let event = event("arbitrary application log text").with_status(status);
        let refused = refuse(&event);
        assert_eq!(refused.code(), "status_not_numeric");
        assert_eq!(refused, RenderError::StatusNotNumeric);
    }
}
