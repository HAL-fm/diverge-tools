//! A criterion: the identifier and version that agree, the checks it declares, the action it names.
//!
//! contract s.1 (row 34): `@v<n>` and a declared `version` are two statements of one fact, and a
//! disagreement is a refusal rather than a resolution.

use canonical_json::Value;
use criterion_eval::{
    Check, Criterion, Error, Evaluation, Expectation, FailureAction, Observed, Receipt, Reference,
    Rules, Version,
};
use naming_profile::Profile;

const AT: &str = "2026-12-26T10:00:00Z";

fn rules() -> Rules {
    Rules::new(Profile::default_profile()).expect("the default profile declares the criterion role")
}

fn version(value: u32) -> Version {
    Version::of(value).expect("a version")
}

fn reference(value: u32) -> Reference {
    Reference::new("diverge:criterion:fairness", version(value))
}

fn code<T>(result: Result<T, Error>) -> &'static str {
    match result {
        Ok(_) => panic!("expected a refusal"),
        Err(error) => error.code(),
    }
}

fn checks() -> Vec<Check> {
    vec![
        Check::new("latency_ms", Expectation::AtMost(250)),
        Check::new("reviewer", Expectation::Present),
    ]
}

// contract s.1 (row 34): a criterion carries its checks and the action a failure takes, and the
// document it writes is the document it reads.
#[test]
fn a_criterion_declares_checks_and_a_failure_action() {
    let rules = rules();
    let criterion = Criterion::new(&rules, reference(2), Some(2), checks(), FailureAction::Deny)
        .expect("a criterion")
        .with_title("Fairness");

    assert_eq!(criterion.version(), version(2));
    assert_eq!(criterion.reference.token(), "diverge:criterion:fairness@v2");
    assert_eq!(criterion.failure.as_str(), "deny");
    assert_eq!(criterion.schema, "criterion-eval.criterion/v0");

    let value = criterion.to_value();
    let reloaded = Criterion::from_value(&value).expect("the document reads back");
    assert_eq!(reloaded, criterion);
    reloaded.validate(&rules).expect("and validates");
    assert_eq!(
        reloaded.digest().expect("a digest"),
        criterion.digest().expect("a digest")
    );
    assert!(!criterion.canonical_bytes().expect("bytes").is_empty());

    // The document says the version twice, and says the same thing twice.
    let text = canonical_json::canonical_string(&value).expect("canonical text");
    assert!(text.contains("\"id\":\"diverge:criterion:fairness@v2\""));
    assert!(text.contains("\"version\":2"));
    assert!(text.contains("\"failure\":\"deny\""));
}

// contract s.1 (row 34): the marker and the field are one fact stated twice. Reading whichever one a
// consumer prefers is how a judgement is attributed to the wrong revision.
#[test]
fn a_declared_version_that_disagrees_with_the_marker_is_refused() {
    let rules = rules();
    assert_eq!(
        code(Criterion::new(
            &rules,
            reference(2),
            Some(3),
            checks(),
            FailureAction::Deny
        )),
        "version_conflict"
    );

    // The same refusal from a document, at the gate rather than at the reader: from_value checks
    // shape, validate checks the two versions against each other.
    let text = r#"{
        "schema": "criterion-eval.criterion/v0",
        "id": "diverge:criterion:fairness@v3",
        "version": 2,
        "failure": "deny",
        "checks": [{"name": "reviewer", "expect": "present"}]
    }"#;
    let document = Criterion::parse(text).expect("the shape is readable");
    assert_eq!(document.version(), version(3));
    assert_eq!(code(document.validate(&rules)), "version_conflict");

    // And the marker is the answer when no field was declared at all.
    let undescribed =
        Criterion::parse(&text.replace("\"version\": 2,", "")).expect("the shape is readable");
    undescribed
        .validate(&rules)
        .expect("one statement of the version");
    assert_eq!(undescribed.declared_version, None);
}

// contract s.1: a criterion that checks nothing is satisfied by everything, including by a subject it
// never looked at.
#[test]
fn a_criterion_with_no_checks_is_refused() {
    let rules = rules();
    assert_eq!(
        code(Criterion::new(
            &rules,
            reference(1),
            None,
            Vec::new(),
            FailureAction::Flag
        )),
        "no_checks"
    );
}

// contract s.1: the name is the reading the check reads and the label its outcome carries; two of one
// name make the evaluation ambiguous about which applied.
#[test]
fn two_checks_with_one_name_are_refused() {
    let rules = rules();
    assert_eq!(
        code(Criterion::new(
            &rules,
            reference(1),
            None,
            vec![
                Check::new("latency_ms", Expectation::AtMost(250)),
                Check::new("latency_ms", Expectation::AtLeast(1)),
            ],
            FailureAction::Deny
        )),
        "duplicate_check"
    );
}

// contract s.2: an identifier the profile refuses is not a criterion, whatever the document calls it.
#[test]
fn an_identifier_the_profile_refuses_is_refused() {
    let rules = rules();
    for id in ["diverge:participant:ada", "fairness", "diverge:criterion:"] {
        let criterion = Criterion::new(
            &rules,
            Reference::new(id, version(1)),
            None,
            checks(),
            FailureAction::Deny,
        );
        assert_eq!(code(criterion), "invalid_criterion", "{id:?}");
    }
}

// contract s.2: the schema tag is data, and a record written against another deployment's tag is not
// this deployment's record.
#[test]
fn another_deployments_schema_is_refused() {
    let rules = rules();
    let mut criterion = Criterion::new(&rules, reference(1), None, checks(), FailureAction::Deny)
        .expect("a criterion");
    criterion.schema = "acme.standard/v0".to_owned();
    assert_eq!(code(criterion.validate(&rules)), "schema_violation");

    // A tag is <name>/v<digits>, so an empty one is a missing field and a shapeless one is not a tag.
    let mut criterion = Criterion::new(&rules, reference(1), None, checks(), FailureAction::Deny)
        .expect("a criterion");
    criterion.schema = " ".to_owned();
    assert_eq!(code(criterion.validate(&rules)), "missing_field");
}

// contract s.1: an unrecognised key would sit inside the bytes the digest covers, so dropping it
// silently would produce a criterion whose digest nobody can reproduce.
#[test]
fn a_document_that_is_not_the_shape_is_refused() {
    for text in [
        r#"[]"#,
        r#"{"schema": "criterion-eval.criterion/v0", "id": "diverge:criterion:f@v1",
             "failure": "deny", "checks": [{"name": "a", "expect": "present"}], "extra": 1}"#,
        r#"{"schema": "criterion-eval.criterion/v0", "id": "diverge:criterion:f@v1",
             "failure": "deny", "checks": {"name": "a"}}"#,
        r#"{"schema": "criterion-eval.criterion/v0", "id": "diverge:criterion:f@v1",
             "failure": "deny", "checks": [{"name": "a", "expect": "present", "why": "no"}]}"#,
        r#"{"schema": "criterion-eval.criterion/v0", "id": "diverge:criterion:f@v1",
             "failure": "deny", "checks": [{"name": "a", "expect": "present"}], "version": "2"}"#,
        r#"not json"#,
    ] {
        assert_eq!(code(Criterion::parse(text)), "schema_violation", "{text:?}");
    }
    assert_eq!(
        code(Criterion::parse(
            r#"{"schema": "criterion-eval.criterion/v0", "id": "diverge:criterion:f@v1",
                "failure": "deny"}"#
        )),
        "missing_field"
    );
}

// contract s.1: a check that was skipped still leaves the criterion reporting satisfied, so an
// expectation from outside the vocabulary is refused rather than dropped.
#[test]
fn an_expectation_this_crate_does_not_implement_is_refused() {
    for text in [
        r#""sometimes""#,
        r#"{"roughly": 5}"#,
        r#"{"equals": 1, "atMost": 2}"#,
        r#"{"oneOf": []}"#,
        r#"{}"#,
        r#"7"#,
    ] {
        let document = format!(
            r#"{{"schema": "criterion-eval.criterion/v0", "id": "diverge:criterion:f@v1",
                 "failure": "deny", "checks": [{{"name": "a", "expect": {text}}}]}}"#
        );
        assert_eq!(
            code(Criterion::parse(&document)),
            "unknown_expectation",
            "{text:?}"
        );
    }
    // An operator that exists but whose argument is the wrong type is a shape problem, not an unknown
    // one: it says atMost and hands over a word.
    assert_eq!(
        code(Criterion::parse(
            r#"{"schema": "criterion-eval.criterion/v0", "id": "diverge:criterion:f@v1",
                "failure": "deny", "checks": [{"name": "a", "expect": {"atMost": "soon"}}]}"#
        )),
        "schema_violation"
    );
}

// contract s.1 (row 34): the failure action is a declared value from a closed vocabulary, and the
// crate never performs one.
#[test]
fn a_failure_action_this_crate_does_not_implement_is_refused() {
    for text in ["block", "Deny", ""] {
        assert_eq!(
            code(FailureAction::parse(text)),
            "unknown_failure_action",
            "{text:?}"
        );
    }
    for action in FailureAction::ALL {
        assert_eq!(
            FailureAction::parse(action.as_str()).expect("a known action"),
            action
        );
    }
    assert_eq!(FailureAction::ALL.len(), 3);
}

// contract s.3: canonical bytes exclude the float rather than approximating its text, so a criterion
// that carries one cannot be cited by digest and is refused at birth.
#[test]
fn a_float_in_a_criterion_cannot_be_cited() {
    let rules = rules();
    let criterion = Criterion::parse(
        r#"{"schema": "criterion-eval.criterion/v0", "id": "diverge:criterion:f@v1",
            "failure": "deny", "checks": [{"name": "a", "expect": {"equals": 0.5}}]}"#,
    )
    .expect("the shape is readable");
    assert_eq!(code(criterion.validate(&rules)), "malformed_value");
}

// contract s.1: a check with no name reads nothing and its outcome has no label.
#[test]
fn an_empty_check_name_is_refused() {
    let rules = rules();
    assert_eq!(
        code(Criterion::new(
            &rules,
            reference(1),
            None,
            vec![Check::new(" ", Expectation::Present)],
            FailureAction::Deny
        )),
        "missing_field"
    );
    assert_eq!(
        code(Criterion::new(
            &rules,
            Reference::new("", version(1)),
            None,
            checks(),
            FailureAction::Deny
        )),
        "missing_field"
    );
}

// An instant arrives from the caller; nothing here reads a clock, which is what lets these tests run
// under qemu with no network.
#[test]
fn a_criterion_owns_no_clock() {
    let rules = rules();
    let criterion = Criterion::new(
        &rules,
        reference(1),
        None,
        vec![Check::new("latency_ms", Expectation::AtMost(250))],
        FailureAction::Escalate,
    )
    .expect("a criterion");

    let missing = Evaluation::evaluate(&rules, &criterion, &Observed::new());
    assert_eq!(code(missing), "missing_observation");

    let readings = Observed::new().with("latency_ms", Value::Integer(10));
    let evaluation = Evaluation::evaluate(&rules, &criterion, &readings).expect("a reading");
    let receipt = Receipt::issue(&evaluation, AT, "diverge:participant:ada")
        .expect("a receipt names the instant it was issued at");
    assert_eq!(receipt.evaluated_at, AT);
    assert_eq!(receipt.verdict, criterion_eval::Verdict::Satisfied);
}
