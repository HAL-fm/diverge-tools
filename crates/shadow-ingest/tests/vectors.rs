//! The port against the reference's own answers, recorded in `tests/vectors/reference.json`.
//!
//! Each case asserts the recorded answer, and a case that carries `port` asserts the divergence
//! instead - with its reason on the same line, and with a check that the two answers really differ,
//! so a stale divergence cannot sit in the file pretending to be evidence.
//!
//! The cases are cited by the reference module they came from, `tests/test_shadow.py`, and by what
//! each covers. The source's own test names carry four product names, so the names here say which
//! shape a case belongs to and the file records what it does.

mod support;

use serde_json::Value;
use shadow_ingest::{Source, Target, Timestamp, strip_html};
use support::{
    cases, check, config, map_federated, map_feed, map_public_record, map_syndication,
    recorded_target, target, vectors,
};

fn case_target(case: &Value) -> Target {
    let name = case["target"].as_str().expect("a recorded target name");
    recorded_target(name)
}

#[test]
fn syndication_items_match_the_reference() {
    // ported: tests/test_shadow.py::TestParsers, the syndication case and its edge shapes
    let vectors = vectors();
    let config = config();
    let cases = cases(&vectors["syndication"]);
    assert!(cases.len() >= 9, "the syndication case set shrank");
    for (name, case) in cases {
        let record = map_syndication(&case["input"], &case_target(&case), &config);
        check(&name, &case, record);
    }
}

#[test]
fn federated_statuses_match_the_reference() {
    // ported: tests/test_shadow.py::TestParsers, the federated-status case and its edge shapes
    let vectors = vectors();
    let config = config();
    let cases = cases(&vectors["federated"]);
    assert!(cases.len() >= 7, "the federated-status case set shrank");
    for (name, case) in cases {
        let record = map_federated(&case["input"], &case_target(&case), &config);
        check(&name, &case, record);
    }
}

#[test]
fn public_records_match_the_reference() {
    // ported: tests/test_shadow.py::TestParsers, the public-record case and its edge shapes
    let vectors = vectors();
    let config = config();
    let cases = cases(&vectors["public_record"]);
    assert!(cases.len() >= 7, "the public-record case set shrank");
    for (name, case) in cases {
        let record = map_public_record(&case["input"], &case_target(&case), &config);
        check(&name, &case, record);
    }
}

#[test]
fn feed_items_match_the_reference() {
    // ported: tests/test_shadow.py::TestParsers, the feed case and its edge shapes
    let vectors = vectors();
    let config = config();
    let cases = cases(&vectors["feed"]);
    assert!(cases.len() >= 12, "the feed case set shrank");
    for (name, case) in cases {
        let record = map_feed(&case["input"], &case_target(&case), &config);
        check(&name, &case, record);
    }
}

#[test]
fn markup_extraction_matches_the_reference_where_it_can_and_says_where_it_does_not() {
    // ported: the reference's own bracket expression, in the module these parsers came from
    let vectors = vectors();
    let cases = &vectors["text"]["cases"];
    let cases = cases.as_array().expect("a case list");
    assert!(cases.len() >= 14, "the hostile shape set shrank");
    for case in cases {
        let raw = case["raw"].as_str().expect("a raw body");
        let actual = Value::String(strip_html(raw));
        let expected = match case.get("port") {
            Some(port) => port.clone(),
            None => case["reference"].clone(),
        };
        assert_eq!(actual, expected, "{raw:?}");
        if case.get("port").is_some() {
            assert!(
                case.get("note").and_then(Value::as_str).is_some(),
                "{raw:?}: a divergence needs a reason"
            );
            assert_ne!(
                expected, case["reference"],
                "{raw:?}: recorded twice but not divergent"
            );
        }
    }
}

#[test]
fn handles_match_the_reference() {
    // ported: tests/test_shadow.py::TestShadowTarget, the handle rule over its own cases
    let vectors = vectors();
    for case in vectors["handles"]["cases"].as_array().expect("a case list") {
        let handle = case["handle"].as_str().expect("a handle");
        let cleaned = target("wt", Source::Syndication, handle).clean_handle();
        assert_eq!(Value::String(cleaned), case["reference"], "{handle:?}");
    }
}

#[test]
fn timestamps_match_the_reference_where_it_has_an_answer() {
    // ported: the reference's three date grammars, exercised through its feed parser
    let vectors = vectors();
    for case in vectors["timestamps"]["cases"]
        .as_array()
        .expect("a case list")
    {
        let raw = case["raw"].as_str().expect("a raw date");
        let actual = Timestamp::parse(raw).map(|stamp| Value::String(stamp.to_rfc3339()));
        let expected = match case.get("port") {
            Some(port) => port.clone(),
            None => case["reference"].clone(),
        };
        assert_eq!(
            actual.unwrap_or(Value::Null),
            expected,
            "{raw:?}: the reference said {:?}",
            case["reference"]
        );
        if case.get("port").is_some() {
            assert!(
                case.get("note").and_then(Value::as_str).is_some(),
                "{raw:?}: a divergence needs a reason"
            );
            assert_ne!(
                expected, case["reference"],
                "{raw:?}: recorded twice but not divergent"
            );
        }
    }
}

#[test]
fn every_recorded_reference_answer_is_an_answer() {
    // A vector cannot claim a value it did not record. The three markers name answers with no
    // stable value, and each one is only allowed where the case says why.
    let vectors = vectors();
    let markers = ["wall-clock", "process-salted", "host-local"];
    for section in ["syndication", "federated", "public_record", "feed"] {
        for (name, case) in cases(&vectors[section]) {
            let recorded = case["reference"].to_string();
            let carries_marker = markers.iter().any(|marker| recorded.contains(marker));
            if carries_marker {
                assert!(
                    case.get("port").is_some() && case.get("note").is_some(),
                    "{name}: a marker without a divergence and a reason"
                );
            }
        }
    }
}
