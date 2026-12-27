//! The vectors: behaviour recorded from the reference implementations, re-asserted here.
//!
//! Every document, contract, class name, artifact name and digest in the vector file was invented
//! for this port. What is recorded is behaviour - how many findings, which fields are named, which
//! state the reference reported - and, beside it, what this crate does with the same case.

mod support;

use std::fs;

use contract_validate::{
    Class, Document, Field, FieldType, Layer, Pin, Pins, Relation, Report, Retention,
    RetentionFields, Spec, UnknownPolicy, Validator, Value, Vendored, Vocabulary,
    backward_compatibility, sha256_hex,
};
use serde_json::Value as Json;

fn vectors() -> Json {
    let text = fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/vectors/reference-behaviour.json"
    ))
    .expect("the vector file ships with the crate");
    serde_json::from_str(&text).expect("the vector file is JSON")
}

/// The crate's value model, built from recorded JSON.
fn value_of(json: &Json) -> Value {
    match json {
        Json::Null => Value::Null,
        Json::Bool(flag) => Value::boolean(*flag),
        Json::Number(number) => {
            Value::integer(number.as_i64().expect("vectors carry whole numbers"))
        }
        Json::String(text) => Value::text(text.clone()),
        Json::Array(items) => Value::list(items.iter().map(value_of).collect()),
        Json::Object(fields) => Value::object(
            fields
                .iter()
                .map(|(key, held)| (key.clone(), value_of(held)))
                .collect::<Vec<_>>(),
        ),
    }
}

fn case_array(vectors: &Json, section: &str) -> Vec<Json> {
    vectors[section]["cases"]
        .as_array()
        .expect("a case list")
        .clone()
}

fn port_codes(case: &Json) -> Vec<String> {
    match &case["port"] {
        Json::Array(codes) => codes
            .iter()
            .map(|code| code.as_str().expect("a code").to_owned())
            .collect(),
        _ => Vec::new(),
    }
}

fn retention_codes(report: &Report) -> Vec<&'static str> {
    report
        .findings()
        .iter()
        .filter(|finding| finding.layer() == Layer::Retention)
        .map(|finding| finding.code().as_str())
        .collect()
}

// ported: vendor.py::verify_integrity and contract_gate.py::integrity (digest identities)
#[test]
fn every_recorded_digest_is_recomputed_here() {
    for entry in vectors()["digests"].as_array().expect("a digest list") {
        let bytes = entry["bytes"].as_str().expect("bytes");
        assert_eq!(
            sha256_hex(bytes.as_bytes()),
            entry["sha256"].as_str().expect("a digest"),
            "the recorded bytes are {:?}",
            bytes
        );
    }
}

// ported: scripts/validate.py::check_consistency
#[test]
fn the_consistency_cases_behave_as_recorded() {
    let vectors = vectors();
    let mut checked = 0;
    for case in case_array(&vectors, "consistency") {
        let port = &case["port"];
        if port.get("expressible") == Some(&Json::Bool(false)) {
            continue;
        }
        let document = value_of(&case["document"]);
        let mut fields = document.as_object().expect("an object").clone();

        // The reference read a version number out of the identifier with a pattern. This crate
        // refuses patterns, so the test does the reading and hands the crate the two fields: what is
        // under test is the relation, not the extraction.
        let id = fields
            .get("release_id")
            .and_then(Value::as_text)
            .expect("a release identifier");
        let digits: String = id
            .chars()
            .rev()
            .take_while(char::is_ascii_digit)
            .collect::<Vec<char>>()
            .into_iter()
            .rev()
            .collect();
        if let Ok(number) = digits.parse::<i64>() {
            fields.insert("version_number".to_owned(), Value::integer(number));
        }

        let body = Value::Object(fields);
        let validator = Validator::new(
            support::typed_spec_of(&body),
            vec![Relation::equal("version_number", "revision")],
            None,
        )
        .expect("one relation");
        let report = validator.validate(&Document::new("recorded.json", body).expect("a document"));

        let expected: Vec<&str> = match &port["code"] {
            Json::Null => Vec::new(),
            Json::String(code) => vec![code.as_str()],
            other => panic!("a port expectation is a code or null: {other:?}"),
        };
        assert_eq!(
            report
                .findings()
                .iter()
                .filter(|finding| finding.layer() == Layer::Consistency)
                .map(|finding| finding.code().as_str())
                .collect::<Vec<_>>(),
            expected,
            "case: {}",
            case["note"]
        );

        let should_be_unjudged = port["unjudged"].as_bool().unwrap_or(false);
        assert_eq!(
            report.unjudged().is_empty(),
            !should_be_unjudged,
            "an absent operand is recorded, not skipped: {}",
            case["note"]
        );
        checked += 1;
    }
    assert_eq!(checked, 5, "five consistency cases are expressible here");
}

#[test]
fn the_case_the_port_cannot_state_is_recorded_as_such_and_the_reason_holds() {
    let vectors = vectors();
    for case in case_array(&vectors, "consistency") {
        if case["port"].get("expressible") != Some(&Json::Bool(false)) {
            continue;
        }
        assert!(
            case["port"]["why"]
                .as_str()
                .is_some_and(|why| why.contains("pattern")),
            "the vector says why the port cannot express the case"
        );
        // And the reason is a reason: the word that would have expressed it is refused at load.
        let refusal = FieldType::parse("pattern").expect_err("a pattern is not a type here");
        assert_eq!(refusal.code(), "unknown_field_type");
        assert_eq!(case["reference_findings"], 1, "the reference did find it");
    }
}

// ported: scripts/validate.py::check_retention
#[test]
fn the_retention_cases_behave_as_recorded() {
    let vectors = vectors();
    let section = &vectors["retention"];
    let marker = section["marker"].as_str().expect("a marker");
    let classes: Vec<Class> = section["classes"]
        .as_array()
        .expect("a class list")
        .iter()
        .map(|name| Class::new(name.as_str().expect("a class name")).expect("an identifier"))
        .collect();
    let fields = RetentionFields::new("retention", "artifact_kind", "retention_window")
        .expect("three names");

    let mut checked = 0;
    for case in case_array(&vectors, "retention") {
        let document = value_of(&case["document"]);
        let vocabulary = if case.get("vocabulary").is_some() {
            Vocabulary::empty(marker).expect("a marker")
        } else {
            Vocabulary::new(marker, classes.clone()).expect("a vocabulary")
        };
        let validator = Validator::new(
            support::accepting_spec_of(&document),
            Vec::new(),
            Some(Retention::new(fields.clone(), vocabulary)),
        )
        .expect("no relations");
        let report =
            validator.validate(&Document::new("recorded.json", document).expect("a document"));

        let expected: Vec<&str> = match &case["port"]["code"] {
            Json::Null => Vec::new(),
            Json::String(code) => vec![code.as_str()],
            other => panic!("a port expectation is a code or null: {other:?}"),
        };
        assert_eq!(retention_codes(&report), expected, "case: {}", case["note"]);
        assert_eq!(
            report.unclassed() == ["recorded.json"],
            case["port"]["unclassed"].as_bool().unwrap_or(false),
            "case: {}",
            case["note"]
        );
        checked += 1;
    }
    assert_eq!(checked, 7, "seven retention cases are recorded");
}

// ported: vendor.py::verify_integrity
#[test]
fn the_integrity_cases_behave_as_recorded() {
    let vectors = vectors();
    let mut checked = 0;
    for case in case_array(&vectors, "integrity") {
        let name = case["pin"]["name"].as_str().expect("a pin name");
        let digest = case["pin"]["digest"].as_str().expect("a digest");
        let pin = if case["pin"]["status"].as_str() == Some("superseded") {
            Pin::superseded(name, digest)
        } else {
            Pin::active(name, digest)
        }
        .expect("a pin");
        let pins = Pins::new(vec![pin]).expect("one pin");

        let supplied = case["supplied"].as_str();
        let vendored: Vec<Vendored<'_>> = match supplied {
            Some(bytes) => vec![Vendored::new(
                case["pin"]["name"].as_str().expect("a name"),
                bytes.as_bytes(),
            )],
            None => Vec::new(),
        };
        let report = Report::from_findings(pins.verify(&vendored));

        let expected: Vec<&str> = match &case["port"]["code"] {
            Json::Null => Vec::new(),
            Json::String(code) => vec![code.as_str()],
            other => panic!("a port expectation is a code or null: {other:?}"),
        };
        assert_eq!(report.codes(), expected, "case: {}", case["note"]);
        checked += 1;
    }
    assert_eq!(checked, 4, "four integrity cases are recorded");
}

// ported: scripts/validate.py::check_schema
#[test]
fn the_schema_cases_behave_as_recorded() {
    let vectors = vectors();
    let spec = Spec::new(vec![
        Field::required("release_id", FieldType::Text).expect("an identifier"),
        Field::required("revision", FieldType::Integer).expect("an identifier"),
        Field::optional("notes", FieldType::Text).expect("an identifier"),
    ])
    .expect("a spec");
    let validator = Validator::new(spec, Vec::new(), None).expect("no relations");

    let mut checked = 0;
    for case in case_array(&vectors, "schema") {
        let document = value_of(&case["document"]);
        let report =
            validator.validate(&Document::new("recorded.json", document).expect("a document"));
        assert_eq!(report.codes(), port_codes(&case), "case: {}", case["note"]);
        assert_eq!(
            report.findings().len(),
            case["reference_findings"].as_u64().expect("a count") as usize,
            "the port finds as many as the reference did: {}",
            case["note"]
        );
        checked += 1;
    }
    assert_eq!(checked, 5, "five schema cases are recorded");
}

// ported: vendor.py::check_backward_compatible
#[test]
fn the_compatibility_cases_behave_as_recorded() {
    let vectors = vectors();
    let mut checked = 0;
    for case in case_array(&vectors, "compatibility") {
        let change = case["change"].as_str().expect("a change name");
        if case["port"].get("expressible") == Some(&Json::Bool(false)) {
            assert!(change == "pattern_changed");
            continue;
        }
        let (old, new) = contracts(change);
        let found: Vec<(String, String)> = backward_compatibility(&old, &new)
            .iter()
            .map(|breakage| {
                (
                    breakage.path().to_owned(),
                    breakage.kind().code().as_str().to_owned(),
                )
            })
            .collect();
        let expected: Vec<(String, String)> = match &case["port"] {
            Json::Array(entries) => entries
                .iter()
                .map(|entry| {
                    (
                        entry["path"].as_str().expect("a path").to_owned(),
                        entry["break"].as_str().expect("a kind").to_owned(),
                    )
                })
                .collect(),
            other => panic!("a port expectation is a list of breaks: {other:?}"),
        };
        assert_eq!(found, expected, "change: {change}");
        checked += 1;
    }
    assert_eq!(checked, 10, "ten compatibility cases are expressible here");
}

/// The two contracts a recorded change is made of.
fn contracts(change: &str) -> (Spec, Spec) {
    let text = || FieldType::Text;
    let integer = || FieldType::Integer;
    let pair = |old: Vec<Field>, new: Vec<Field>| {
        (
            Spec::new(old).expect("an old spec"),
            Spec::new(new).expect("a new spec"),
        )
    };
    match change {
        "additive" => pair(
            vec![Field::required("a", text()).expect("an identifier")],
            vec![
                Field::required("a", text()).expect("an identifier"),
                Field::optional("c", integer()).expect("an identifier"),
            ],
        ),
        "removed_property" => pair(
            vec![
                Field::required("a", text()).expect("an identifier"),
                Field::optional("b", text()).expect("an identifier"),
            ],
            vec![Field::required("a", text()).expect("an identifier")],
        ),
        "retyped" => pair(
            vec![Field::required("a", text()).expect("an identifier")],
            vec![Field::required("a", integer()).expect("an identifier")],
        ),
        "newly_required_root" => pair(
            vec![
                Field::required("a", text()).expect("an identifier"),
                Field::optional("b", text()).expect("an identifier"),
            ],
            vec![
                Field::required("a", text()).expect("an identifier"),
                Field::required("b", text()).expect("an identifier"),
            ],
        ),
        "enum_narrowed" => pair(
            vec![
                Field::required(
                    "s",
                    FieldType::closed_set(["x", "y", "z"]).expect("members"),
                )
                .expect("an identifier"),
            ],
            vec![
                Field::required("s", FieldType::closed_set(["x", "y"]).expect("members"))
                    .expect("an identifier"),
            ],
        ),
        "enum_widened" => pair(
            vec![
                Field::required("s", FieldType::closed_set(["x"]).expect("members"))
                    .expect("an identifier"),
            ],
            vec![
                Field::required("s", FieldType::closed_set(["x", "y"]).expect("members"))
                    .expect("an identifier"),
            ],
        ),
        "nested_newly_required" => pair(
            vec![
                Field::required(
                    "o",
                    FieldType::object(
                        Spec::new(vec![Field::optional("x", text()).expect("an identifier")])
                            .expect("a spec"),
                    ),
                )
                .expect("an identifier"),
            ],
            vec![
                Field::required(
                    "o",
                    FieldType::object(
                        Spec::new(vec![Field::required("x", text()).expect("an identifier")])
                            .expect("a spec"),
                    ),
                )
                .expect("an identifier"),
            ],
        ),
        "made_optional" => pair(
            vec![Field::required("a", text()).expect("an identifier")],
            vec![Field::optional("a", text()).expect("an identifier")],
        ),
        "nested_removed" => pair(
            vec![
                Field::required(
                    "o",
                    FieldType::object(
                        Spec::new(vec![
                            Field::optional("x", text()).expect("an identifier"),
                            Field::optional("y", text()).expect("an identifier"),
                        ])
                        .expect("a spec"),
                    ),
                )
                .expect("an identifier"),
            ],
            vec![
                Field::required(
                    "o",
                    FieldType::object(
                        Spec::new(vec![Field::optional("x", text()).expect("an identifier")])
                            .expect("a spec"),
                    ),
                )
                .expect("an identifier"),
            ],
        ),
        "unknown_policy_tightened" => (
            Spec::new(vec![Field::required("a", text()).expect("an identifier")])
                .expect("an old spec")
                .with_unknown_policy(UnknownPolicy::Ignore),
            Spec::new(vec![Field::required("a", text()).expect("an identifier")])
                .expect("a new spec"),
        ),
        other => panic!("no contract pair for {other}"),
    }
}

#[test]
fn the_vector_file_carries_no_identifier_scheme_and_no_endpoint() {
    let text = fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/vectors/reference-behaviour.json"
    ))
    .expect("the vector file");
    for forbidden in ["urn:", "http://", "https://", "@"] {
        assert!(
            !text.contains(forbidden),
            "a vector file carries invented names, not {forbidden:?}"
        );
    }
}
