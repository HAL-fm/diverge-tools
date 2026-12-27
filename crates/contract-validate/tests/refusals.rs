//! Load-time refusals: an unrecognised word is refused, never a rule that silently does not fire.

mod support;

use contract_validate::{
    Class, Document, Field, FieldType, Pin, Pins, Refusal, Relation, RetentionFields, Spec,
    UnknownPolicy, Validator, Value, Vocabulary,
};

/// The refusal of a rule read from data.
fn parse(kind: &str, operands: &[&str]) -> Refusal {
    Relation::parse(kind, operands).expect_err("this kind is not implemented")
}

#[test]
fn an_unrecognised_rule_kind_is_refused_with_the_word_quoted_back() {
    for kind in [
        "allOf",
        "anyOf",
        "oneOf",
        "not",
        "if",
        "$ref",
        "pattern",
        "format",
        "uniqueItems",
        "Equal",
        "",
    ] {
        let refusal = parse(kind, &["a", "b"]);
        assert_eq!(refusal.code(), "unknown_rule_kind", "kind {kind:?}");
        assert!(
            refusal.to_string().contains(&format!("{kind:?}")),
            "the refusal quotes the word: {refusal}"
        );
    }
}

#[test]
fn every_implemented_rule_kind_parses_from_data() {
    assert_eq!(
        Relation::parse("equal", &["a", "b"]).expect("a rule"),
        Relation::equal("a", "b")
    );
    assert_eq!(
        Relation::parse("at-most", &["a", "b"]).expect("a rule"),
        Relation::at_most("a", "b")
    );
    assert_eq!(
        Relation::parse("member-of", &["a", "b"]).expect("a rule"),
        Relation::member_of("a", "b")
    );
    assert_eq!(
        Relation::parse("one-of", &["a", "b", "c"]).expect("a rule"),
        Relation::one_of(&["a", "b", "c"])
    );
    assert_eq!(
        Relation::parse("implies", &["a", "x", "b"]).expect("a rule"),
        Relation::implies("a", "x", "b", None)
    );
    assert_eq!(
        Relation::parse("implies", &["a", "x", "b", "y"]).expect("a rule"),
        Relation::implies("a", "x", "b", Some("y"))
    );
}

#[test]
fn an_unrecognised_field_type_is_refused() {
    for word in [
        "$ref",
        "allOf",
        "pattern",
        "format",
        "number",
        "array",
        "null",
        "object-with-schema",
        "",
    ] {
        let refusal = FieldType::parse(word).expect_err("not a type here");
        assert_eq!(refusal.code(), "unknown_field_type", "word {word:?}");
    }
}

#[test]
fn a_structural_type_word_without_its_operand_is_refused() {
    for word in ["closed-set", "object", "object-list"] {
        let refusal = FieldType::parse(word).expect_err("needs its members or its spec");
        assert_eq!(refusal.code(), "field_type_needs_operand", "word {word:?}");
    }
    for word in ["text", "text-list", "integer", "boolean"] {
        assert_eq!(
            FieldType::parse(word).expect("a bare type").word(),
            word,
            "the word round-trips"
        );
    }
}

#[test]
fn a_rule_with_the_wrong_number_of_operands_is_refused() {
    for (kind, operands) in [
        ("equal", vec!["a"]),
        ("equal", vec!["a", "b", "c"]),
        ("at-most", vec!["a"]),
        ("member-of", vec!["a", "b", "c"]),
        ("one-of", vec!["a"]),
        ("implies", vec!["a", "b"]),
        ("implies", vec!["a", "b", "c", "d", "e"]),
    ] {
        let refusal = parse(kind, &operands);
        assert_eq!(
            refusal.code(),
            "malformed_rule",
            "{kind} with {} operand(s)",
            operands.len()
        );
    }
}

#[test]
fn a_relation_that_relates_a_field_to_itself_is_refused() {
    let spec = support::release_spec();
    let refusal = Validator::new(spec, vec![Relation::equal("revision", "revision")], None)
        .expect_err("a field is not a relation to itself");
    assert_eq!(refusal.code(), "malformed_rule");
    assert!(refusal.to_string().contains("about nothing"));
}

#[test]
fn a_relation_operand_that_is_not_a_field_path_is_refused() {
    for operand in ["", "a..b", "1abc", "a.b c", "a/b"] {
        let spec = support::release_spec();
        let refusal = Validator::new(spec, vec![Relation::equal(operand, "revision")], None)
            .expect_err("not a path");
        assert_eq!(refusal.code(), "malformed_rule", "operand {operand:?}");
    }
}

#[test]
fn one_of_listing_the_same_field_twice_is_refused() {
    let spec = support::release_spec();
    let refusal = Validator::new(
        spec,
        vec![Relation::one_of(&["revision", "revision"])],
        None,
    )
    .expect_err("twice is ambiguous");
    assert_eq!(refusal.code(), "malformed_rule");
}

#[test]
fn an_implication_with_an_empty_value_is_refused() {
    let spec = support::release_spec();
    let refusal = Validator::new(
        spec,
        vec![Relation::implies("notes", "", "revision", None)],
        None,
    )
    .expect_err("an empty premise names no value");
    assert_eq!(refusal.code(), "malformed_rule");
}

#[test]
fn an_empty_spec_is_refused_because_it_would_pass_every_document() {
    let refusal = Spec::new(Vec::new()).expect_err("a spec that constrains nothing");
    assert_eq!(refusal.code(), "empty_spec");
}

#[test]
fn a_spec_declaring_one_field_twice_is_refused() {
    let refusal = Spec::new(vec![
        Field::required("a", FieldType::Text).expect("an identifier"),
        Field::optional("a", FieldType::Integer).expect("an identifier"),
    ])
    .expect_err("two declarations of one field");
    assert_eq!(refusal.code(), "duplicate_field");
}

#[test]
fn a_field_name_that_is_not_an_identifier_is_refused() {
    for name in ["", "a.b", "a b", "1abc", "a:b"] {
        let refusal = Field::required(name, FieldType::Text).expect_err("not an identifier");
        assert_eq!(refusal.code(), "malformed_field", "name {name:?}");
    }
}

#[test]
fn a_closed_set_with_no_member_is_refused() {
    let refusal =
        FieldType::closed_set(std::iter::empty::<&str>()).expect_err("a set that admits nothing");
    assert_eq!(refusal.code(), "empty_set");
}

#[test]
fn a_closed_set_member_that_is_not_printable_ascii_is_refused() {
    let refusal = FieldType::closed_set(["ok", "tw\u{e9}"]).expect_err("not ASCII");
    assert_eq!(refusal.code(), "malformed_field");
}

#[test]
fn a_document_identifier_that_is_not_usable_is_refused() {
    for id in ["", " rel.json", "rel.json ", "r\u{e9}l.json"] {
        let refusal = Document::new(id, Value::object([("a", Value::integer(1))]))
            .expect_err("not a usable identifier");
        assert_eq!(refusal.code(), "malformed_document", "id {id:?}");
    }
}

#[test]
fn a_document_body_that_is_not_an_object_is_refused() {
    let refusal = Document::new("rel.json", Value::integer(1)).expect_err("no field to name");
    assert_eq!(refusal.code(), "malformed_document");
    assert!(refusal.to_string().contains("not an object"));
}

#[test]
fn a_pin_digest_that_is_not_sixty_four_lowercase_hex_digits_is_refused() {
    let upper = "A".repeat(64);
    let non_hex = "g".repeat(64);
    let short = "a".repeat(63);
    for digest in ["", "abc", upper.as_str(), non_hex.as_str(), short.as_str()] {
        let refusal = Pin::active("release-contract", digest).expect_err("not a digest");
        assert_eq!(refusal.code(), "malformed_digest", "digest {digest:?}");
    }
}

#[test]
fn a_pin_name_that_is_not_an_identifier_is_refused() {
    let refusal =
        Pin::active("contracts/release.json", &"a".repeat(64)).expect_err("not an identifier");
    assert_eq!(refusal.code(), "malformed_pin");
}

#[test]
fn one_artifact_pinned_twice_is_refused() {
    let digest = "a".repeat(64);
    let refusal = Pins::new(vec![
        Pin::active("release-contract", &digest).expect("a pin"),
        Pin::superseded("release-contract", &digest).expect("a pin"),
    ])
    .expect_err("two pins for one name");
    assert_eq!(refusal.code(), "duplicate_pin");
}

#[test]
fn two_active_pins_for_one_artifact_are_refused_as_a_contradiction() {
    let digest = "a".repeat(64);
    let refusal = Pins::new(vec![
        Pin::active("release-contract", &digest).expect("a pin"),
        Pin::active("release-contract", &digest).expect("a pin"),
    ])
    .expect_err("two live digests for one artifact");
    assert_eq!(refusal.code(), "duplicate_active_pin");
}

#[test]
fn the_marker_may_not_also_be_declared_as_a_class() {
    let refusal = Vocabulary::new(
        "needs-class",
        vec![Class::new("needs-class").expect("an identifier")],
    )
    .expect_err("a marker is not a class");
    assert_eq!(refusal.code(), "marker_declared_as_class");
}

#[test]
fn one_class_declared_twice_is_refused() {
    let refusal = Vocabulary::new(
        "needs-class",
        vec![
            Class::new("keep-for-audit").expect("an identifier"),
            Class::new("keep-for-audit").expect("an identifier"),
        ],
    )
    .expect_err("twice");
    assert_eq!(refusal.code(), "duplicate_class");
}

#[test]
fn a_marker_that_is_not_an_identifier_is_refused() {
    let refusal = Vocabulary::empty("needs class").expect_err("not an identifier");
    assert_eq!(refusal.code(), "malformed_vocabulary");
}

#[test]
fn a_class_restricted_to_no_kind_is_refused() {
    let refusal = Class::new("keep-with-origin")
        .expect("an identifier")
        .only_for(&[])
        .expect_err("a class nobody may use");
    assert_eq!(refusal.code(), "malformed_class");
}

#[test]
fn a_retention_field_mapping_naming_one_field_twice_is_refused() {
    let refusal =
        RetentionFields::new("retention", "retention", "retention_window").expect_err("two roles");
    assert_eq!(refusal.code(), "malformed_vocabulary");
}

#[test]
fn an_unknown_field_policy_is_a_declared_word_not_a_default() {
    assert_eq!(UnknownPolicy::Refuse.as_str(), "refuse");
    assert_eq!(UnknownPolicy::Ignore.as_str(), "ignore");
    assert_eq!(
        Spec::new(vec![
            Field::required("a", FieldType::Text).expect("an identifier")
        ])
        .expect("a spec")
        .unknown_policy(),
        UnknownPolicy::Refuse
    );
}

#[test]
fn every_refusal_code_is_stable_and_ranked() {
    let codes: Vec<(&str, u8)> = vec![
        (
            Refusal::MalformedDocument {
                found: String::new(),
                problem: "x",
            }
            .code(),
            0,
        ),
        (
            Refusal::MalformedField {
                found: String::new(),
                problem: "x",
            }
            .code(),
            1,
        ),
        (
            Refusal::DuplicateField {
                field: "a".to_owned(),
            }
            .code(),
            2,
        ),
        (Refusal::EmptySpec.code(), 3),
        (Refusal::EmptySet.code(), 4),
        (
            Refusal::UnknownFieldType {
                found: "x".to_owned(),
            }
            .code(),
            5,
        ),
        (
            Refusal::FieldTypeNeedsOperand {
                found: "x".to_owned(),
            }
            .code(),
            6,
        ),
        (
            Refusal::MalformedRule {
                found: "x".to_owned(),
                problem: "x",
            }
            .code(),
            7,
        ),
        (
            Refusal::UnknownRuleKind {
                found: "x".to_owned(),
            }
            .code(),
            8,
        ),
        (
            Refusal::MalformedPin {
                found: "x".to_owned(),
                problem: "x",
            }
            .code(),
            9,
        ),
        (
            Refusal::DuplicatePin {
                name: "a".to_owned(),
            }
            .code(),
            10,
        ),
        (
            Refusal::DuplicateActivePin {
                name: "a".to_owned(),
            }
            .code(),
            11,
        ),
        (
            Refusal::MalformedDigest {
                found: "x".to_owned(),
                problem: "x",
            }
            .code(),
            12,
        ),
        (
            Refusal::MalformedClass {
                found: "x".to_owned(),
                problem: "x",
            }
            .code(),
            13,
        ),
        (
            Refusal::DuplicateClass {
                name: "a".to_owned(),
            }
            .code(),
            14,
        ),
        (
            Refusal::MarkerDeclaredAsClass {
                name: "a".to_owned(),
            }
            .code(),
            15,
        ),
        (
            Refusal::MalformedVocabulary {
                found: "x".to_owned(),
                problem: "x",
            }
            .code(),
            16,
        ),
    ];
    assert_eq!(codes.len(), 17, "every variant is listed once");
    let mut seen = std::collections::BTreeSet::new();
    for (code, _rank) in &codes {
        assert!(seen.insert(*code), "{code} is listed twice");
    }
    let ranks: Vec<u8> = codes.iter().map(|(_, rank)| *rank).collect();
    assert_eq!(ranks, (0u8..=16).collect::<Vec<u8>>());
}

#[test]
fn a_refusal_is_an_error_with_a_rendering() {
    let refusal = Refusal::EmptySpec;
    let as_error: &dyn std::error::Error = &refusal;
    assert!(!as_error.to_string().is_empty());
    assert!(as_error.to_string().contains("declares no field"));
}
