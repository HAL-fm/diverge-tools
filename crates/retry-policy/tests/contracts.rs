//! The contract the crate holds whatever the input is: every delay is finite and capped, the same
//! inputs give the same answer, and every refusal has its own stable code.
//!
//! These are not the reference's vectors; they are the invariants a caller is entitled to rely on
//! after the port, swept over the whole space of values the crate accepts.

mod support;

use retry_policy::{
    Attempt, Decision, ErrorKind, JitterSample, Method, OperationClass, Refusal, RetryPolicy,
    StopReason, parse_retry_after,
};
use support::{full, policy, status_attempt};

/// The answer for one attempt under full jitter, as a value two runs can be compared by.
fn answer(
    policy: &RetryPolicy,
    attempt: &Attempt<'_>,
    sample: JitterSample,
) -> (bool, Option<f64>) {
    let decision = policy
        .decide(attempt, None, sample)
        .expect("the fixtures use a 1-based attempt number");
    (
        decision.is_retry(),
        decision.after().map(|delay| delay.as_secs_f64()),
    )
}

#[test]
fn no_delay_is_non_finite_or_above_the_cap() {
    let bases = [0.0, 0.5, 1.0, 1e-300, f64::MIN_POSITIVE];
    let caps = [0.0, 5.0, 30.0, f64::MAX];
    let attempts = [1, 2, 3, 6, 64, 1024, 1025, 5000, u32::MAX];
    let samples = [0.0, 0.25, 0.5, 1.0];
    let headers = [
        None,
        parse_retry_after(Some("0")),
        parse_retry_after(Some("7")),
        parse_retry_after(Some("86400")),
        parse_retry_after(Some(&"9".repeat(400))),
    ];

    for base in bases {
        for cap in caps {
            let p = RetryPolicy::new(base, cap, 4).expect("finite and not negative");
            for attempt in attempts {
                for sample in samples {
                    let jitter = JitterSample::new(sample).expect("in range");
                    for header in headers {
                        let delay = p
                            .delay_for(attempt, header, jitter)
                            .expect("1-based attempts")
                            .as_secs_f64();
                        assert!(
                            delay.is_finite(),
                            "base {base}, cap {cap}, attempt {attempt}, sample {sample}"
                        );
                        assert!(
                            (0.0..=cap).contains(&delay),
                            "base {base}, cap {cap}, attempt {attempt}, sample {sample}: {delay}"
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn the_decision_and_the_delay_agree() {
    let p = RetryPolicy::new(1.0, 30.0, 4).expect("a valid policy");
    for attempt in 1..=5 {
        for status in [200, 400, 409, 429, 500, 503] {
            let a = status_attempt(attempt, status);
            let jitter = JitterSample::new(0.5).expect("in range");
            let decision = p.decide(&a, None, jitter).expect("1-based attempt");
            match decision {
                Decision::Retry { after } => assert_eq!(
                    Some(after),
                    p.delay_for(attempt, None, jitter).ok(),
                    "a retry decision carries the delay the policy computes"
                ),
                Decision::Stop { .. } => {
                    assert_eq!(decision.after(), None);
                    assert!(!decision.is_retry());
                }
            }
        }
    }
}

#[test]
fn the_same_inputs_give_the_same_answer_in_any_order() {
    let p = RetryPolicy::new(1.0, 30.0, 4).expect("a valid policy");
    let cases = [(1, 200), (1, 429), (2, 503), (3, 503), (4, 503), (1, 404)];
    let sample = JitterSample::new(0.25).expect("in range");

    let forward: Vec<(bool, Option<f64>)> = cases
        .iter()
        .map(|&(number, status)| answer(&p, &status_attempt(number, status), sample))
        .collect();
    let backward: Vec<(bool, Option<f64>)> = cases
        .iter()
        .rev()
        .map(|&(number, status)| answer(&p, &status_attempt(number, status), sample))
        .rev()
        .collect();

    assert_eq!(forward, backward);
    assert_eq!(
        forward,
        cases
            .iter()
            .map(|&(number, status)| answer(&p, &status_attempt(number, status), sample))
            .collect::<Vec<_>>()
    );
}

#[test]
fn the_reason_order_is_budget_then_transience_then_idempotency() {
    let p = RetryPolicy::new(1.0, 30.0, 4).expect("a valid policy");
    let post = |number: u32, status: u16| {
        Attempt::new(number, Method::new("POST"))
            .expect("1-based")
            .with_status(status)
    };

    // Out of budget, not transient, and not repeatable: the budget is reported.
    assert_eq!(
        p.decide(&post(4, 400), None, full())
            .expect("attempt 4 is valid"),
        Decision::Stop {
            reason: StopReason::AttemptsExhausted
        }
    );
    // In budget, not transient, and not repeatable: transience is reported.
    assert_eq!(
        p.decide(&post(1, 400), None, full())
            .expect("attempt 1 is valid"),
        Decision::Stop {
            reason: StopReason::NotTransient
        }
    );
    // In budget, transient, and not repeatable: the method is reported.
    assert_eq!(
        p.decide(&post(1, 503), None, full())
            .expect("attempt 1 is valid"),
        Decision::Stop {
            reason: StopReason::NotIdempotent
        }
    );
    // And an idempotent method with a transient outcome is repeated.
    assert!(
        p.decide(&post(1, 503).declared_idempotent(), None, full())
            .expect("attempt 1 is valid")
            .is_retry()
    );
}

#[test]
fn every_refusal_has_its_own_lowercase_code() {
    let refusals = [
        Refusal::BaseDelayNotFinite,
        Refusal::BaseDelayNegative,
        Refusal::MaxDelayNotFinite,
        Refusal::MaxDelayNegative,
        Refusal::MaxAttemptsBelowOne,
        Refusal::AttemptNotOneBased { attempt: 0 },
        Refusal::JitterSampleNotFinite,
        Refusal::JitterSampleBelowZero,
        Refusal::JitterSampleAboveOne,
        Refusal::UnknownClass {
            name: String::from("enormous"),
        },
    ];
    let mut codes: Vec<&str> = refusals.iter().map(Refusal::code).collect();
    for code in &codes {
        assert!(!code.is_empty());
        assert!(
            code.chars()
                .all(|c| c.is_ascii_lowercase() || c == '_' || c.is_ascii_digit()),
            "{code} is not a lowercase code"
        );
    }
    codes.sort_unstable();
    let distinct = codes.len();
    codes.dedup();
    assert_eq!(codes.len(), distinct, "two refusals share a code");
    assert_eq!(distinct, refusals.len());
}

#[test]
fn the_class_table_is_positive_and_ordered() {
    let classes = [
        OperationClass::Metadata,
        OperationClass::Create,
        OperationClass::Provision,
        OperationClass::Teardown,
    ];
    for class in classes {
        assert!(class.max_attempts() >= 1, "{}", class.name());
        assert!(class.timeout().as_secs() > 0, "{}", class.name());
        assert_eq!(OperationClass::from_name(class.name()), Ok(class));
        assert_eq!(class.policy().max_attempts(), class.max_attempts());
        assert_eq!(
            class.policy().base_delay().as_secs_f64(),
            RetryPolicy::default().base_delay().as_secs_f64()
        );
    }
    assert!(
        OperationClass::Provision.timeout().as_secs() > OperationClass::Create.timeout().as_secs()
    );
    assert!(OperationClass::Teardown.max_attempts() < OperationClass::Metadata.max_attempts());
}

#[test]
fn an_outcome_is_judged_without_any_policy_state() {
    // The same attempt through two independently built policies that happen to be equal answers the
    // same way, which is what makes a replay reproducible.
    let first = RetryPolicy::new(0.5, 30.0, 4).expect("a valid policy");
    let second = RetryPolicy::default();
    assert_eq!(first, second);

    let a = status_attempt(2, 502).with_error(ErrorKind::ReadTimeout);
    let sample = JitterSample::new(0.75).expect("in range");
    assert_eq!(
        first.decide(&a, None, sample).ok(),
        second.decide(&a, None, sample).ok()
    );
    assert_eq!(policy(), second);
}
