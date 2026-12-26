//! Evaluation: every declared check decided from one reading, and the same answer every time.
//!
//! contract s.3: anything hashed goes through the canonical form, so two runs over one criterion and
//! one set of readings produce one digest.

use canonical_json::Value;
use criterion_eval::{
    Check, Criterion, Error, Evaluation, Expectation, FailureAction, Observations, Observed,
    Reference, Rules, Verdict, Version,
};
use naming_profile::Profile;

fn rules() -> Rules {
    Rules::new(Profile::default_profile()).expect("the default profile declares the criterion role")
}

fn code<T>(result: Result<T, Error>) -> &'static str {
    match result {
        Ok(_) => panic!("expected a refusal"),
        Err(error) => error.code(),
    }
}

fn criterion(checks: Vec<Check>, failure: FailureAction) -> Criterion {
    Criterion::new(
        &rules(),
        Reference::new(
            "diverge:criterion:fairness",
            Version::of(2).expect("a version"),
        ),
        Some(2),
        checks,
        failure,
    )
    .expect("a criterion")
}

fn readings(pairs: Vec<(&str, Value)>) -> Observed {
    pairs
        .into_iter()
        .fold(Observed::new(), |observed, (name, value)| {
            observed.with(name, value)
        })
}

// contract s.1 (row 34): the vocabulary of checks is closed and every one of them is decided from a
// single reading.
#[test]
fn every_expectation_is_decided_from_one_reading() {
    let rules = rules();
    let cases: Vec<(Expectation, Value, bool)> = vec![
        (Expectation::Present, Value::Text("ada".to_owned()), true),
        (Expectation::Present, Value::Null, false),
        (Expectation::Absent, Value::Null, true),
        (Expectation::Absent, Value::Text("ada".to_owned()), false),
        (
            Expectation::Equals(Value::Text("calm".to_owned())),
            Value::Text("calm".to_owned()),
            true,
        ),
        (
            Expectation::Equals(Value::Text("calm".to_owned())),
            Value::Text("loud".to_owned()),
            false,
        ),
        (
            Expectation::OneOf(vec![
                Value::Text("calm".to_owned()),
                Value::Text("measured".to_owned()),
            ]),
            Value::Text("measured".to_owned()),
            true,
        ),
        (
            Expectation::OneOf(vec![Value::Text("calm".to_owned())]),
            Value::Text("loud".to_owned()),
            false,
        ),
        (Expectation::AtLeast(10), Value::Integer(10), true),
        (Expectation::AtLeast(10), Value::Integer(9), false),
        (Expectation::AtMost(250), Value::Integer(251), false),
        (Expectation::AtMost(250), Value::UInteger(250), true),
    ];
    for (expect, reading, satisfied) in cases {
        let criterion = criterion(
            vec![Check::new("reading", expect.clone())],
            FailureAction::Deny,
        );
        let evaluation = Evaluation::evaluate(
            &rules,
            &criterion,
            &readings(vec![("reading", reading.clone())]),
        )
        .unwrap_or_else(|error| panic!("{expect:?} over {reading:?}: {error}"));
        assert_eq!(
            evaluation.checks[0].satisfied, satisfied,
            "{expect:?} over {reading:?}"
        );
        assert_eq!(
            evaluation.verdict,
            if satisfied {
                Verdict::Satisfied
            } else {
                Verdict::Violated
            }
        );
        assert_eq!(evaluation.checks[0].observed, reading);
    }
}

// contract s.1: a bound is satisfied by a reading, never by a word that looks like one.
#[test]
fn a_reading_that_is_not_a_whole_number_does_not_satisfy_a_bound() {
    let rules = rules();
    let criterion = criterion(
        vec![Check::new("latency_ms", Expectation::AtMost(250))],
        FailureAction::Flag,
    );
    let evaluation = Evaluation::evaluate(
        &rules,
        &criterion,
        &readings(vec![("latency_ms", Value::Text("250".to_owned()))]),
    )
    .expect("a reading that is not a number is still a reading");
    assert_eq!(evaluation.verdict, Verdict::Violated);
    assert_eq!(evaluation.action, Some(FailureAction::Flag));
    assert_eq!(evaluation.checks[0].observed, Value::Text("250".to_owned()));
}

// contract s.1 (row 34): presence is answerable by absence; a comparison is not answerable at all, and
// guessing would be a verdict with nothing behind it.
#[test]
fn a_check_that_compares_a_value_the_readings_do_not_carry_is_refused() {
    let rules = rules();
    let criterion = criterion(
        vec![
            Check::new("reviewer", Expectation::Present),
            Check::new("latency_ms", Expectation::AtMost(250)),
        ],
        FailureAction::Deny,
    );

    // The presence check is decided - unsatisfied - and then the value check cannot be decided.
    assert_eq!(
        code(Evaluation::evaluate(&rules, &criterion, &Observed::new())),
        "missing_observation"
    );

    // And without the presence check, an empty set of readings still fails closed on the comparison.
    let mut only_value = criterion.clone();
    only_value.checks.remove(0);
    assert_eq!(
        code(Evaluation::evaluate(&rules, &only_value, &Observed::new())),
        "missing_observation"
    );
}

// contract s.1: the one expectation an absent attribute can satisfy, so "this must not be set" is
// expressible at all.
#[test]
fn absence_is_a_reading_for_the_expectation_that_asks_about_absence() {
    let rules = rules();
    let criterion = criterion(
        vec![Check::new("waiver", Expectation::Absent)],
        FailureAction::Deny,
    );
    let evaluation = Evaluation::evaluate(&rules, &criterion, &Observed::new())
        .expect("absence answers absence");
    assert_eq!(evaluation.verdict, Verdict::Satisfied);
    assert_eq!(evaluation.action, None);
    assert_eq!(evaluation.checks[0].observed, Value::Null);
}

// contract s.1 (row 34): the action is present on a failure and absent on a pass, so there is no third
// state a consumer has to guess at.
#[test]
fn a_violated_criterion_carries_its_declared_action_and_a_satisfied_one_carries_none() {
    let rules = rules();
    let criterion = criterion(
        vec![Check::new("latency_ms", Expectation::AtMost(250))],
        FailureAction::Escalate,
    );
    let slow = Evaluation::evaluate(
        &rules,
        &criterion,
        &readings(vec![("latency_ms", Value::Integer(900))]),
    )
    .expect("a reading");
    assert_eq!(slow.verdict, Verdict::Violated);
    assert_eq!(slow.action, Some(FailureAction::Escalate));
    assert!(!slow.satisfied());
    assert_eq!(slow.violations().len(), 1);

    let fast = Evaluation::evaluate(
        &rules,
        &criterion,
        &readings(vec![("latency_ms", Value::Integer(12))]),
    )
    .expect("a reading");
    assert_eq!(fast.verdict, Verdict::Satisfied);
    assert_eq!(fast.action, None);
    assert!(fast.satisfied());
    assert!(fast.violations().is_empty());
}

// contract s.3: same inputs, same bytes, same digest, whatever order the readings were assembled in.
#[test]
fn the_same_inputs_produce_the_same_bytes() {
    let rules = rules();
    let criterion = criterion(
        vec![
            Check::new("latency_ms", Expectation::AtMost(250)),
            Check::new("reviewer", Expectation::Present),
            Check::new(
                "mode",
                Expectation::OneOf(vec![Value::Text("calm".to_owned())]),
            ),
        ],
        FailureAction::Deny,
    );
    let first = Evaluation::evaluate(
        &rules,
        &criterion,
        &readings(vec![
            ("latency_ms", Value::Integer(10)),
            ("reviewer", Value::Text("ada".to_owned())),
            ("mode", Value::Text("calm".to_owned())),
        ]),
    )
    .expect("an evaluation");
    let second = Evaluation::evaluate(
        &rules,
        &criterion,
        &readings(vec![
            ("mode", Value::Text("calm".to_owned())),
            ("reviewer", Value::Text("ada".to_owned())),
            ("latency_ms", Value::Integer(10)),
        ]),
    )
    .expect("an evaluation");

    assert_eq!(first, second);
    assert_eq!(
        first.canonical_bytes().expect("bytes"),
        second.canonical_bytes().expect("bytes")
    );
    assert_eq!(
        first.sha256().expect("a digest"),
        second.sha256().expect("a digest")
    );
    // The outcomes follow the criterion's check order, not the readings' order.
    let names: Vec<&str> = first.checks.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, ["latency_ms", "reviewer", "mode"]);
}

// contract s.3: a float cannot be canonicalised, so an evaluation that read one cannot be cited and is
// refused rather than rounded on the way into a receipt.
#[test]
fn a_float_reading_cannot_be_cited() {
    let rules = rules();
    let criterion = criterion(
        vec![Check::new("latency_ms", Expectation::AtMost(250))],
        FailureAction::Deny,
    );
    assert_eq!(
        code(Evaluation::evaluate(
            &rules,
            &criterion,
            &readings(vec![("latency_ms", Value::Float(12.5))]),
        )),
        "malformed_value"
    );
}

// contract s.1: an evaluation is a record of judging a criterion, so a criterion that never passed the
// gate cannot be judged.
#[test]
fn a_criterion_that_does_not_validate_cannot_be_judged() {
    let rules = rules();
    let mut criterion = criterion(
        vec![Check::new("latency_ms", Expectation::AtMost(250))],
        FailureAction::Deny,
    );
    criterion.declared_version = Some(3);
    assert_eq!(
        code(Evaluation::evaluate(
            &rules,
            &criterion,
            &readings(vec![("latency_ms", Value::Integer(1))])
        )),
        "version_conflict"
    );
}

// contract s.1: the readings arrive behind a seam, so evaluation reads nothing on its own.
#[test]
fn readings_arrive_behind_the_seam() {
    static ONE: Value = Value::Integer(1);
    struct Fixed;
    impl Observations for Fixed {
        fn get(&self, name: &str) -> Option<&Value> {
            match name {
                "latency_ms" => Some(&ONE),
                _ => None,
            }
        }
    }
    let rules = rules();
    let criterion = criterion(
        vec![Check::new("latency_ms", Expectation::AtMost(250))],
        FailureAction::Deny,
    );
    let evaluation = Evaluation::evaluate(&rules, &criterion, &Fixed).expect("an evaluation");
    assert!(evaluation.satisfied());

    let document = Value::object([("a", Value::Integer(1))]);
    assert_eq!(
        Observed::from_value(&document).expect("an object").get("a"),
        Some(&Value::Integer(1))
    );
    assert!(Observed::new().is_empty());
    assert_eq!(Observed::new().with("a", Value::Integer(1)).names(), ["a"]);
    // Readings are named, not positional: a list is not a set of readings.
    assert_eq!(
        code(Observed::from_value(&Value::Array(Vec::new()))),
        "schema_violation"
    );
}
