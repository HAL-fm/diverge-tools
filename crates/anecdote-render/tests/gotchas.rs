//! The gotchas, each with the reference's answer recorded beside this crate's.
//!
//! Where the crate keeps a reference quirk the test says so; where it deviates the test says why
//! and pins the deviation, so a later reader can tell a decision from a drift.

mod support;

use anecdote_render::{Answer, Decision, Event, Field, RenderError, Request, Selector, synthesize};
use support::{event, refuse, render, templates};

// --- gotcha 1: a missing timestamp no longer reads the clock ----------------------------

#[test]
fn gotcha_1_a_missing_timestamp_renders_a_fixed_marker() {
    // The reference answered `timestamp or datetime.utcnow()`: the same event rendered differently
    // on every call, and two calls a second apart disagreed. Here the timestamp is the caller's,
    // and its absence is a marker.
    let event = Event::new("arbitrary application log text").with_container("checkout");
    assert_eq!(
        render(&event, "").bulletins.get(1).map(String::as_str),
        Some("Time: just now")
    );
    assert_eq!(
        render(&event, "").bulletins.get(1).map(String::as_str),
        Some("Time: just now"),
        "the second render says the same thing"
    );
}

#[test]
fn gotcha_1_the_instant_is_an_argument_not_a_reading() {
    // A caller with a clock of its own passes the instant; the crate never asks the machine.
    let event = Event::new("arbitrary application log text");
    let table = templates();
    let first = synthesize(&Request::new(&event, &table, "").with_now("2026-12-01T09:08:07Z"))
        .expect("the vector renders");
    let second = synthesize(&Request::new(&event, &table, "").with_now("2026-12-01T09:08:07Z"))
        .expect("the vector renders");
    assert_eq!(first, second);
    assert_eq!(
        first.bulletins.get(1).map(String::as_str),
        Some("Time: 09:08:07 UTC")
    );
}

// --- gotcha 2: an offset is converted, not relabelled ----------------------------------

#[test]
fn gotcha_2_an_offset_moves_the_reading_into_utc() {
    // The reference parsed the offset and then printed the local wall clock with a `UTC` label:
    // `2026-10-31T01:02:03-05:00` rendered `01:02:03 UTC`, five hours wrong. The label is now true.
    let west = event("arbitrary application log text").with_timestamp("2026-10-31T01:02:03-05:00");
    assert_eq!(
        render(&west, "").bulletins.get(1).map(String::as_str),
        Some("Time: 06:02:03 UTC"),
        "the reference's answer was 01:02:03 UTC"
    );
    let east = event("arbitrary application log text").with_timestamp("2026-10-31T01:02:03+05:30");
    assert_eq!(
        render(&east, "").bulletins.get(1).map(String::as_str),
        Some("Time: 19:32:03 UTC"),
        "the reference's answer was 01:02:03 UTC"
    );
    // A reading with no offset, or with a zero one, is unchanged, which is what makes the two
    // implementations agree wherever an offset is absent.
    for timestamp in [
        "2026-10-31T01:02:03",
        "2026-10-31T01:02:03Z",
        "2026-10-31T01:02:03+00:00",
    ] {
        let event = event("arbitrary application log text").with_timestamp(timestamp);
        assert_eq!(
            render(&event, "").bulletins.get(1).map(String::as_str),
            Some("Time: 01:02:03 UTC"),
            "timestamp {timestamp:?}"
        );
    }
}

// --- gotcha 3: an unknown class is reported, not hidden --------------------------------

#[test]
fn gotcha_3_the_selector_names_the_step_that_chose() {
    // The reference could not say which step chose. Every step is now a distinct value, so a
    // misspelt class shows up as `pattern` or `generic` rather than as a judgement.
    let table = templates();
    let database = event("pq: too many connections");
    let plain = synthesize(&Request::new(&database, &table, "")).expect("the vector renders");
    assert_eq!(
        plain.selector,
        Selector::Pattern(anecdote_render::FaultClass::DbConnectionExhaustion)
    );
    assert_eq!(plain.selector.as_str(), "pattern");

    let explicit = synthesize(
        &Request::new(&database, &table, "").with_fault_class("db_connection_exhaustion"),
    )
    .expect("the vector renders");
    assert_eq!(explicit.selector.as_str(), "explicit_class");

    let misspelt = synthesize(
        &Request::new(&database, &table, "").with_fault_class("db_connection_exhausted"),
    )
    .expect("the vector renders");
    assert_eq!(
        misspelt.selector.as_str(),
        "pattern",
        "a misspelt name falls through and says so"
    );

    let novel = synthesize(&Request::new(&database, &table, "").with_fault_class("unclassified"))
        .expect("the vector renders");
    assert_eq!(novel.selector.as_str(), "unclassified");

    let unmatched = support::event("arbitrary application log text");
    let generic = synthesize(&Request::new(&unmatched, &table, "")).expect("the vector renders");
    assert_eq!(generic.selector.as_str(), "generic");
}

#[test]
fn gotcha_3_an_unknown_class_still_hides_the_decisions_class() {
    // Measured: the explicit name wins the choice and then fails to resolve, so the decision's
    // class is never consulted -- a message nothing matches is generic, not a panic. Kept for
    // parity, and the selector `generic` is the visible trace of it.
    let decision = Decision {
        fault_class: Some("runtime_panic"),
        ..Decision::default()
    };
    let event = event("disk quota exceeded on volume /mnt/storage");
    let table = templates();
    let hidden = synthesize(
        &Request::new(&event, &table, "")
            .with_fault_class("no_such")
            .with_decision(&decision),
    )
    .expect("the vector renders");
    assert_eq!(hidden.selector, Selector::Generic);

    let inherited = synthesize(&Request::new(&event, &table, "").with_decision(&decision))
        .expect("the vector renders");
    assert_eq!(
        inherited.selector,
        Selector::DecisionClass(anecdote_render::FaultClass::RuntimePanic)
    );
}

// --- gotcha 4: malformed input is a typed error with a stable code ---------------------

#[test]
fn gotcha_4_a_field_that_is_not_text_is_refused() {
    // The reference raised on one of these (`re.search` over a number) and interpolated the rest.
    let cases = [
        (Field::Null, "tenant"),
        (Field::Integer(7), "tenant"),
        (Field::Boolean(false), "tenant"),
    ];
    for (field, name) in cases {
        let event = event("pq: too many connections").with_tenant(field);
        assert_eq!(refuse(&event), RenderError::FieldNotText { field: name });
        assert_eq!(refuse(&event).code(), "field_not_text");
    }
    for field in [Field::Null, Field::Integer(6155)] {
        let event = event("pq: too many connections").with_raw_message(field);
        assert_eq!(
            refuse(&event),
            RenderError::FieldNotText {
                field: "raw_message"
            }
        );
    }
    let null_container = event("pq: too many connections").with_container(Field::Null);
    assert_eq!(
        refuse(&null_container),
        RenderError::FieldNotText { field: "container" }
    );
    let boolean_host = event("pq: too many connections").with_hostname(Field::Boolean(true));
    assert_eq!(
        refuse(&boolean_host),
        RenderError::FieldNotText { field: "hostname" }
    );
}

#[test]
fn gotcha_4_a_status_that_is_not_an_integer_is_refused() {
    for field in [Field::Text("500"), Field::Boolean(true), Field::Null] {
        let event = event("arbitrary application log text").with_status(field);
        assert_eq!(refuse(&event), RenderError::StatusNotNumeric);
    }
}

#[test]
fn gotcha_4_a_score_that_is_not_a_number_is_refused() {
    let decision = Decision {
        evaluated: true,
        action: Some("none"),
        reason_code: Some("gate_disabled"),
        restart_would_help: Answer::Text("high"),
        restart_discards_state: Answer::Noul(0.1),
        ..Decision::default()
    };
    let event = event("pq: too many connections");
    let table = templates();
    let refused = synthesize(&Request::new(&event, &table, "").with_decision(&decision))
        .expect_err("a word is not a score");
    assert_eq!(
        refused,
        RenderError::ScoreNotNumeric {
            question: "restart_would_help"
        }
    );
    assert_eq!(refused.code(), "score_not_numeric");
}

#[test]
fn gotcha_4_an_answer_that_is_not_an_object_is_refused() {
    let decision = Decision {
        evaluated: true,
        action: Some("none"),
        reason_code: Some("gate_disabled"),
        restart_would_help: Answer::Other("0.9"),
        ..Decision::default()
    };
    let event = event("pq: too many connections");
    let table = templates();
    let refused = synthesize(&Request::new(&event, &table, "").with_decision(&decision))
        .expect_err("a bare number is not an answer");
    assert_eq!(
        refused,
        RenderError::AnswerNotObject {
            question: "restart_would_help"
        }
    );
    assert_eq!(refused.code(), "answer_not_object");
}

#[test]
fn gotcha_4_a_score_outside_the_unit_interval_is_refused() {
    for (answer, code) in [
        (Answer::Noul(f64::NAN), "score_not_finite"),
        (Answer::Noul(f64::INFINITY), "score_not_finite"),
        (Answer::Noul(1.5), "score_out_of_range"),
        (Answer::Noul(-0.1), "score_out_of_range"),
    ] {
        let decision = Decision {
            evaluated: true,
            action: Some("none"),
            reason_code: Some("gate_disabled"),
            restart_would_help: answer,
            restart_discards_state: Answer::Noul(0.1),
            ..Decision::default()
        };
        let event = event("pq: too many connections");
        let table = templates();
        let refused = synthesize(&Request::new(&event, &table, "").with_decision(&decision))
            .expect_err("the score is refused");
        assert_eq!(refused.code(), code, "score {answer:?}");
    }
}

#[test]
fn gotcha_4_the_shapes_that_cannot_be_spelled_are_compile_errors() {
    // A payload that is not a mapping, an `event_meta` that is not a mapping and a `host_meta` that
    // is not a mapping have no value in this crate's types: the event *is* the fields. The
    // reference raised `AttributeError` on all three.
    let event = event("pq: too many connections");
    assert_eq!(
        event.raw_message().as_text(),
        Some("pq: too many connections")
    );
    assert_eq!(event.tenant().as_text(), Some("tenant-a"));
}

#[test]
fn gotcha_4_the_first_malformed_field_in_the_read_order_is_the_one_reported() {
    let event = Event::new(Field::Integer(1))
        .with_tenant(Field::Null)
        .with_container(Field::Null)
        .with_status(Field::Text("500"));
    assert_eq!(
        refuse(&event),
        RenderError::FieldNotText { field: "tenant" },
        "the read order is tenant, message, container, host, status, bridge"
    );
}

// --- gotcha 5: the sanitizer is the caller's -------------------------------------------

#[test]
fn gotcha_5_the_preview_is_not_a_second_sanitizer() {
    // The preview arrives already sanitized. This crate caps it and never rewrites it, so a caller
    // that forgets to sanitize gets its own line back -- visibly, rather than a half-redacted one
    // from a second implementation of the same rules.
    let raw = "connect 10.0.0.5 failed password=hunter2";
    let event = event("pq: too many connections");
    let anecdote = render(&event, raw);
    assert_eq!(anecdote.sanitized_preview, raw);
    assert!(
        anecdote.sanitized_preview.contains("10.0.0.5"),
        "this crate did not redact: {:?}",
        anecdote.sanitized_preview
    );
}

#[test]
fn gotcha_5_the_cap_is_characters_not_bytes() {
    let accented = "\u{e9}".repeat(400);
    let event = event("pq: too many connections");
    let anecdote = render(&event, &accented);
    assert_eq!(anecdote.sanitized_preview.chars().count(), 250);
    assert_eq!(anecdote.sanitized_preview.len(), 500);
}

// --- gotcha 6: substring and order sensitivity ----------------------------------------

#[test]
fn gotcha_6_a_marker_matches_inside_another_word() {
    // `oom` inside `boom`. The typed fault class is the intended override.
    let event = event("boom boom");
    assert_eq!(render(&event, "").anecdote_id, "OOM_MEMORY_CEILING");
    let overridden =
        synthesize(&Request::new(&event, &templates(), "").with_fault_class("runtime_panic"))
            .expect("the vector renders");
    assert_eq!(overridden.anecdote_id, "RUNTIME_PANIC");
}

#[test]
fn gotcha_6_the_declared_order_decides_an_ambiguous_message() {
    let ambiguous = "could not connect to server: token signature invalid";
    let event = event(ambiguous);
    assert_eq!(render(&event, "").anecdote_id, "DB_CONNECTION_EXHAUSTION");
    let overridden = synthesize(
        &Request::new(&event, &templates(), "").with_fault_class("auth_security_rejection"),
    )
    .expect("the vector renders");
    assert_eq!(overridden.anecdote_id, "AUTH_SECURITY_REJECTION");
}

// --- gotcha 8: a field that is not text is malformed, not rendered ---------------------

#[test]
fn gotcha_8_a_non_string_field_is_refused_rather_than_rendered() {
    // The reference interpolated Python's rendering: a numeric bridge field became `5`, a boolean
    // `True`, a null tenant `None`, and a boolean status compared as 1 and rendered `True`.
    let numeric_bridge = event("bridge sync failed").with_bridge_protocol(Field::Integer(5));
    assert_eq!(
        refuse(&numeric_bridge),
        RenderError::FieldNotText {
            field: "bridge_protocol"
        }
    );
    let null_container = event("pq: too many connections").with_container(Field::Null);
    assert_eq!(
        refuse(&null_container),
        RenderError::FieldNotText { field: "container" }
    );
    let boolean_status = event("arbitrary application log text").with_status(Field::Boolean(true));
    assert_eq!(refuse(&boolean_status), RenderError::StatusNotNumeric);
}
