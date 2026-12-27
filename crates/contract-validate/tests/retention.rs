//! The retention layer: a class from the vocabulary, where it may be used, and the window.

mod support;

use contract_validate::{
    Class, Document, Layer, Report, Retention, RetentionFields, Validator, Value, Vocabulary,
};

/// The field names this deployment uses. Nothing in the crate knows them.
fn fields() -> RetentionFields {
    RetentionFields::new("retention", "artifact_kind", "retention_window").expect("three names")
}

/// The invented vocabulary: three classes and one marker.
fn vocabulary() -> Vocabulary {
    Vocabulary::new(
        "needs-class",
        vec![
            Class::new("keep-for-audit").expect("an identifier"),
            Class::new("keep-until-replaced").expect("an identifier"),
            Class::new("keep-with-origin")
                .expect("an identifier")
                .only_for(&["attachment", "message"])
                .expect("two kinds"),
        ],
    )
    .expect("a vocabulary")
}

/// Judge one document's retention, with an empty spec: this test is about the retention layer.
fn judge(vocabulary: Vocabulary, body: Value) -> Report {
    let document = Document::new("artifact.json", body).expect("a document");
    let validator = Validator::new(
        support::typed_spec_of(document.body()),
        Vec::new(),
        Some(Retention::new(fields(), vocabulary)),
    )
    .expect("no relations to refuse");
    validator.validate(&document)
}

/// The retention findings of a report, as codes.
fn retention(report: &Report) -> Vec<&'static str> {
    report
        .findings()
        .iter()
        .filter(|finding| finding.layer() == Layer::Retention)
        .map(|finding| finding.code().as_str())
        .collect()
}

// ported: scripts/validate.py::check_retention (no retention value at all)
#[test]
fn a_document_with_no_retention_is_a_finding() {
    let report = judge(
        vocabulary(),
        Value::object([("title", Value::text("a release note"))]),
    );
    assert_eq!(retention(&report), ["retention_absent"]);
    assert_eq!(report.refusal().expect("one").location(), "retention");
}

// ported: scripts/validate.py::check_retention (the marker means no class assigned)
#[test]
fn the_marker_makes_a_document_unclassed_and_not_guilty() {
    let report = judge(
        vocabulary(),
        Value::object([("retention", Value::text("needs-class"))]),
    );
    assert!(report.is_clean(), "{:?}", report.findings());
    assert_eq!(report.unclassed(), ["artifact.json"]);
}

// ported: scripts/validate.py::check_retention (a classed artifact with a window)
#[test]
fn a_registered_class_with_a_window_is_clean() {
    let report = judge(
        vocabulary(),
        Value::object([
            ("retention", Value::text("keep-for-audit")),
            ("retention_window", Value::text("indefinite")),
        ]),
    );
    assert!(report.is_clean(), "{:?}", report.findings());
    assert!(report.unclassed().is_empty());
}

// ported: scripts/validate.py::check_retention (a classed artifact with no window)
#[test]
fn a_classed_document_without_a_window_is_a_finding() {
    let report = judge(
        vocabulary(),
        Value::object([("retention", Value::text("keep-for-audit"))]),
    );
    assert_eq!(retention(&report), ["retention_window_absent"]);
    assert_eq!(
        report.refusal().expect("one").fields(),
        ["retention", "retention_window"]
    );
}

// ported: scripts/validate.py::check_retention (an unregistered class)
#[test]
fn an_unregistered_class_is_a_finding_even_when_well_formed() {
    let report = judge(
        vocabulary(),
        Value::object([
            ("retention", Value::text("keep-forever")),
            ("retention_window", Value::text("indefinite")),
        ]),
    );
    assert_eq!(retention(&report), ["retention_unregistered"]);
    let detail = report.refusal().expect("one").detail();
    assert!(
        detail.contains("keep-for-audit, keep-until-replaced, keep-with-origin"),
        "the registered classes are listed, sorted: {detail}"
    );
}

// ported: scripts/validate.py::check_retention (no vocabulary vendored: unverifiable)
#[test]
fn no_vocabulary_supplied_says_so_instead_of_calling_the_class_unknown() {
    let report = judge(
        Vocabulary::empty("needs-class").expect("a marker"),
        Value::object([
            ("retention", Value::text("keep-for-audit")),
            ("retention_window", Value::text("indefinite")),
        ]),
    );
    assert_eq!(retention(&report), ["retention_unregistered"]);
    let detail = report.refusal().expect("one").detail();
    assert!(
        detail.contains("no class vocabulary was supplied"),
        "{detail}"
    );
}

#[test]
fn a_class_restricted_to_kinds_refuses_another_kind() {
    let report = judge(
        vocabulary(),
        Value::object([
            ("retention", Value::text("keep-with-origin")),
            ("artifact_kind", Value::text("build-log")),
            ("retention_window", Value::text("custody")),
        ]),
    );
    assert_eq!(retention(&report), ["retention_not_permitted"]);
    let finding = report.refusal().expect("one");
    assert_eq!(finding.fields(), ["retention", "artifact_kind"]);
    assert!(finding.detail().contains("attachment, message"));
}

#[test]
fn a_restricted_class_on_a_document_with_no_kind_cannot_be_checked() {
    let report = judge(
        vocabulary(),
        Value::object([
            ("retention", Value::text("keep-with-origin")),
            ("retention_window", Value::text("custody")),
        ]),
    );
    assert_eq!(retention(&report), ["retention_kind_absent"]);
}

#[test]
fn a_restricted_class_on_a_permitted_kind_is_clean() {
    let report = judge(
        vocabulary(),
        Value::object([
            ("retention", Value::text("keep-with-origin")),
            ("artifact_kind", Value::text("attachment")),
            ("retention_window", Value::text("custody")),
        ]),
    );
    assert!(report.is_clean(), "{:?}", report.findings());
}

#[test]
fn the_marker_where_a_class_is_required_is_a_finding() {
    let vocabulary = vocabulary()
        .marker_only_for(&["build-log"])
        .expect("one kind");
    let report = judge(
        vocabulary,
        Value::object([
            ("retention", Value::text("needs-class")),
            ("artifact_kind", Value::text("credential")),
        ]),
    );
    assert_eq!(retention(&report), ["retention_marker_not_permitted"]);
    assert_eq!(
        report.unclassed(),
        ["artifact.json"],
        "it is still unclassed, and still countable"
    );
}

#[test]
fn a_class_that_does_not_require_a_window_may_omit_it() {
    let vocabulary = Vocabulary::new(
        "needs-class",
        vec![
            Class::new("keep-once")
                .expect("an identifier")
                .window_not_required(),
        ],
    )
    .expect("a vocabulary");
    let report = judge(
        vocabulary,
        Value::object([("retention", Value::text("keep-once"))]),
    );
    assert!(report.is_clean(), "{:?}", report.findings());
}

#[test]
fn unclassed_artifacts_are_counted_once_each() {
    let report = judge(
        vocabulary(),
        Value::object([("retention", Value::text("needs-class"))]),
    );
    assert_eq!(report.unclassed().len(), 1);
    assert!(report.unclassed()[0] == "artifact.json");
}

#[test]
fn a_document_that_declares_an_empty_class_field_has_declared_nothing() {
    let report = judge(
        vocabulary(),
        Value::object([("retention", Value::text(""))]),
    );
    assert_eq!(retention(&report), ["retention_absent"]);
}

#[test]
fn the_retention_layer_never_runs_when_no_vocabulary_is_configured() {
    let validator = Validator::new(support::release_spec(), Vec::new(), None).expect("a validator");
    let document = support::release_document(7, 7);
    let report = validator.validate(&document);
    assert!(report.is_clean());
    assert!(report.unclassed().is_empty());
    assert!(validator.retention().is_none());
    assert_eq!(
        validator.to_string(),
        "validator over 4 field(s) and 0 relation(s), with no retention layer"
    );
}
