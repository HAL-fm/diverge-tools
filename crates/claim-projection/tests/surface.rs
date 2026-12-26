//! Declarations that cannot be read, values that are not names, and the stable codes a caller routes
//! on.
//!
//! A refusal here is a declaration the crate would not accept, or an input it would not read. Each
//! one is checked for the code it carries, because a code that moves between releases is a routing
//! table that silently stops working, and for the sentence it carries, because an operator reads the
//! sentence and a program reads the code.
//!
//! These are tests for a new crate, not a port: there is no reference implementation to cite.

mod support;

use claim_projection::{
    Assertion, Attribute, AttributeName, Claim, Group, GroupDeclaration, Held, Precedence,
    Projector, Refusal, Segment, SourceId, SubjectId, Value, Whitelist,
};
use support::*;

#[test]
fn a_name_outside_the_segment_shape_is_refused() {
    // The shape is the naming layer's: lowercase alphanumerics with `.`, `_` and `-` between them.
    for text in [
        "role",
        "subject.placement",
        "subject_placement",
        "subject-placement",
        "v2",
    ] {
        assert!(
            Group::parse(text).is_ok(),
            "{text:?} is a name in the naming layer's shape"
        );
    }

    let refused = ["", "Role", "-role", "role.", "a..b", "a b", "role/"];
    for text in refused {
        match Group::parse(text) {
            Ok(name) => panic!("{text:?} was accepted as {name}"),
            Err(refusal) => {
                assert_eq!(refusal.code(), "malformed_name", "{text:?}");
                assert!(
                    refusal.to_string().contains("group name"),
                    "the refusal says which part of a name it was reading: {refusal}"
                );
            }
        }
    }

    // The reason is stated, not just the verdict, so an operator can fix the declaration.
    match Group::parse("Role") {
        Ok(name) => panic!("an uppercase name was accepted as {name}"),
        Err(refusal) => assert!(
            refusal.to_string().contains("lowercase letter"),
            "case is not folded: {refusal}"
        ),
    }
    match Group::parse("role.") {
        Ok(name) => panic!("a trailing separator was accepted as {name}"),
        Err(refusal) => assert!(
            refusal.to_string().contains("ends with a separator"),
            "{refusal}"
        ),
    }
    match Segment::parse("") {
        Ok(name) => panic!("an empty segment was accepted as {name}"),
        Err(refusal) => assert_eq!(refusal.code(), "malformed_name"),
    }

    assert!(
        Group::parse(&"a".repeat(64)).is_err(),
        "a name longer than the 63-byte cap"
    );
    assert!(Group::parse(&"a".repeat(63)).is_ok());
}

#[test]
fn an_attribute_and_a_source_are_read_with_their_own_kind() {
    assert_eq!(
        AttributeName::parse("role")
            .expect("an attribute name")
            .as_str(),
        "role"
    );
    assert_eq!(
        SourceId::parse("directory")
            .expect("a source name")
            .as_str(),
        "directory"
    );

    // A refusal says which part of a name the reader was reading, so a message points at the
    // declaration that is wrong rather than at the crate.
    let attribute = AttributeName::parse("Role").expect_err("not an attribute name");
    assert!(
        attribute.to_string().contains("attribute name"),
        "{attribute}"
    );
    let source = SourceId::parse("Agent").expect_err("not a source name");
    assert!(source.to_string().contains("source name"), "{source}");
    let segment = Segment::parse("Role").expect_err("not a segment");
    assert!(segment.to_string().contains("segment name"), "{segment}");
}

#[test]
fn a_subject_identifier_is_validated_once() {
    for text in [
        "",
        "has space",
        "urn:diverge:subject:1\n",
        "/leading",
        "trailing/",
    ] {
        match SubjectId::parse(text) {
            Ok(subject) => panic!("{text:?} was accepted as a subject: {subject}"),
            Err(refusal) => assert_eq!(refusal.code(), "malformed_subject", "{text:?}"),
        }
    }
    let subject = subject();
    assert_eq!(subject.as_str(), "urn:diverge:directory:subject:991");
    assert_eq!(subject.to_string(), "urn:diverge:directory:subject:991");
}

#[test]
fn a_whitelist_that_declares_nothing_is_refused() {
    let refusal = Whitelist::new(Vec::new()).expect_err("an empty whitelist projects nothing");
    assert_eq!(refusal.code(), "invalid_whitelist");
    assert!(refusal.to_string().contains("no groups"), "{refusal}");
}

#[test]
fn a_group_declared_without_attributes_is_refused() {
    let refusal = Whitelist::new(vec![GroupDeclaration::new(group("identity"), Vec::new())])
        .expect_err("a group that grants nothing hides a mistake");
    assert_eq!(refusal.code(), "invalid_whitelist");
    assert!(refusal.to_string().contains("no attributes"), "{refusal}");
}

#[test]
fn a_group_declared_twice_is_refused() {
    let refusal = Whitelist::new(vec![
        GroupDeclaration::new(group("identity"), vec![attribute("role")]),
        GroupDeclaration::new(group("identity"), vec![attribute("team")]),
    ])
    .expect_err("the whitelist would not say which declaration applies");
    assert_eq!(refusal.code(), "invalid_whitelist");
    assert!(refusal.to_string().contains("twice"), "{refusal}");
}

#[test]
fn an_attribute_declared_twice_under_one_group_is_refused() {
    let refusal = Whitelist::new(vec![GroupDeclaration::new(
        group("identity"),
        vec![attribute("role"), attribute("role")],
    )])
    .expect_err("one name declared twice is ambiguous");
    assert_eq!(refusal.code(), "invalid_whitelist");
}

#[test]
fn a_valid_whitelist_reports_what_it_declares() {
    let whitelist = whitelist(&[("identity", &["role", "team"]), ("placement", &["slot"])]);
    assert_eq!(whitelist.len(), 3);
    assert!(!whitelist.is_empty());
    assert!(whitelist.allows(&group("identity"), &attribute("team")));
    assert!(!whitelist.allows(&group("identity"), &attribute("slot")));
    assert!(!whitelist.allows(&group("placement"), &attribute("team")));
    assert_eq!(
        whitelist.groups().map(Group::as_str).collect::<Vec<&str>>(),
        ["identity", "placement"]
    );
    let declared = whitelist
        .attributes(&group("identity"))
        .expect("the group is declared");
    assert_eq!(
        declared
            .iter()
            .map(AttributeName::as_str)
            .collect::<Vec<&str>>(),
        ["role", "team"]
    );
    assert_eq!(
        whitelist
            .qualifiers()
            .map(|qualifier| qualifier.to_string())
            .collect::<Vec<String>>(),
        ["identity/role", "identity/team", "placement/slot"]
    );
}

#[test]
fn a_precedence_that_ranks_nothing_is_refused() {
    let refusal = Precedence::new(Vec::new()).expect_err("nothing would be ranked");
    assert_eq!(refusal.code(), "invalid_precedence");
    assert!(refusal.to_string().contains("no sources"), "{refusal}");
}

#[test]
fn a_precedence_that_ranks_one_source_twice_is_refused() {
    let refusal = Precedence::new(vec![
        source("directory"),
        source("agent"),
        source("directory"),
    ])
    .expect_err("one source cannot hold two ranks");
    assert_eq!(refusal.code(), "invalid_precedence");
    assert!(refusal.to_string().contains("twice"), "{refusal}");
}

#[test]
fn a_valid_precedence_reports_its_ranks() {
    let precedence = precedence(&["directory", "agent", "ledger"]);
    assert_eq!(precedence.len(), 3);
    assert!(!precedence.is_empty());
    assert_eq!(precedence.rank_of(&source("directory")), Some(0));
    assert_eq!(precedence.rank_of(&source("ledger")), Some(2));
    assert_eq!(precedence.rank_of(&source("nowhere")), None);
    assert_eq!(
        precedence
            .sources()
            .map(SourceId::as_str)
            .collect::<Vec<&str>>(),
        ["directory", "agent", "ledger"]
    );
}

#[test]
fn a_claim_with_no_attributes_is_refused() {
    let refusal = Claim::new(source("directory"), group("identity"), Vec::new())
        .expect_err("a claim that asserts nothing asserts nothing");
    assert_eq!(refusal.code(), "empty_claim");
    assert!(refusal.to_string().contains("no attributes"), "{refusal}");
}

#[test]
fn a_claim_reports_what_it_carries() {
    let claim = claim(
        "directory",
        "identity",
        vec![asserted("role", "admin"), derived("team", "core")],
    );
    assert_eq!(claim.source().as_str(), "directory");
    assert_eq!(claim.group().as_str(), "identity");
    assert_eq!(claim.attributes().len(), 2);
    assert_eq!(claim.attributes()[0].assertion(), Assertion::Asserted);
    assert_eq!(claim.attributes()[1].assertion(), Assertion::Derived);
    assert!(Assertion::Derived.needs_backing());
    assert!(!Assertion::Asserted.needs_backing());
    assert_eq!(Assertion::Derived.as_str(), "derived");
}

#[test]
fn an_attribute_can_be_built_with_an_explicit_assertion() {
    let attribute = Attribute::new(attribute("role"), Value::text("admin"), Assertion::Derived);
    assert_eq!(attribute.assertion(), Assertion::Derived);
    assert_eq!(attribute.value(), &Value::text("admin"));
    assert_eq!(attribute.name().as_str(), "role");
}

#[test]
fn a_value_reports_its_own_kind() {
    let text = Value::text("admin");
    assert_eq!(text.kind(), "text");
    assert_eq!(text.as_text(), Some("admin"));
    assert_eq!(text.as_number(), None);
    assert_eq!(text.to_string(), "\"admin\"");

    let number = Value::number(7);
    assert_eq!(number.kind(), "number");
    assert_eq!(number.as_number(), Some(7));
    assert_eq!(number.to_string(), "7");

    let flag = Value::flag(true);
    assert_eq!(flag.kind(), "flag");
    assert_eq!(flag.as_flag(), Some(true));
    assert_eq!(flag.to_string(), "true");

    let list = Value::list(["a", "b"]);
    assert_eq!(list.kind(), "list");
    assert_eq!(
        list.as_list(),
        Some(["a".to_owned(), "b".to_owned()].as_slice())
    );
    assert_eq!(list.as_text(), None);

    // Compared exactly, never normalised: case is part of a value.
    assert_ne!(Value::text("Admin"), Value::text("admin"));
}

#[test]
fn a_qualifier_renders_both_of_its_halves() {
    let qualifier = qualifier("subject.placement", "slot");
    assert_eq!(qualifier.to_string(), "subject.placement/slot");
    assert_eq!(qualifier.group().as_str(), "subject.placement");
    assert_eq!(qualifier.attribute().as_str(), "slot");
}

#[test]
fn a_projector_reports_the_declarations_it_was_built_with() {
    let projector = Projector::new(
        whitelist(&[("identity", &["role"])]),
        precedence(&["directory"]),
    );
    assert_eq!(projector.whitelist().len(), 1);
    assert_eq!(
        projector.precedence().rank_of(&source("directory")),
        Some(0)
    );
    assert_eq!(projector, projector.clone());
}

#[test]
fn a_held_attribute_reports_what_the_principal_states() {
    let held = Held::new(qualifier("identity", "role"), Value::text("admin"));
    assert_eq!(held.qualifier().to_string(), "identity/role");
    assert_eq!(held.value(), &Value::text("admin"));
}

#[test]
fn every_refusal_carries_a_stable_code() {
    let cases: [(Refusal, &str); 9] = [
        (
            Refusal::MalformedName {
                kind: "group",
                found: "Role".to_owned(),
                problem: "it does not begin with a lowercase letter or a digit",
            },
            "malformed_name",
        ),
        (
            Refusal::MalformedSubject {
                found: " ".to_owned(),
                problem: "it holds whitespace, a control character or a non-ASCII byte",
            },
            "malformed_subject",
        ),
        (
            Refusal::EmptyClaim {
                source: "directory".to_owned(),
            },
            "empty_claim",
        ),
        (
            Refusal::InvalidWhitelist {
                detail: "nothing declared".to_owned(),
            },
            "invalid_whitelist",
        ),
        (
            Refusal::InvalidPrecedence {
                detail: "nothing ranked".to_owned(),
            },
            "invalid_precedence",
        ),
        (
            Refusal::UnrankedSource {
                source: "agent".to_owned(),
            },
            "unranked_source",
        ),
        (
            Refusal::ConflictingValues {
                qualifier: qualifier("identity", "role"),
                source: "agent".to_owned(),
            },
            "conflicting_values",
        ),
        (
            Refusal::ContradictoryAttestation {
                qualifier: qualifier("identity", "role"),
            },
            "contradictory_attestation",
        ),
        (
            Refusal::AttestationFailed {
                problem: claim_projection::AttestationError::new("unreachable"),
            },
            "attestation_failed",
        ),
    ];
    for (refusal, code) in cases {
        assert_eq!(refusal.code(), code);
        assert!(
            !refusal.to_string().is_empty(),
            "{code} has a sentence as well as a code"
        );
    }
}
