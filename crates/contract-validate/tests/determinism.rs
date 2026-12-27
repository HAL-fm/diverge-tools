//! The order: findings sorted by content, and one refusal chosen by rank.
//!
//! Three claims are proved here. Permuting the relation list changes nothing. Writing the document's
//! keys in another order changes nothing. When several findings exist, the refusal is the least of
//! them, not the first rule that fired.

mod support;

use contract_validate::{
    Class, Document, Pin, Pins, Refusal, Relation, Report, Retention, RetentionFields, Validator,
    Value, Vendored, Vocabulary, sha256_hex,
};

/// A document with one fault of each kind this crate has here: an equality that fails, an ordering
/// that fails, a one-of with both fields declared, and one relation whose operand is absent.
fn body() -> Value {
    Value::object([
        ("release_id", Value::text("chart")),
        ("version_number", Value::integer(7)),
        ("revision", Value::integer(8)),
        ("maximum", Value::integer(9)),
        ("digest", Value::text("ab")),
        ("signature", Value::text("cd")),
    ])
}

fn rules() -> Vec<Relation> {
    vec![
        Relation::equal("version_number", "revision"),
        Relation::at_most("revision", "maximum"),
        Relation::one_of(&["digest", "signature"]),
        Relation::member_of("release_id", "tags"),
    ]
}

fn judge(document: &Document, relations: Vec<Relation>) -> Report {
    let validator = Validator::new(support::typed_spec_of(document.body()), relations, None)
        .expect("these relations load");
    validator.validate(document)
}

fn retention_layer() -> Retention {
    let vocabulary = Vocabulary::new(
        "needs-class",
        vec![Class::new("keep-for-audit").expect("an identifier")],
    )
    .expect("a vocabulary");
    Retention::new(
        RetentionFields::new("retention", "artifact_kind", "retention_window")
            .expect("three names"),
        vocabulary,
    )
}

#[test]
fn permuting_the_relation_list_gives_the_identical_report() {
    let document = Document::new("release.json", body()).expect("a document");
    let baseline = judge(&document, rules());
    assert_eq!(baseline.findings().len(), 2);

    for start in 0..rules().len() {
        let mut rotated = rules();
        rotated.rotate_left(start);
        assert_eq!(judge(&document, rotated.clone()), baseline);

        rotated.reverse();
        assert_eq!(judge(&document, rotated), baseline);
    }
}

#[test]
fn the_rendered_report_is_identical_under_permutation() {
    let document = Document::new("release.json", body()).expect("a document");
    let baseline: Vec<String> = judge(&document, rules())
        .findings()
        .iter()
        .map(ToString::to_string)
        .collect();

    let mut reversed = rules();
    reversed.reverse();
    let permuted: Vec<String> = judge(&document, reversed)
        .findings()
        .iter()
        .map(ToString::to_string)
        .collect();
    assert_eq!(baseline, permuted);
}

#[test]
fn writing_the_document_keys_in_another_order_gives_the_identical_report() {
    let one = Document::new("release.json", body()).expect("a document");
    let mut pairs: Vec<(String, Value)> = body()
        .as_object()
        .expect("an object")
        .iter()
        .map(|(key, held)| (key.clone(), held.clone()))
        .collect();
    pairs.reverse();
    let other = Document::new("release.json", Value::object(pairs)).expect("a document");

    assert_eq!(one.body(), other.body(), "an object is a sorted map");
    assert_eq!(judge(&one, rules()), judge(&other, rules()));
}

#[test]
fn the_refusal_is_the_least_finding_not_the_first_rule_that_fired() {
    let document = Document::new(
        "artifact.json",
        Value::object([
            ("retention", Value::text("keep-forever")),
            ("version_number", Value::integer(7)),
            ("revision", Value::integer(8)),
        ]),
    )
    .expect("a document");

    let consistency = Validator::new(
        support::typed_spec_of(document.body()),
        vec![Relation::equal("version_number", "revision")],
        None,
    )
    .expect("one relation")
    .validate(&document);
    let retention = Validator::new(
        support::typed_spec_of(document.body()),
        Vec::new(),
        Some(retention_layer()),
    )
    .expect("no relations")
    .validate(&document);

    assert_eq!(consistency.codes(), ["equal_mismatch"]);
    assert_eq!(retention.codes(), ["retention_unregistered"]);

    let forwards: Vec<_> = consistency
        .findings()
        .iter()
        .chain(retention.findings())
        .cloned()
        .collect();
    let backwards: Vec<_> = retention
        .findings()
        .iter()
        .chain(consistency.findings())
        .cloned()
        .collect();
    let one = Report::from_findings(forwards);
    let other = Report::from_findings(backwards);
    assert_eq!(one, other);
    assert_eq!(one.codes(), ["equal_mismatch", "retention_unregistered"]);
    assert_eq!(
        one.refusal().map(contract_validate::Finding::code),
        Some(contract_validate::Code::EqualMismatch),
        "consistency outranks retention, whatever order the findings were collected in"
    );
}

#[test]
fn findings_sort_by_layer_then_by_artifact() {
    let one = Document::new(
        "b.json",
        Value::object([("release_id", Value::text("chart"))]),
    )
    .expect("a document");
    let other = Document::new(
        "a.json",
        Value::object([("release_id", Value::text("chart"))]),
    )
    .expect("a document");
    let validator = Validator::new(support::release_spec(), Vec::new(), None).expect("one spec");

    let mut findings = validator.validate(&one).findings().to_vec();
    findings.extend(validator.validate(&other).findings().to_vec());
    let pinned = Pin::active("release-contract", &sha256_hex(b"vetted")).expect("a pin");
    findings.extend(Pins::new(vec![pinned]).expect("one pin").verify(&[]));

    let report = Report::from_findings(findings);
    let order: Vec<(&str, &str)> = report
        .findings()
        .iter()
        .map(|finding| (finding.layer().as_str(), finding.artifact()))
        .collect();
    assert_eq!(
        order,
        [
            ("schema", "a.json"),
            ("schema", "a.json"),
            ("schema", "b.json"),
            ("schema", "b.json"),
            ("integrity", "release-contract"),
        ]
    );
    assert_eq!(
        report.refusal().map(|finding| finding.artifact()),
        Some("a.json")
    );
}

#[test]
fn one_relation_stated_twice_is_one_finding() {
    let document = Document::new("release.json", body()).expect("a document");
    let report = judge(
        &document,
        vec![
            Relation::equal("version_number", "revision"),
            Relation::equal("version_number", "revision"),
            Relation::equal("version_number", "revision"),
        ],
    );
    assert_eq!(report.findings().len(), 1);
    assert_eq!(report.unjudged().len(), 0);
}

#[test]
fn one_absent_operand_stated_twice_is_one_unjudged_relation() {
    let document = Document::new("release.json", body()).expect("a document");
    let report = judge(
        &document,
        vec![
            Relation::member_of("release_id", "tags"),
            Relation::member_of("release_id", "tags"),
        ],
    );
    assert!(report.is_clean());
    assert_eq!(report.unjudged().len(), 1);
}

#[test]
fn the_least_load_refusal_does_not_depend_on_the_order_the_rules_were_listed_in() {
    let malformed = Refusal::MalformedRule {
        found: "equal(a a, b)".to_owned(),
        problem: "an operand carries a character outside ASCII letters, digits, '_' and '-'",
    };
    let unknown = Refusal::UnknownRuleKind {
        found: "allOf".to_owned(),
    };
    let forwards = Refusal::least(vec![unknown.clone(), malformed.clone()]);
    let backwards = Refusal::least(vec![malformed, unknown]);
    assert_eq!(forwards, backwards);
    assert_eq!(
        forwards.map(|refusal| refusal.code()),
        Some("malformed_rule")
    );
}

#[test]
fn a_validator_refuses_the_least_of_two_bad_relations_whatever_the_order() {
    let spec = support::release_spec();
    let one = Relation::one_of(&["only_one"]);
    let other = Relation::equal("1bad", "revision");
    let forwards = Validator::new(spec.clone(), vec![one.clone(), other.clone()], None)
        .expect_err("both relations are unusable");
    let backwards =
        Validator::new(spec, vec![other, one], None).expect_err("both relations are unusable");
    assert_eq!(forwards, backwards);
    assert_eq!(forwards.code(), "malformed_rule");
}

#[test]
fn a_pin_set_permuted_verifies_to_the_same_findings() {
    let names = ["gamma-contract", "alpha-contract", "beta-contract"];
    let mut pins = Vec::new();
    for name in names {
        pins.push(Pin::active(name, &sha256_hex(b"vetted")).expect("a pin"));
    }
    let forwards = Pins::new(pins.clone()).expect("distinct names");
    pins.reverse();
    let backwards = Pins::new(pins).expect("distinct names");
    let supplied = [Vendored::new("alpha-contract", b"edited")];
    assert_eq!(forwards.verify(&supplied), backwards.verify(&supplied));
}
