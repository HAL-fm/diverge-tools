//! The consistency layer: relations between fields, and what a violation names.

mod support;

use contract_validate::{
    Code, Document, Field, FieldType, Layer, Relation, Report, Spec, Validator, Value,
};

/// Judge a relation list against a document whose keys the spec accepts as they are written.
fn judge(relations: Vec<Relation>, body: Value) -> Report {
    let spec = support::typed_spec_of(&body);
    let validator = Validator::new(spec, relations, None).expect("these relations load");
    let document = Document::new("release.json", body).expect("a document");
    validator.validate(&document)
}

/// The consistency findings of a report, as codes.
fn consistency(report: &Report) -> Vec<&'static str> {
    report
        .findings()
        .iter()
        .filter(|finding| finding.layer() == Layer::Consistency)
        .map(|finding| finding.code().as_str())
        .collect()
}

// ported: scripts/validate.py::check_consistency (the identifier and the field agree)
#[test]
fn equality_holds_when_the_two_fields_agree() {
    let report = judge(
        vec![Relation::equal("version_number", "revision")],
        Value::object([
            ("version_number", Value::integer(7)),
            ("revision", Value::integer(7)),
        ]),
    );
    assert!(report.is_clean());
    assert!(report.unjudged().is_empty());
}

// ported: scripts/validate.py::check_consistency (the identifier and the field disagree)
#[test]
fn equality_names_both_fields_when_they_disagree() {
    let report = judge(
        vec![Relation::equal("version_number", "revision")],
        Value::object([
            ("version_number", Value::integer(7)),
            ("revision", Value::integer(8)),
        ]),
    );
    assert_eq!(consistency(&report), ["equal_mismatch"]);
    let finding = report.refusal().expect("one finding");
    assert_eq!(finding.fields(), ["version_number", "revision"]);
    assert_eq!(finding.location(), "version_number");
    assert!(finding.detail().contains('7'), "{}", finding.detail());
    assert!(finding.detail().contains('8'), "{}", finding.detail());
}

#[test]
fn equality_is_typed_and_does_not_coerce() {
    let report = judge(
        vec![Relation::equal("version_number", "revision")],
        Value::object([
            ("version_number", Value::integer(7)),
            ("revision", Value::text("7")),
        ]),
    );
    assert_eq!(consistency(&report), ["equal_mismatch"]);
    let detail = report.refusal().expect("one finding").detail();
    assert!(
        detail.contains("\"7\""),
        "the text form is quoted: {detail}"
    );
}

#[test]
fn at_most_allows_equality_and_refuses_a_greater_value() {
    let allowed = judge(
        vec![Relation::at_most("revision", "maximum")],
        Value::object([
            ("revision", Value::integer(7)),
            ("maximum", Value::integer(7)),
        ]),
    );
    assert!(allowed.is_clean());

    let refused = judge(
        vec![Relation::at_most("revision", "maximum")],
        Value::object([
            ("revision", Value::integer(9)),
            ("maximum", Value::integer(7)),
        ]),
    );
    assert_eq!(consistency(&refused), ["ordering_violated"]);
    assert_eq!(
        refused.refusal().expect("one").fields(),
        ["revision", "maximum"]
    );
}

#[test]
fn an_ordering_operand_of_the_wrong_type_is_reported_rather_than_skipped() {
    let report = judge(
        vec![Relation::at_most("revision", "maximum")],
        Value::object([
            ("revision", Value::text("9")),
            ("maximum", Value::integer(7)),
        ]),
    );
    assert_eq!(consistency(&report), ["ordering_not_comparable"]);
    assert!(
        report.refusal().expect("one").detail().contains("text"),
        "the finding says which shape it got"
    );
}

#[test]
fn membership_holds_when_the_value_is_one_the_other_field_lists() {
    let report = judge(
        vec![Relation::member_of("region", "regions")],
        Value::object([
            ("region", Value::text("eu-west")),
            (
                "regions",
                Value::list(vec![Value::text("eu-west"), Value::text("us-east")]),
            ),
        ]),
    );
    assert!(report.is_clean());
}

#[test]
fn membership_names_both_fields_when_the_value_is_absent_from_the_list() {
    let report = judge(
        vec![Relation::member_of("region", "regions")],
        Value::object([
            ("region", Value::text("ap-south")),
            (
                "regions",
                Value::list(vec![Value::text("eu-west"), Value::text("us-east")]),
            ),
        ]),
    );
    assert_eq!(consistency(&report), ["membership_violated"]);
    let finding = report.refusal().expect("one finding");
    assert_eq!(finding.fields(), ["region", "regions"]);
    assert!(finding.detail().contains("eu-west, us-east"));
}

#[test]
fn a_membership_list_carrying_a_non_text_member_is_not_comparable() {
    let report = judge(
        vec![Relation::member_of("region", "regions")],
        Value::object([
            ("region", Value::text("eu-west")),
            (
                "regions",
                Value::list(vec![Value::text("eu-west"), Value::integer(3)]),
            ),
        ]),
    );
    assert_eq!(consistency(&report), ["membership_not_comparable"]);
}

#[test]
fn one_of_accepts_exactly_one_and_a_null_field_declares_nothing() {
    let spec = Spec::new(vec![
        Field::required("digest", FieldType::Text).expect("an identifier"),
        Field::optional("signature", FieldType::Text).expect("an identifier"),
    ])
    .expect("a spec");
    let body = Value::object([("digest", Value::text("ab")), ("signature", Value::Null)]);
    let validator = Validator::new(spec, vec![Relation::one_of(&["digest", "signature"])], None)
        .expect("one relation");
    let report = validator.validate(&Document::new("release.json", body).expect("a document"));
    assert!(
        consistency(&report).is_empty(),
        "a field written as null declares nothing, so exactly one is declared"
    );
    assert_eq!(
        report.codes(),
        ["wrong_type"],
        "and it is still a value of no declared type"
    );
}

#[test]
fn one_of_refuses_two_declared_fields() {
    let report = judge(
        vec![Relation::one_of(&["digest", "signature"])],
        Value::object([
            ("digest", Value::text("ab")),
            ("signature", Value::text("cd")),
        ]),
    );
    assert_eq!(consistency(&report), ["one_of_conflict"]);
    let finding = report.refusal().expect("one finding");
    assert_eq!(finding.fields(), ["digest", "signature"]);
    assert_eq!(finding.location(), "digest");
}

#[test]
fn one_of_refuses_none_declared() {
    let report = judge(
        vec![Relation::one_of(&["digest", "signature"])],
        Value::object([("other", Value::integer(1))]),
    );
    assert_eq!(consistency(&report), ["one_of_absent"]);
}

#[test]
fn an_implication_requires_its_conclusion_when_the_premise_holds() {
    let report = judge(
        vec![Relation::implies("mode", "strict", "waiver", None)],
        Value::object([("mode", Value::text("strict"))]),
    );
    assert_eq!(consistency(&report), ["implication_violated"]);
    assert_eq!(report.refusal().expect("one").fields(), ["mode", "waiver"]);
}

#[test]
fn an_implication_can_require_a_value_in_its_conclusion() {
    let report = judge(
        vec![Relation::implies(
            "mode",
            "strict",
            "decision",
            Some("deny"),
        )],
        Value::object([
            ("mode", Value::text("strict")),
            ("decision", Value::text("allow")),
        ]),
    );
    assert_eq!(consistency(&report), ["implication_violated"]);
    assert!(report.refusal().expect("one").detail().contains("\"deny\""));
}

#[test]
fn an_implication_is_satisfied_when_its_premise_does_not_hold() {
    let report = judge(
        vec![Relation::implies("mode", "strict", "waiver", None)],
        Value::object([("mode", Value::text("advisory"))]),
    );
    assert!(report.is_clean());
    assert!(
        report.unjudged().is_empty(),
        "a premise that does not hold is judged, not skipped"
    );
}

#[test]
fn an_implication_with_a_non_text_premise_is_not_comparable() {
    let report = judge(
        vec![Relation::implies("mode", "strict", "waiver", None)],
        Value::object([("mode", Value::integer(1))]),
    );
    assert_eq!(consistency(&report), ["implication_not_comparable"]);
}

// ported: scripts/validate.py::check_consistency (an absent operand made the rule `continue`)
#[test]
fn an_absent_operand_is_recorded_as_unjudged_and_not_as_a_pass() {
    let report = judge(
        vec![Relation::equal("version_number", "revision")],
        Value::object([("version_number", Value::integer(7))]),
    );
    assert!(report.is_clean(), "an absent optional field is not a fault");
    assert_eq!(
        report.unjudged(),
        ["equal(version_number, revision)"],
        "the report says the relation never ran"
    );
    assert_eq!(report.refusal(), None);
}

#[test]
fn the_canonical_forms_of_every_kind_render_deterministically() {
    assert_eq!(Relation::equal("a", "b").id(), "equal(a, b)");
    assert_eq!(Relation::at_most("a", "b").id(), "at-most(a, b)");
    assert_eq!(Relation::member_of("a", "b").id(), "member-of(a, b)");
    assert_eq!(Relation::one_of(&["a", "b"]).id(), "one-of(a, b)");
    assert_eq!(
        Relation::implies("a", "x", "b", None).id(),
        "implies(a = \"x\", b)"
    );
    assert_eq!(
        Relation::implies("a", "x", "b", Some("y")).id(),
        "implies(a = \"x\", b = \"y\")"
    );
}

#[test]
fn codes_are_the_documented_ones() {
    assert_eq!(Code::EqualMismatch.as_str(), "equal_mismatch");
    assert_eq!(Code::OneOfAbsent.as_str(), "one_of_absent");
    assert_eq!(
        Code::ImplicationNotComparable.as_str(),
        "implication_not_comparable"
    );
    assert_eq!(Code::MembershipNotComparable.layer(), Layer::Consistency);
}
