//! The compatibility layer: what may be added, and what may not be removed or retyped.

use contract_validate::{
    BreakKind, Field, FieldType, Layer, Report, Spec, UnknownPolicy, backward_compatibility,
    compatibility_findings,
};

fn spec(fields: Vec<Field>) -> Spec {
    Spec::new(fields).expect("a spec")
}

fn required(name: &str, field_type: FieldType) -> Field {
    Field::required(name, field_type).expect("an identifier")
}

fn optional(name: &str, field_type: FieldType) -> Field {
    Field::optional(name, field_type).expect("an identifier")
}

/// The breaks as `(path, kind word)` pairs, which is what a caller acts on.
fn pairs(old: &Spec, new: &Spec) -> Vec<(String, &'static str)> {
    backward_compatibility(old, new)
        .iter()
        .map(|found| (found.path().to_owned(), found.kind().code().as_str()))
        .collect()
}

// ported: vendor.py::check_backward_compatible (an additive change is not a break)
#[test]
fn an_added_optional_field_is_not_a_break() {
    let old = spec(vec![required("a", FieldType::Text)]);
    let new = spec(vec![
        required("a", FieldType::Text),
        optional("c", FieldType::Integer),
    ]);
    assert!(backward_compatibility(&old, &new).is_empty());
}

// ported: vendor.py::check_backward_compatible (a removed property breaks existing instances)
#[test]
fn a_removed_field_is_a_break() {
    let old = spec(vec![
        required("a", FieldType::Text),
        optional("b", FieldType::Text),
    ]);
    let new = spec(vec![required("a", FieldType::Text)]);
    assert_eq!(pairs(&old, &new), [("b".to_owned(), "field_removed")]);
    let detail = &backward_compatibility(&old, &new)[0];
    assert_eq!(detail.kind(), BreakKind::FieldRemoved);
    assert!(detail.detail().contains("no longer validates"));
}

// ported: vendor.py::check_backward_compatible (a changed type breaks existing instances)
#[test]
fn a_retyped_field_is_a_break() {
    let old = spec(vec![required("a", FieldType::Text)]);
    let new = spec(vec![required("a", FieldType::Integer)]);
    assert_eq!(pairs(&old, &new), [("a".to_owned(), "type_retyped")]);
    let breakage = &backward_compatibility(&old, &new)[0];
    assert!(breakage.detail().contains("was text and is integer"));
}

// ported: vendor.py::check_backward_compatible (a newly required property)
#[test]
fn a_newly_required_field_is_a_break() {
    let old = spec(vec![
        required("a", FieldType::Text),
        optional("b", FieldType::Text),
    ]);
    let new = spec(vec![
        required("a", FieldType::Text),
        required("b", FieldType::Text),
    ]);
    assert_eq!(pairs(&old, &new), [("b".to_owned(), "newly_required")]);
}

#[test]
fn a_field_that_did_not_exist_and_is_required_is_a_break() {
    let old = spec(vec![required("a", FieldType::Text)]);
    let new = spec(vec![
        required("a", FieldType::Text),
        required("c", FieldType::Integer),
    ]);
    assert_eq!(pairs(&old, &new), [("c".to_owned(), "newly_required")]);
}

#[test]
fn a_dropped_requirement_is_not_a_break() {
    let old = spec(vec![required("a", FieldType::Text)]);
    let new = spec(vec![optional("a", FieldType::Text)]);
    assert!(backward_compatibility(&old, &new).is_empty());
}

// ported: vendor.py::check_backward_compatible (enum values removed)
#[test]
fn a_narrowed_closed_set_is_a_break_naming_the_members_that_went() {
    let old = spec(vec![required(
        "s",
        FieldType::closed_set(["x", "y", "z"]).expect("three members"),
    )]);
    let new = spec(vec![required(
        "s",
        FieldType::closed_set(["x", "y"]).expect("two members"),
    )]);
    assert_eq!(pairs(&old, &new), [("s".to_owned(), "set_narrowed")]);
    assert!(
        backward_compatibility(&old, &new)[0]
            .detail()
            .contains("\"z\"")
    );
}

// ported: vendor.py::check_backward_compatible (an added enum value is compatible)
#[test]
fn a_widened_closed_set_is_not_a_break() {
    let old = spec(vec![required(
        "s",
        FieldType::closed_set(["x"]).expect("one member"),
    )]);
    let new = spec(vec![required(
        "s",
        FieldType::closed_set(["x", "y"]).expect("two members"),
    )]);
    assert!(backward_compatibility(&old, &new).is_empty());
}

// ported: vendor.py::check_backward_compatible (a newly required child property)
#[test]
fn a_nested_break_names_the_nested_path() {
    let old = spec(vec![required(
        "o",
        FieldType::object(spec(vec![optional("x", FieldType::Text)])),
    )]);
    let new = spec(vec![required(
        "o",
        FieldType::object(spec(vec![required("x", FieldType::Text)])),
    )]);
    assert_eq!(pairs(&old, &new), [("o.x".to_owned(), "newly_required")]);
}

// ported: vendor.py::check_backward_compatible (a nested property removed)
#[test]
fn a_removed_field_one_level_down_is_named_where_it_was() {
    let old = spec(vec![required(
        "o",
        FieldType::object(spec(vec![
            optional("x", FieldType::Text),
            optional("y", FieldType::Text),
        ])),
    )]);
    let new = spec(vec![required(
        "o",
        FieldType::object(spec(vec![optional("x", FieldType::Text)])),
    )]);
    assert_eq!(pairs(&old, &new), [("o.y".to_owned(), "field_removed")]);
}

#[test]
fn a_list_of_objects_is_walked_too() {
    let old = spec(vec![required(
        "items",
        FieldType::object_list(spec(vec![
            required("name", FieldType::Text),
            optional("note", FieldType::Text),
        ])),
    )]);
    let new = spec(vec![required(
        "items",
        FieldType::object_list(spec(vec![required("name", FieldType::Text)])),
    )]);
    assert_eq!(
        pairs(&old, &new),
        [("items.note".to_owned(), "field_removed")]
    );
}

#[test]
fn tightening_the_unknown_field_policy_is_a_break() {
    let old = spec(vec![required("a", FieldType::Text)]).with_unknown_policy(UnknownPolicy::Ignore);
    let new = spec(vec![required("a", FieldType::Text)]);
    assert_eq!(
        pairs(&old, &new),
        [("root".to_owned(), "unknown_policy_tightened")]
    );
    assert!(
        backward_compatibility(&old, &new)[0]
            .detail()
            .contains("extra field")
    );
}

#[test]
fn relaxing_the_unknown_field_policy_is_not_a_break() {
    let old = spec(vec![required("a", FieldType::Text)]);
    let new = spec(vec![required("a", FieldType::Text)]).with_unknown_policy(UnknownPolicy::Ignore);
    assert!(backward_compatibility(&old, &new).is_empty());
}

#[test]
fn identical_contracts_have_no_breaks() {
    let one = spec(vec![
        required("a", FieldType::Text),
        optional("b", FieldType::closed_set(["x", "y"]).expect("two members")),
    ]);
    let other = spec(vec![
        required("a", FieldType::Text),
        optional("b", FieldType::closed_set(["x", "y"]).expect("two members")),
    ]);
    assert!(backward_compatibility(&one, &other).is_empty());
}

#[test]
fn breaks_sort_by_path_and_then_by_kind_regardless_of_field_order() {
    let old = spec(vec![
        required("b", FieldType::Text),
        required("a", FieldType::Text),
        optional("c", FieldType::Text),
    ]);
    let new = spec(vec![
        required("a", FieldType::Integer),
        required("c", FieldType::Text),
    ]);
    let forwards = pairs(&old, &new);
    let reversed = pairs(
        &spec(vec![
            optional("c", FieldType::Text),
            required("a", FieldType::Text),
            required("b", FieldType::Text),
        ]),
        &spec(vec![
            required("c", FieldType::Text),
            required("a", FieldType::Integer),
        ]),
    );
    assert_eq!(forwards, reversed);
    assert_eq!(
        forwards,
        [
            ("a".to_owned(), "type_retyped"),
            ("b".to_owned(), "field_removed"),
            ("c".to_owned(), "newly_required"),
        ]
    );
}

#[test]
fn breaks_become_findings_in_the_compatibility_layer() {
    let old = spec(vec![optional("b", FieldType::Text)]);
    let new = spec(vec![required("b", FieldType::Text)]);
    let breaks = backward_compatibility(&old, &new);
    let report = Report::from_findings(compatibility_findings("release-contract", &breaks));
    assert_eq!(report.codes(), ["newly_required"]);
    let finding = report.refusal().expect("one finding");
    assert_eq!(finding.layer(), Layer::Compatibility);
    assert_eq!(finding.artifact(), "release-contract");
    assert_eq!(finding.location(), "b");
    assert_eq!(finding.fields(), ["b"]);
}

#[test]
fn every_break_kind_reports_its_documented_code_and_rank() {
    assert_eq!(BreakKind::FieldRemoved.code().as_str(), "field_removed");
    assert_eq!(BreakKind::TypeRetyped.code().as_str(), "type_retyped");
    assert_eq!(BreakKind::NewlyRequired.code().as_str(), "newly_required");
    assert_eq!(BreakKind::SetNarrowed.code().as_str(), "set_narrowed");
    assert_eq!(
        BreakKind::UnknownPolicyTightened.code().as_str(),
        "unknown_policy_tightened"
    );
    let ranks: Vec<u8> = BreakKind::ALL.iter().map(|kind| kind.rank()).collect();
    assert_eq!(ranks, [0, 1, 2, 3, 4]);
}
