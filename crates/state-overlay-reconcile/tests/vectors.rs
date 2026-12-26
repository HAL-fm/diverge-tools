//! The port against the reference's own answers.
//!
//! `scripts/ref-reconcile` carries the reference package (one comment neutralised, named in that file) and
//! runs a fixed table of cases through it. `tests/vectors/reference.json` is that run. Each case below states
//! its input, asserts the **reference's** recorded answer against the file, and asserts the port's answer
//! against the same record — so a divergence cannot be silent, and a regenerated vector that changes is a
//! test failure rather than an updated expectation.
//!
//! Regenerate with:
//!     cd scripts/ref-reconcile && go run . > ../../crates/state-overlay-reconcile/tests/vectors/reference.json

use std::collections::BTreeMap;
use std::time::Duration;

use serde_json::Value;
use state_overlay_reconcile::{
    Entry, Key, Reason, Rejection, State, Timestamp, project, resolve, sweep,
};

const NOW: i64 = 1_767_225_600; // 2026-01-01T00:00:00Z
const HOUR: Duration = Duration::from_secs(3600);

fn now() -> Timestamp {
    Timestamp::from_secs(NOW)
}

fn vectors() -> BTreeMap<String, Value> {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/vectors/reference.json");
    let text = std::fs::read_to_string(path).expect("the reference vectors");
    let value: Value = serde_json::from_str(&text).expect("valid json");
    value["cases"]
        .as_array()
        .expect("a case list")
        .iter()
        .map(|case| {
            (
                case["case"].as_str().expect("a name").to_owned(),
                case.clone(),
            )
        })
        .collect()
}

fn case<'a>(vectors: &'a BTreeMap<String, Value>, name: &str) -> &'a Value {
    vectors
        .get(name)
        .unwrap_or_else(|| panic!("the reference has no case {name:?}"))
}

fn recorded_resolved(case: &Value) -> BTreeMap<String, String> {
    case["resolved"]
        .as_object()
        .expect("a resolved map")
        .iter()
        .map(|(key, value)| (key.clone(), value.as_str().expect("a string").to_owned()))
        .collect()
}

fn recorded_backflow(case: &Value) -> Vec<String> {
    match case.get("backflow_after") {
        None => Vec::new(),
        Some(value) => value
            .as_array()
            .expect("a key list")
            .iter()
            .map(|key| key.as_str().expect("a string").to_owned())
            .collect(),
    }
}

/// `(key, value, delete, reason)` per rejection, as the reference recorded them.
fn recorded_rejections(case: &Value) -> Vec<(String, String, bool, String)> {
    match case.get("rejections") {
        None => Vec::new(),
        Some(value) => value
            .as_array()
            .expect("a rejection list")
            .iter()
            .map(|rejection| {
                (
                    rejection["key"].as_str().expect("a key").to_owned(),
                    rejection["value"].as_str().unwrap_or_default().to_owned(),
                    rejection["delete"].as_bool().unwrap_or(false),
                    rejection["reason"].as_str().expect("a reason").to_owned(),
                )
            })
            .collect(),
    }
}

fn port_rejections(rejections: Vec<Rejection>) -> Vec<(String, String, bool, String)> {
    rejections
        .into_iter()
        .map(|rejection| {
            (
                rejection.key.as_str().to_owned(),
                rejection.entry.value_of().unwrap_or_default().to_owned(),
                rejection.entry.is_delete(),
                rejection.reason.as_str().to_owned(),
            )
        })
        .collect()
}

fn backflow_keys(state: &State) -> Vec<String> {
    state
        .backflow
        .keys()
        .map(|key| key.as_str().to_owned())
        .collect()
}

/// A state with a declared base, in the reference's shape.
fn state(declared: &[(&str, &str)], backflow: &[(&str, Entry)]) -> State {
    let mut state = State::new();
    for (key, value) in declared {
        state
            .declare(key, *value)
            .expect("a key the reference used");
    }
    for (key, entry) in backflow {
        state
            .backflow
            .insert(Key::parse(key).expect("a key"), entry.clone());
    }
    state
}

fn value(text: &str) -> Entry {
    Entry::value(text, now(), 0)
}

fn tombstone() -> Entry {
    Entry::delete(now(), 0)
}

#[test]
fn resolve_reproduces_the_reference() {
    let vectors = vectors();

    type Fixture<'a> = (&'a str, &'a [(&'a str, &'a str)], &'a [(&'a str, Entry)]);
    let cases: &[Fixture<'_>] = &[
        (
            "resolve_overlays_backflow_on_declared",
            &[("a", "base"), ("b", "base")],
            &[("b", value("in-flight"))],
        ),
        (
            "resolve_hides_a_tombstone",
            &[("a", "base"), ("b", "base")],
            &[("b", tombstone())],
        ),
        (
            "resolve_keeps_unrelated_declared_keys",
            &[("a", "base"), ("b", "base"), ("c", "base")],
            &[("b", value("in-flight")), ("c", tombstone())],
        ),
        (
            "resolve_adds_a_key_declared_does_not_have",
            &[("a", "base")],
            &[("new", value("in-flight"))],
        ),
        (
            "resolve_hides_a_tombstone_for_an_absent_key",
            &[("a", "base")],
            &[("gone", tombstone())],
        ),
        (
            "resolve_with_empty_overlay_is_declared",
            &[("a", "base")],
            &[],
        ),
    ];

    for (name, declared, backflow) in cases {
        let state = state(declared, backflow);
        let expected = recorded_resolved(case(&vectors, name));
        assert_eq!(resolve(&state), expected, "{name}");
        // And the same answer through the method, so the two entry points cannot fork.
        assert_eq!(state.resolve(), expected, "{name} (method)");
    }
}

#[test]
fn project_reproduces_the_reference() {
    let vectors = vectors();

    struct Case {
        name: &'static str,
        backflow: Vec<(&'static str, Entry)>,
        declared: Vec<(&'static str, &'static str)>,
    }

    let cases = [
        Case {
            name: "project_confirms_a_matching_value",
            backflow: vec![("a", value("v"))],
            declared: vec![("a", "v")],
        },
        Case {
            name: "project_confirms_a_tombstone_when_the_key_is_gone",
            backflow: vec![("a", tombstone())],
            declared: vec![("b", "kept")],
        },
        Case {
            name: "project_rejects_a_value_overwritten",
            backflow: vec![("a", value("in-flight"))],
            declared: vec![("a", "different")],
        },
        Case {
            name: "project_leaves_an_unconfirmed_value",
            backflow: vec![("a", value("pending"))],
            declared: vec![("b", "unrelated")],
        },
        Case {
            name: "project_leaves_a_value_when_declared_is_empty",
            backflow: vec![("a", value("pending"))],
            declared: vec![],
        },
        Case {
            name: "project_leaves_a_tombstone_when_the_key_came_back",
            backflow: vec![("a", tombstone())],
            declared: vec![("a", "still-here")],
        },
        Case {
            name: "project_replaces_declared_wholesale",
            backflow: vec![],
            declared: vec![("fresh", "base")],
        },
    ];

    for case_input in cases {
        let mut state = state(&[], &case_input.backflow);
        let declared: BTreeMap<String, String> = case_input
            .declared
            .iter()
            .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
            .collect();
        let rejections = project(&mut state, declared, 1).expect("a projection");

        let recorded = case(&vectors, case_input.name);
        assert_eq!(
            port_rejections(rejections),
            recorded_rejections(recorded),
            "{}: rejections differ",
            case_input.name
        );
        assert_eq!(
            backflow_keys(&state),
            recorded_backflow(recorded),
            "{}: the overlay differs after the pass",
            case_input.name
        );
    }
}

#[test]
fn sweep_reproduces_the_reference() {
    let vectors = vectors();

    struct Case {
        name: &'static str,
        backflow: Vec<(&'static str, Entry)>,
    }

    let cases = [
        Case {
            name: "sweep_drops_entries_at_or_past_max_age",
            backflow: vec![
                ("old", Entry::value("v", now().shifted_secs(-7200), 0)),
                ("new", Entry::value("v", now().shifted_secs(-600), 0)),
            ],
        },
        Case {
            name: "sweep_drops_an_entry_exactly_at_max_age",
            backflow: vec![("edge", Entry::value("v", now().shifted_secs(-3600), 0))],
        },
        Case {
            name: "sweep_keeps_an_entry_just_under_max_age",
            backflow: vec![(
                "edge",
                Entry::value("v", now().shifted_secs(-3600).shifted_nanos(1), 0),
            )],
        },
        Case {
            name: "sweep_keeps_an_entry_whose_clock_is_ahead",
            backflow: vec![("ahead", Entry::value("v", now().shifted_secs(3600), 0))],
        },
        Case {
            name: "sweep_reports_a_tombstone_as_a_deletion",
            backflow: vec![("gone", Entry::delete(now().shifted_secs(-7200), 0))],
        },
        Case {
            name: "sweep_of_a_fresh_overlay_drops_nothing",
            backflow: vec![("a", Entry::value("v", now(), 0))],
        },
    ];

    for case_input in cases {
        let mut state = state(&[], &case_input.backflow);
        let rejections = sweep(&mut state, now(), HOUR);

        let recorded = case(&vectors, case_input.name);
        assert_eq!(
            port_rejections(rejections),
            recorded_rejections(recorded),
            "{}: rejections differ",
            case_input.name
        );
        assert_eq!(
            backflow_keys(&state),
            recorded_backflow(recorded),
            "{}: the overlay differs after the pass",
            case_input.name
        );
    }
}

#[test]
fn the_vector_file_covers_every_case_the_harness_runs() {
    let vectors = vectors();
    assert_eq!(vectors.len(), 19, "the harness's case count moved");
    for required in [
        "resolve_overlays_backflow_on_declared",
        "project_confirms_a_matching_value",
        "project_rejects_a_value_overwritten",
        "sweep_drops_an_entry_exactly_at_max_age",
        "sweep_keeps_an_entry_whose_clock_is_ahead",
    ] {
        assert!(vectors.contains_key(required), "{required} is missing");
    }
}

#[test]
fn a_rejection_names_the_reason_the_reference_named() {
    // The two reasons are the consumer's vocabulary: a subscriber acts differently on "the value never
    // stuck" than on "nobody ever confirmed it".
    let vectors = vectors();
    let recorded = recorded_rejections(case(&vectors, "project_rejects_a_value_overwritten"));
    assert_eq!(recorded[0].3, "overwritten");
    let recorded = recorded_rejections(case(&vectors, "sweep_drops_entries_at_or_past_max_age"));
    assert_eq!(recorded[0].3, "unconfirmed");

    assert_eq!(Reason::Overwritten.as_str(), "overwritten");
    assert_eq!(Reason::Unconfirmed.as_str(), "unconfirmed");
}
