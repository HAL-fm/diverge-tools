//! The defects each gotcha names, resolved, plus the determinism the resolution promises.
//!
//! Each test names the gotcha it holds the crate to. The reference's answers were measured; these
//! assert what this crate does instead, and why, at the seam where it is observable.

mod support;

use policy_index_resolve::{Finding, PolicyDocument, Refusal, Value, build};
use support::{doc, shipped, text};

fn duplex() -> Vec<PolicyDocument> {
    vec![
        doc("aa.yaml", vec![("tenant_id", text("alpha"))]),
        doc("zz.yaml", vec![("tenant_id", text("beta"))]),
    ]
}

fn permutations() -> [[usize; 3]; 6] {
    [
        [0, 1, 2],
        [0, 2, 1],
        [1, 0, 2],
        [1, 2, 0],
        [2, 0, 1],
        [2, 1, 0],
    ]
}

// Gotcha 1: the index was cached process-wide and not keyed by the directory, so a second build
// over different documents returned the first answer until it was forced. This crate keeps no
// cache: every build is a function of the documents it is handed.
#[test]
fn build_is_a_function_of_its_inputs_and_never_a_process_cache() {
    let first = vec![doc("alpha.yaml", vec![("tenant_id", text("alpha"))])];
    let second = vec![doc("beta.yaml", vec![("tenant_id", text("beta"))])];

    let one = build(&first, "alpha").expect("one policy");
    assert_eq!(one.ids(), ["alpha"]);

    let two = build(&second, "gamma").expect("one policy");
    assert_eq!(two.ids(), ["beta"]);
    let refusal = two
        .resolve("alpha")
        .expect_err("alpha is not in this index");
    assert_eq!(refusal.code(), "no_policy_and_no_fallback");

    let again = build(&first, "alpha").expect("one policy");
    assert_eq!(again.ids(), ["alpha"]);
    assert!(again.resolve("alpha").expect("declared").resolved());
}

// Gotcha 2: the fallback is silent in the returned document - it carries the fallback's own id -
// so the resolved flag and the requested id travel beside it.
#[test]
fn the_fallback_is_named_by_the_resolution_not_by_the_document() {
    let index = build(&shipped(), "gamma").expect("shipped policies");
    let resolution = index.load("nobody", false).expect("gamma is present");

    assert!(!resolution.resolved());
    assert_eq!(resolution.requested(), "nobody");
    assert_eq!(resolution.id(), "gamma");
    assert_eq!(
        resolution.document().root().get("tenant_id"),
        Some(&Value::text("gamma")),
        "the document alone cannot report that the request fell back"
    );
}

// Gotcha 3: a filename mismatch was only logged. It is a finding in the index result here, and the
// index is still usable.
#[test]
fn a_filename_mismatch_is_a_finding_not_a_log_line() {
    let index = build(&duplex(), "gamma").expect("two policies");
    assert_eq!(
        index.resolve("alpha").expect("declared").source(),
        "aa.yaml"
    );
    assert!(index.findings().contains(&Finding::FilenameMismatch {
        source: "aa.yaml".to_owned(),
        id: "alpha".to_owned(),
    }));
}

// Gotcha 4: a non-text id was accepted and keyed by its own type, so a text lookup never found it.
// It is refused, with the type named, and no index exists to be silently missed.
#[test]
fn a_non_text_id_is_refused_instead_of_keyed_by_its_type() {
    for (value, name) in [
        (Value::integer(7), "integer"),
        (Value::boolean(true), "boolean"),
    ] {
        let documents = vec![doc("a.yaml", vec![("tenant_id", value)])];
        let refusal = build(&documents, "gamma").expect_err("an id is text");
        match refusal {
            Refusal::IdNotText { source, found } => {
                assert_eq!(source, "a.yaml");
                assert_eq!(found, name);
            }
            other => panic!("expected id_not_text for {name}, got {other}"),
        }
    }
}

// Gotcha 5: a malformed document raised the wrong error (an attribute error for a list root, the
// parser's error for a multi-document file). Here it is a typed refusal naming the source.
#[test]
fn a_malformed_document_refusal_names_its_source() {
    let root = Value::sequence(vec![text("only"), text("entries")]);
    let refusal = build(&[PolicyDocument::new("broken.yaml", root)], "gamma")
        .expect_err("a list is not a policy");
    assert_eq!(refusal.code(), "document_not_mapping");
    assert!(
        refusal.to_string().contains("broken.yaml"),
        "the refusal names the source: {refusal}"
    );
    match refusal {
        Refusal::DocumentNotMapping { source } => assert_eq!(source, "broken.yaml"),
        other => panic!("expected document_not_mapping, got {other}"),
    }
}

// Gotcha 7: an empty policy was replaced by a literal default document. No default exists here: an
// empty document is refused at the index, and a document that declares only its id loads as
// itself.
#[test]
fn no_default_document_is_invented() {
    let empty = build(&[PolicyDocument::empty("a.yaml")], "gamma")
        .expect_err("an empty document declares no id");
    assert_eq!(empty.code(), "id_missing");

    let documents = vec![doc("alpha.yaml", vec![("tenant_id", text("alpha"))])];
    let index = build(&documents, "alpha").expect("one policy");
    let resolution = index.load("alpha", false).expect("declared");
    assert_eq!(
        resolution.document(),
        &documents[0],
        "the supplied document is returned unchanged, with no substituted fields"
    );
    assert_eq!(
        resolution
            .document()
            .root()
            .as_mapping()
            .map(|pairs| pairs.len()),
        Some(1)
    );
}

// Determinism: the order the documents arrive in changes neither the index, nor the resolution,
// nor the finding order.
#[test]
fn permuting_the_documents_changes_nothing() {
    let mut documents = duplex();
    documents.push(doc("gamma.yaml", vec![("tenant_id", text("gamma"))]));
    let mut reference: Option<(Vec<String>, Vec<Finding>)> = None;
    for order in permutations() {
        let input = order
            .iter()
            .map(|position| documents[*position].clone())
            .collect::<Vec<_>>();
        let index = build(&input, "gamma").expect("distinct ids");
        let shape = (
            index.ids().iter().map(|id| (*id).to_owned()).collect(),
            index.findings().to_vec(),
        );
        assert_eq!(
            index.resolve("alpha").expect("declared").source(),
            "aa.yaml"
        );
        assert_eq!(
            index.resolve("nobody").expect("fallback").source(),
            "gamma.yaml"
        );
        assert!(!index.resolve("nobody").expect("fallback").resolved());
        match &reference {
            None => reference = Some(shape),
            Some(expected) => assert_eq!(&shape, expected),
        }
    }
    let (ids, findings) = reference.expect("one order ran");
    assert_eq!(ids, ["alpha", "beta", "gamma"]);
    assert_eq!(
        findings.len(),
        2,
        "aa.yaml and zz.yaml do not match their ids"
    );
}

// Determinism: a duplicate names its two sources in sorted order under every arrival order.
#[test]
fn duplicate_sources_are_named_in_sorted_order_under_every_arrival_order() {
    let documents = [
        doc("z.yaml", vec![("tenant_id", text("d"))]),
        doc("m.yaml", vec![("tenant_id", text("d"))]),
        doc("a.yaml", vec![("tenant_id", text("d"))]),
    ];
    for order in permutations() {
        let input = order
            .iter()
            .map(|position| documents[*position].clone())
            .collect::<Vec<_>>();
        let refusal = build(&input, "gamma").expect_err("ambiguous");
        match refusal {
            Refusal::DuplicateId { first, second, .. } => {
                assert_eq!(first, "a.yaml");
                assert_eq!(second, "m.yaml");
            }
            other => panic!("expected duplicate_id, got {other}"),
        }
    }
}

// Determinism: findings from several sources are sorted by content, not by arrival.
#[test]
fn findings_are_sorted_by_content_not_arrival() {
    let documents = duplex();
    let forward = build(&documents, "gamma").expect("distinct ids");
    let backward =
        build(&[documents[1].clone(), documents[0].clone()], "gamma").expect("distinct ids");
    assert_eq!(forward.findings(), backward.findings());
    assert_eq!(
        forward.findings().to_vec(),
        vec![
            Finding::FilenameMismatch {
                source: "aa.yaml".to_owned(),
                id: "alpha".to_owned(),
            },
            Finding::FilenameMismatch {
                source: "zz.yaml".to_owned(),
                id: "beta".to_owned(),
            },
        ]
    );
}

// Strictness is a call argument, not process state: asking strictly once does not make the next
// call strict, and vice versa.
#[test]
fn strictness_is_per_call() {
    let index = build(&shipped(), "gamma").expect("shipped policies");
    assert_eq!(
        index
            .load("nobody", true)
            .expect_err("strict refuses")
            .code(),
        "strict_fallback"
    );
    assert!(!index.load("nobody", false).expect("fallback").resolved());
    assert!(index.load("alpha", true).expect("declared").resolved());
    assert!(!index.resolve("nobody").expect("fallback").resolved());
}
