//! The structural layer: what a spec declares, and what it refuses.
//!
//! Ported behaviours are marked with the reference function they came from.

mod support;

use contract_validate::{
    Code, Document, Field, FieldType, Layer, Report, Spec, UnknownPolicy, Validator, Value,
};

/// Judge one spec against one document.
fn judge(spec: Spec, id: &str, body: Value) -> Report {
    let validator = Validator::new(spec, Vec::new(), None).expect("no relations to refuse");
    let document = Document::new(id, body).expect("a document");
    validator.validate(&document)
}

/// The codes of a report, in order.
fn codes(report: &Report) -> Vec<&'static str> {
    report.codes()
}

#[test]
fn a_clean_document_has_no_findings() {
    let report = judge(
        support::release_spec(),
        "release.json",
        Value::object([
            ("release_id", Value::text("chart")),
            ("version_number", Value::integer(7)),
            ("revision", Value::integer(7)),
        ]),
    );
    assert!(report.is_clean(), "{:?}", report.findings());
    assert_eq!(report.refusal(), None);
}

// ported: scripts/validate.py::check_schema (a required property that is absent)
#[test]
fn a_required_field_that_is_absent_is_a_finding() {
    let report = judge(
        support::release_spec(),
        "release.json",
        Value::object([
            ("release_id", Value::text("chart")),
            ("version_number", Value::integer(7)),
        ]),
    );
    assert_eq!(codes(&report), ["missing_field"]);
    let finding = report.refusal().expect("one finding");
    assert_eq!(finding.location(), "revision");
    assert_eq!(finding.layer(), Layer::Schema);
    assert_eq!(finding.artifact(), "release.json");
    assert_eq!(finding.fields(), ["revision"]);
    assert!(finding.detail().contains("integer"), "{}", finding.detail());
}

#[test]
fn an_optional_field_that_is_absent_is_not_a_finding() {
    let report = judge(
        support::release_spec(),
        "release.json",
        Value::object([
            ("release_id", Value::text("chart")),
            ("version_number", Value::integer(7)),
            ("revision", Value::integer(7)),
        ]),
    );
    assert!(report.is_clean());
}

#[test]
fn an_explicit_null_meets_no_declared_type() {
    let report = judge(
        support::release_spec(),
        "release.json",
        Value::object([
            ("release_id", Value::text("chart")),
            ("version_number", Value::integer(7)),
            ("revision", Value::Null),
        ]),
    );
    assert_eq!(codes(&report), ["wrong_type"]);
    let finding = report.refusal().expect("one finding");
    assert_eq!(finding.location(), "revision");
    assert!(
        finding.detail().contains("found null"),
        "null is a shape and the finding says so: {}",
        finding.detail()
    );
}

#[test]
fn an_empty_text_is_refused_because_presence_is_not_declaration() {
    let report = judge(
        support::release_spec(),
        "release.json",
        Value::object([
            ("release_id", Value::text("")),
            ("version_number", Value::integer(7)),
            ("revision", Value::integer(7)),
        ]),
    );
    assert_eq!(codes(&report), ["wrong_type"]);
    assert!(
        report
            .refusal()
            .expect("one finding")
            .detail()
            .contains("empty text")
    );
}

// ported: scripts/validate.py::check_schema (a value that is not of the declared type)
#[test]
fn text_that_looks_like_a_number_is_not_an_integer() {
    let report = judge(
        support::release_spec(),
        "release.json",
        Value::object([
            ("release_id", Value::text("chart")),
            ("version_number", Value::text("7")),
            ("revision", Value::integer(7)),
        ]),
    );
    assert_eq!(codes(&report), ["wrong_type"]);
    assert_eq!(report.refusal().expect("one").location(), "version_number");
}

#[test]
fn a_boolean_is_not_the_text_true() {
    let report = judge(
        Spec::new(vec![
            Field::required("enabled", FieldType::Boolean).expect("an identifier"),
        ])
        .expect("a spec"),
        "flag.json",
        Value::object([("enabled", Value::text("true"))]),
    );
    assert_eq!(codes(&report), ["wrong_type"]);
}

#[test]
fn a_text_list_refuses_one_element_of_the_wrong_shape() {
    let report = judge(
        Spec::new(vec![
            Field::required("tags", FieldType::TextList).expect("an identifier"),
        ])
        .expect("a spec"),
        "tags.json",
        Value::object([(
            "tags",
            Value::list(vec![
                Value::text("policy"),
                Value::integer(3),
                Value::text(""),
            ]),
        )]),
    );
    assert_eq!(codes(&report), ["wrong_type", "wrong_type"]);
    let locations: Vec<&str> = report
        .findings()
        .iter()
        .map(contract_validate::Finding::location)
        .collect();
    assert_eq!(locations, ["tags[1]", "tags[2]"]);
}

#[test]
fn an_empty_text_list_is_a_declaration_of_none() {
    let report = judge(
        Spec::new(vec![
            Field::required("tags", FieldType::TextList).expect("an identifier"),
        ])
        .expect("a spec"),
        "tags.json",
        Value::object([("tags", Value::list(Vec::new()))]),
    );
    assert!(report.is_clean());
}

#[test]
fn a_closed_set_refuses_a_value_it_does_not_declare() {
    let report = judge(
        Spec::new(vec![
            Field::required(
                "mode",
                FieldType::closed_set(["strict", "advisory"]).expect("two members"),
            )
            .expect("an identifier"),
        ])
        .expect("a spec"),
        "gate.json",
        Value::object([("mode", Value::text("lenient"))]),
    );
    assert_eq!(codes(&report), ["not_in_set"]);
    let detail = report.refusal().expect("one finding").detail();
    assert!(detail.contains("advisory, strict"), "{detail}");
}

#[test]
fn a_nested_object_names_the_path_of_its_fault() {
    let inner = Spec::new(vec![
        Field::required("owner", FieldType::Text).expect("an identifier"),
    ])
    .expect("a spec");
    let report = judge(
        Spec::new(vec![
            Field::required("meta", FieldType::object(inner)).expect("an identifier"),
        ])
        .expect("a spec"),
        "release.json",
        Value::object([("meta", Value::object([("owner", Value::integer(1))]))]),
    );
    assert_eq!(codes(&report), ["wrong_type"]);
    assert_eq!(report.refusal().expect("one").location(), "meta.owner");
}

#[test]
fn an_object_list_names_the_element_it_refused() {
    let check = Spec::new(vec![
        Field::required("name", FieldType::Text).expect("an identifier"),
    ])
    .expect("a spec");
    let report = judge(
        Spec::new(vec![
            Field::required("checks", FieldType::object_list(check)).expect("an identifier"),
        ])
        .expect("a spec"),
        "release.json",
        Value::object([(
            "checks",
            Value::list(vec![
                Value::object([("name", Value::text("lint"))]),
                Value::object([("name", Value::integer(2))]),
            ]),
        )]),
    );
    assert_eq!(report.refusal().expect("one").location(), "checks[1].name");
}

#[test]
fn a_nested_object_that_is_not_an_object_is_the_wrong_type() {
    let inner = Spec::new(vec![
        Field::required("owner", FieldType::Text).expect("an identifier"),
    ])
    .expect("a spec");
    let report = judge(
        Spec::new(vec![
            Field::required("meta", FieldType::object(inner)).expect("an identifier"),
        ])
        .expect("a spec"),
        "release.json",
        Value::object([("meta", Value::text("none"))]),
    );
    assert_eq!(codes(&report), ["wrong_type"]);
    assert_eq!(report.refusal().expect("one").location(), "meta");
}

// ported: scripts/validate.py::check_schema (additionalProperties: false)
#[test]
fn the_unknown_field_policy_refuses_by_default() {
    let report = judge(
        support::release_spec(),
        "release.json",
        Value::object([
            ("release_id", Value::text("chart")),
            ("version_number", Value::integer(7)),
            ("revision", Value::integer(7)),
            ("extra", Value::integer(1)),
        ]),
    );
    assert_eq!(codes(&report), ["unknown_field"]);
    assert_eq!(report.refusal().expect("one").location(), "extra");
}

#[test]
fn an_open_object_can_carry_a_field_the_spec_does_not_declare() {
    let spec = Spec::new(vec![
        Field::required("release_id", FieldType::Text).expect("an identifier"),
    ])
    .expect("a spec")
    .with_unknown_policy(UnknownPolicy::Ignore);
    let report = judge(
        spec,
        "release.json",
        Value::object([
            ("release_id", Value::text("chart")),
            ("extra", Value::integer(1)),
        ]),
    );
    assert!(report.is_clean());
}

#[test]
fn a_document_that_is_a_list_is_refused_rather_than_judged() {
    let refusal = Document::new("release.json", Value::list(vec![Value::integer(1)]))
        .expect_err("a list has no field to name");
    assert_eq!(refusal.code(), "malformed_document");
}

#[test]
fn every_finding_names_its_layer_and_its_artifact() {
    let report = judge(
        support::release_spec(),
        "release.json",
        Value::object([("release_id", Value::integer(1))]),
    );
    assert_eq!(
        codes(&report),
        ["wrong_type", "missing_field", "missing_field"],
        "release_id is at 'release_id', which sorts before the two absent fields"
    );
    for finding in report.findings() {
        assert_eq!(finding.layer(), Layer::Schema);
        assert_eq!(finding.artifact(), "release.json");
        assert_eq!(finding.code().layer(), Layer::Schema);
    }
    assert_eq!(report.findings()[0].code(), Code::WrongType);
}
