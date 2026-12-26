//! The receipt: the citation that says which revision of the standard judged.
//!
//! contract s.3: a receipt is hashed, so it is hashed through the canonical form, and the digest it
//! carries is one a second implementation can recompute.

use canonical_json::Value;
use criterion_eval::{
    Check, Criterion, Error, Evaluation, Expectation, FailureAction, Observed, Receipt, Reference,
    Rules, Verdict, Version,
};
use naming_profile::Profile;

const AT: &str = "2026-12-26T10:00:00Z";

fn rules() -> Rules {
    Rules::new(Profile::default_profile()).expect("the default profile declares the criterion role")
}

fn code<T>(result: Result<T, Error>) -> &'static str {
    match result {
        Ok(_) => panic!("expected a refusal"),
        Err(error) => error.code(),
    }
}

fn criterion(version: u32) -> Criterion {
    Criterion::new(
        &rules(),
        Reference::new(
            "diverge:criterion:fairness",
            Version::of(version).expect("a version"),
        ),
        None,
        vec![Check::new("latency_ms", Expectation::AtMost(250))],
        FailureAction::Deny,
    )
    .expect("a criterion")
}

fn evaluate(version: u32, latency: i64) -> Evaluation {
    let rules = rules();
    Evaluation::evaluate(
        &rules,
        &criterion(version),
        &Observed::new().with("latency_ms", Value::Integer(latency)),
    )
    .expect("an evaluation")
}

// contract s.1 (row 34): the receipt names the criterion and the exact version it judged against, so an
// after-the-fact reader can tell which revision was applied.
#[test]
fn a_receipt_cites_the_exact_criterion_version() {
    let second = evaluate(2, 10);
    let receipt = Receipt::issue(&second, AT, "diverge:participant:ada").expect("a receipt");
    assert_eq!(receipt.cites(), "diverge:criterion:fairness@v2");
    assert_eq!(receipt.criterion, "diverge:criterion:fairness");
    assert_eq!(receipt.version, Version::of(2).expect("a version"));
    assert_eq!(receipt.verdict, Verdict::Satisfied);
    assert_eq!(receipt.action, None);
    assert_eq!(receipt.evaluated_at, AT);
    assert_eq!(
        receipt.criterion_digest,
        criterion(2).digest().expect("a digest")
    );
    assert_eq!(
        receipt.evaluation_digest,
        second.sha256().expect("a digest")
    );
    assert!(receipt.judged_against(&criterion(2)));
    assert!(
        receipt
            .to_string()
            .contains("diverge:criterion:fairness@v2")
    );

    // Two revisions of one id produce two receipts that name two versions.
    let third = Receipt::issue(&evaluate(3, 10), AT, "diverge:participant:ada").expect("a receipt");
    assert_eq!(third.cites(), "diverge:criterion:fairness@v3");
    assert_ne!(third.cites(), receipt.cites());
    assert_ne!(third.version, receipt.version);
    assert_ne!(third.criterion_digest, receipt.criterion_digest);
    assert!(!third.judged_against(&criterion(2)));
    assert!(third.judged_against(&criterion(3)));
}

// contract s.1: a receipt whose instant is not an instant is not a record of when anything happened.
#[test]
fn a_receipt_refuses_an_instant_that_is_not_an_instant() {
    let evaluation = evaluate(2, 10);
    for bad in [
        "",
        "yesterday",
        "2026-12-26",
        "2026-12-26 10:00:00Z",
        "2026-13-26T10:00:00Z",
        "2026-02-30T10:00:00Z",
        "2026-12-26T25:00:00Z",
        "2026-12-26T10:61:00Z",
        "2026-12-26T10:00:00",
        "2026-12-26T10:00:00+25:00",
        "2026-12-26T10:00:00Z trailing",
    ] {
        assert_eq!(
            code(Receipt::issue(&evaluation, bad, "diverge:participant:ada")),
            "invalid_timestamp",
            "{bad:?}"
        );
    }
    for good in [
        "2024-02-29T23:59:59Z",
        "2026-12-26T10:00:00.123456Z",
        "2026-12-26T10:00:00+02:00",
        "2026-12-26T10:00:00-05:00",
    ] {
        Receipt::issue(&evaluation, good, "diverge:participant:ada")
            .unwrap_or_else(|error| panic!("{good:?}: {error}"));
    }
}

// contract s.1: a receipt that does not say who judged is a receipt nobody can ask.
#[test]
fn a_receipt_refuses_an_evaluator_that_is_not_named() {
    let evaluation = evaluate(2, 10);
    for bad in ["", " ", "\t"] {
        assert_eq!(
            code(Receipt::issue(&evaluation, AT, bad)),
            "missing_field",
            "{bad:?}"
        );
    }
}

// contract s.3: a stored receipt can be read back and re-hashed, so trusting it is a choice rather
// than a requirement.
#[test]
fn a_receipt_round_trips_and_hashes() {
    let evaluation = evaluate(2, 900);
    let receipt = Receipt::issue(&evaluation, AT, "diverge:participant:ada").expect("a receipt");
    assert_eq!(receipt.verdict, Verdict::Violated);
    assert_eq!(receipt.action, Some(FailureAction::Deny));

    let value = receipt.to_value();
    let reloaded = Receipt::from_value(&value).expect("the document reads back");
    assert_eq!(reloaded, receipt);
    assert_eq!(
        reloaded.canonical_bytes().expect("bytes"),
        receipt.canonical_bytes().expect("bytes")
    );
    assert_eq!(
        reloaded.sha256().expect("a digest"),
        receipt.sha256().expect("a digest")
    );

    for text in [
        r#"[]"#,
        r#"{"criterion": "diverge:criterion:f", "version": 1, "verdict": "maybe",
             "criterion_digest": "a", "evaluation_digest": "b", "evaluated_at": "2026-12-26T10:00:00Z",
             "evaluator": "ada"}"#,
        r#"{"criterion": "diverge:criterion:f", "version": 1, "verdict": "satisfied",
             "criterion_digest": "a", "evaluation_digest": "b", "evaluated_at": "2026-12-26T10:00:00Z",
             "evaluator": "ada", "note": "no"}"#,
    ] {
        assert_eq!(
            code(Receipt::from_value(
                &canonical_json::from_json(text).expect("json")
            )),
            "schema_violation",
            "{text:?}"
        );
    }
    assert_eq!(
        code(Receipt::from_value(
            &canonical_json::from_json(r#"{"criterion": "diverge:criterion:f"}"#).expect("json")
        )),
        "missing_field"
    );
}
