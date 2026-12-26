//! The library: judging resolves the exact version a reference names, or refuses.
//!
//! contract s.1 (row 34): a receipt cites the revision that judged, so a version the library does not
//! hold is a refusal rather than a fall-back to a neighbouring one.

use canonical_json::Value;
use criterion_eval::{
    Check, Criterion, Error, Expectation, FailureAction, Library, Observed, Reference, Rules,
    Verdict, Version,
};
use naming_profile::Profile;

const AT: &str = "2026-12-26T10:00:00Z";
const EVALUATOR: &str = "diverge:participant:ada";

fn rules() -> Rules {
    Rules::new(Profile::default_profile()).expect("the default profile declares the criterion role")
}

fn code<T>(result: Result<T, Error>) -> &'static str {
    match result {
        Ok(_) => panic!("expected a refusal"),
        Err(error) => error.code(),
    }
}

fn criterion(version: u32, ceiling: i64) -> Criterion {
    Criterion::new(
        &rules(),
        Reference::new(
            "diverge:criterion:fairness",
            Version::of(version).expect("a version"),
        ),
        None,
        vec![Check::new("latency_ms", Expectation::AtMost(ceiling))],
        FailureAction::Deny,
    )
    .expect("a criterion")
}

fn readings(latency: i64) -> Observed {
    Observed::new().with("latency_ms", Value::Integer(latency))
}

fn library() -> Library {
    let mut library = Library::new(rules());
    library.publish(criterion(2, 250)).expect("a revision");
    library.publish(criterion(3, 200)).expect("a revision");
    library
}

// contract s.1 (row 34): judging resolves the version the reference names, and the receipt says so.
#[test]
fn judging_resolves_the_version_the_reference_names() {
    let library = library();
    assert_eq!(
        library.versions_of("diverge:criterion:fairness"),
        [
            Version::of(2).expect("a version"),
            Version::of(3).expect("a version")
        ]
    );
    assert!(library.holds(&Reference::new(
        "diverge:criterion:fairness",
        Version::of(2).expect("a version")
    )));

    // The same reading is satisfied under @v2 and violated under @v3, and each receipt names the
    // revision that judged rather than the latest one in the library.
    let second = library
        .judge(
            "diverge:criterion:fairness@v2",
            AT,
            EVALUATOR,
            &readings(220),
        )
        .expect("a judgement");
    assert_eq!(second.evaluation.verdict, Verdict::Satisfied);
    assert!(second.satisfied());
    assert_eq!(second.receipt.cites(), "diverge:criterion:fairness@v2");
    assert_eq!(second.receipt.version, Version::of(2).expect("a version"));
    assert_eq!(second.receipt().evaluator, EVALUATOR);

    let third = library
        .judge(
            "diverge:criterion:fairness@v3",
            AT,
            EVALUATOR,
            &readings(220),
        )
        .expect("a judgement");
    assert_eq!(third.evaluation.verdict, Verdict::Violated);
    assert_eq!(third.receipt.cites(), "diverge:criterion:fairness@v3");
    assert_eq!(third.receipt.action, Some(FailureAction::Deny));
    assert_ne!(
        second.receipt.criterion_digest,
        third.receipt.criterion_digest
    );
    assert!(third.to_string().contains("violated"));
}

// contract s.1: a version the library does not hold is a refusal, never "the latest".
#[test]
fn a_version_the_library_does_not_hold_is_refused() {
    let library = library();
    assert_eq!(
        code(library.judge("diverge:criterion:fairness@v9", AT, EVALUATOR, &readings(1))),
        "unknown_criterion"
    );
    assert_eq!(
        code(library.judge("diverge:criterion:honesty@v2", AT, EVALUATOR, &readings(1))),
        "unknown_criterion"
    );
    // And a token that is not a versioned criterion reference is refused before resolution.
    assert_eq!(
        code(library.judge("diverge:criterion:fairness", AT, EVALUATOR, &readings(1))),
        "invalid_criterion"
    );
    assert_eq!(
        code(library.judge("diverge:participant:ada@v2", AT, EVALUATOR, &readings(1))),
        "invalid_criterion"
    );
}

// contract s.1: loading a deployment's standards twice at start-up should not require asking whether
// it already did.
#[test]
fn publishing_the_same_revision_twice_is_a_no_op() {
    let mut library = Library::new(rules());
    library.publish(criterion(2, 250)).expect("a revision");
    library
        .publish(criterion(2, 250))
        .expect("the same bytes under the same version are the same revision");
    assert_eq!(library.versions_of("diverge:criterion:fairness").len(), 1);
}

// contract s.1 (row 34): a version that means two things makes every receipt that cites it ambiguous,
// so a second, different revision under one version is refused.
#[test]
fn publishing_different_bytes_under_one_version_is_refused() {
    let mut library = Library::new(rules());
    library.publish(criterion(2, 250)).expect("a revision");
    assert_eq!(
        code(library.publish(criterion(2, 900))),
        "revision_conflict"
    );
    // The first revision is still the one held.
    assert!(library.holds(&Reference::new(
        "diverge:criterion:fairness",
        Version::of(2).expect("a version")
    )));
    let judged = library
        .judge(
            "diverge:criterion:fairness@v2",
            AT,
            EVALUATOR,
            &readings(900),
        )
        .expect("a judgement");
    assert_eq!(judged.evaluation.verdict, Verdict::Violated);
}

// contract s.1: publishing is a gate, not a formality, so a criterion that does not validate never
// enters the library.
#[test]
fn a_criterion_that_does_not_validate_is_not_published() {
    let mut library = Library::new(rules());
    let mut broken = criterion(2, 250);
    broken.declared_version = Some(3);
    assert_eq!(code(library.publish(broken)), "version_conflict");
    assert!(library.versions_of("diverge:criterion:fairness").is_empty());

    let empty = Criterion::new(
        &rules(),
        Reference::new(
            "diverge:criterion:fairness",
            Version::of(1).expect("a version"),
        ),
        None,
        Vec::new(),
        FailureAction::Flag,
    );
    assert_eq!(code(empty), "no_checks");
}
