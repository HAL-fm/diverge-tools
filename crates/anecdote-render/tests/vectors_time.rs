//! The timestamp vectors: which forms render a reading, which render the marker, and what an
//! offset does.

mod support;

use anecdote_render::{Event, Field};
use support::{event, render};

/// The `Time:` bulletin for one timestamp, with the label removed.
fn reading(timestamp: &str) -> String {
    let event = event("arbitrary application log text").with_timestamp(timestamp);
    let anecdote = render(&event, "");
    anecdote
        .bulletins
        .get(1)
        .and_then(|line| line.strip_prefix("Time: "))
        .unwrap_or("<no time bulletin>")
        .to_owned()
}

/// Input, and the reading the reference rendered for it -- except where an offset had to be
/// applied, which is marked.
const ACCEPTED: [(&str, &str); 14] = [
    ("2026-10-31T01:02:03Z", "01:02:03 UTC"),
    ("2026-10-31T01:02:03+00:00", "01:02:03 UTC"),
    ("2026-10-31T01:02:03", "01:02:03 UTC"),
    ("2026-10-31 01:02:03", "01:02:03 UTC"),
    ("2026-10-31t01:02:03", "01:02:03 UTC"),
    ("2026-10-31T01:02:03.500", "01:02:03 UTC"),
    ("2026-10-31T01:02:03,500", "01:02:03 UTC"),
    ("20261031T010203Z", "01:02:03 UTC"),
    ("2026-10-31T01:02", "01:02:00 UTC"),
    ("2026-10-31", "00:00:00 UTC"),
    ("20261031", "00:00:00 UTC"),
    // gotcha 2: the offset is applied, where the reference labelled the local clock UTC.
    ("2026-10-31T01:02:03-05:00", "06:02:03 UTC"),
    // The reference's parser read an hour of 24 as the next midnight, and only at midnight.
    ("2026-10-31T24:00:00", "00:00:00 UTC"),
    ("2026-10-31T24:00:00.000", "00:00:00 UTC"),
];

#[test]
fn every_accepted_form_renders_its_reading() {
    for (input, expected) in ACCEPTED {
        assert_eq!(reading(input), expected, "input {input:?}");
    }
}

#[test]
fn an_offset_moves_the_reading_into_utc() {
    // gotcha 2: the reference parsed `-05:00` and rendered `01:02:03 UTC`, which was wrong by five
    // hours. The label now tells the truth, including across midnight.
    assert_eq!(reading("2026-10-31T01:02:03-05:00"), "06:02:03 UTC");
    assert_eq!(reading("2026-10-31T01:02:03+05:30"), "19:32:03 UTC");
    assert_eq!(reading("2026-10-31T01:02:03+05"), "20:02:03 UTC");
    assert_eq!(reading("2026-10-31T01:02:03+0530"), "19:32:03 UTC");
    assert_eq!(reading("2026-10-31T01:02:03-05:00:30"), "06:02:33 UTC");
    // Midnight rollover: the date is discarded, the reading is the same clock cycle.
    assert_eq!(reading("2026-10-31T00:30:00+05:30"), "19:00:00 UTC");
}

/// Values the reference answered `just now` for, because its parse raised.
const UNREADABLE: [&str; 12] = [
    "garbage",
    "01:02:03",
    "2026-10-31T01:02:03z",
    "2026-10-31T24:00:01",
    "2026-10-31T24:01:00",
    "2026-10-31T24:00:00.5",
    "2026-02-30T01:02:03",
    "2026-13-01",
    "2026-10-31T01:02:60",
    "2026-1-1",
    "2026-10-31T01:02:03.500+25:00",
    "",
];

#[test]
fn an_unreadable_value_renders_the_marker() {
    for input in UNREADABLE {
        assert_eq!(reading(input), "just now", "input {input:?}");
    }
}

#[test]
fn the_marker_is_also_rendered_on_a_class_template() {
    let event = event("panic: nil dereference").with_timestamp("garbage");
    let anecdote = render(&event, "");
    assert!(anecdote.narrative.starts_with("At just now, "));
    assert!(
        anecdote
            .bulletins
            .get(1)
            .is_some_and(|line| line == "Time: just now")
    );
}

// gotcha 1: a missing timestamp used to read the wall clock, so the same event rendered
// differently on every call. It now renders a fixed marker, or the caller's instant.
#[test]
fn a_missing_timestamp_renders_the_fixed_marker() {
    let event = Event::new("arbitrary application log text")
        .with_tenant("tenant-a")
        .with_container("checkout");
    let anecdote = render(&event, "");
    assert_eq!(
        anecdote.bulletins.get(1).map(String::as_str),
        Some("Time: just now")
    );
}

#[test]
fn a_null_or_empty_timestamp_renders_the_fixed_marker() {
    for timestamp in [Field::Null, Field::Text("")] {
        let event = event("arbitrary application log text").with_timestamp(timestamp);
        assert_eq!(reading_from(&event), "just now");
    }
}

#[test]
fn the_callers_instant_stands_in_for_a_missing_timestamp() {
    let event = Event::new("arbitrary application log text");
    let table = support::templates();
    let anecdote = anecdote_render::synthesize(
        &anecdote_render::Request::new(&event, &table, "").with_now("2026-12-01T09:08:07Z"),
    )
    .expect("the vector renders");
    assert_eq!(
        anecdote.bulletins.get(1).map(String::as_str),
        Some("Time: 09:08:07 UTC")
    );
}

#[test]
fn the_callers_instant_does_not_override_a_readable_timestamp() {
    let event = event("arbitrary application log text").with_timestamp("2026-10-31T01:02:03Z");
    let table = support::templates();
    let anecdote = anecdote_render::synthesize(
        &anecdote_render::Request::new(&event, &table, "").with_now("2026-12-01T09:08:07Z"),
    )
    .expect("the vector renders");
    assert_eq!(
        anecdote.bulletins.get(1).map(String::as_str),
        Some("Time: 01:02:03 UTC")
    );
}

#[test]
fn an_unreadable_instant_falls_back_to_the_marker() {
    let event = Event::new("arbitrary application log text");
    let table = support::templates();
    let anecdote = anecdote_render::synthesize(
        &anecdote_render::Request::new(&event, &table, "").with_now("later"),
    )
    .expect("the vector renders");
    assert_eq!(
        anecdote.bulletins.get(1).map(String::as_str),
        Some("Time: just now")
    );
}

#[test]
fn a_timestamp_that_is_not_text_renders_the_marker() {
    // The reference's parse raised on an integer and its handler answered `just now`.
    let event = event("arbitrary application log text").with_timestamp(12345i64);
    assert_eq!(reading_from(&event), "just now");
}

/// The `Time:` bulletin for an event that is already built.
fn reading_from(event: &Event<'_>) -> String {
    let anecdote = render(event, "");
    anecdote
        .bulletins
        .get(1)
        .and_then(|line| line.strip_prefix("Time: "))
        .unwrap_or("<no time bulletin>")
        .to_owned()
}
