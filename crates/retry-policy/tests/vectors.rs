//! The reference's measured answers: what is retried, what is not, and how long the wait is.
//!
//! Every case here reproduces a vector measured against the reference implementation, and each test
//! names the reference test it comes from and what it covers. Cases where this crate deliberately
//! answers differently live in `gotchas.rs`, with the reason beside them; the crate's answer for
//! those is pinned there so a later change has to argue with a test.

mod support;

use retry_policy::{
    Decision, ErrorKind, JitterSample, Method, OperationClass, Refusal, RetryPolicy, StopReason,
    is_retryable_status,
};
use support::{attempt, delay_at, error_attempt, full, policy, status_attempt};

// --- what is retried ---------------------------------------------------------------------------

// ported: tests/test_retry.py::test_transient_statuses_are_retried
// covers: a 429 and the four transient server errors are repeated for an idempotent method.
#[test]
fn transient_statuses_are_retried() {
    let p = policy();
    for status in [429, 500, 502, 503, 504] {
        assert!(is_retryable_status(status), "{status} must be retryable");
        assert!(
            p.should_retry(&status_attempt(1, status)),
            "{status} must be repeated"
        );
    }
}

// ported: tests/test_retry.py::test_network_errors_are_retried
// covers: the client's timeout family, its network error family and a remote protocol error, each
// with no status at all, are repeated for an idempotent method.
#[test]
fn network_error_families_are_retried() {
    let p = policy();
    let transient = [
        ErrorKind::ConnectTimeout,
        ErrorKind::ReadTimeout,
        ErrorKind::WriteTimeout,
        ErrorKind::PoolTimeout,
        ErrorKind::Connect,
        ErrorKind::Read,
        ErrorKind::Write,
        ErrorKind::Close,
        ErrorKind::RemoteProtocol,
    ];
    for kind in transient {
        assert!(kind.is_transient(), "{kind:?} must be transient");
        assert!(
            p.should_retry(&error_attempt(1, kind)),
            "{kind:?} must be repeated"
        );
    }
}

// ported: tests/test_retry.py::test_client_errors_are_not_retried
// ported: tests/test_retry.py::test_conflict_is_not_retried
// covers: 4xx verdicts, 409 and 422, an unremarkable 200 and a 302 redirect are not repeated, and
// the reason is that the outcome is not transient.
#[test]
fn verdict_statuses_are_not_retried() {
    let p = policy();
    for status in [501, 505, 408, 425, 400, 401, 403, 404, 409, 422, 200, 302] {
        assert!(
            !is_retryable_status(status),
            "{status} must not be retryable"
        );
        let a = status_attempt(1, status);
        assert!(!p.should_retry(&a), "{status} must not be repeated");
        assert_eq!(
            p.decide(&a, None, full()).expect("attempt 1 is valid"),
            Decision::Stop {
                reason: StopReason::NotTransient
            }
        );
    }
}

// ported: tests/test_retry.py::test_transient_statuses_are_retried (the error half of the rule)
// covers: the families the reference did not repeat, including a language-level timeout and a
// language-level connection error, which arrive here as `Other`.
#[test]
fn verdict_error_families_are_not_retried() {
    let p = policy();
    let verdicts = [
        ErrorKind::LocalProtocol,
        ErrorKind::UnsupportedProtocol,
        ErrorKind::TooManyRedirects,
        ErrorKind::Decoding,
        ErrorKind::Proxy,
        ErrorKind::Other,
    ];
    for kind in verdicts {
        assert!(!kind.is_transient(), "{kind:?} must not be transient");
        assert!(
            !p.should_retry(&error_attempt(1, kind)),
            "{kind:?} must not be repeated"
        );
    }
}

// ported: tests/test_retry.py::test_network_errors_are_retried (status and error together)
// covers: the two signals are independent, so a verdict status beside a transient error is
// repeated, a transient status beside a verdict error is repeated, and two verdicts are not.
#[test]
fn a_status_and_an_error_qualify_independently() {
    let p = policy();

    let refused_but_connected = status_attempt(1, 404).with_error(ErrorKind::Connect);
    assert!(
        p.should_retry(&refused_but_connected),
        "the connect error alone qualifies"
    );

    let unwell_but_undecodable = status_attempt(1, 503).with_error(ErrorKind::Decoding);
    assert!(
        p.should_retry(&unwell_but_undecodable),
        "the status alone qualifies"
    );

    let two_verdicts = status_attempt(1, 404).with_error(ErrorKind::Decoding);
    assert!(!p.should_retry(&two_verdicts), "neither signal qualifies");
}

// --- which methods -----------------------------------------------------------------------------

// ported: tests/test_retry.py::test_post_is_not_retried_without_declared_idempotency
// covers: a transient 503 does not make a POST safe to repeat.
#[test]
fn post_is_not_retried_without_a_declaration() {
    let p = policy();
    let a = attempt(1).with_status(503);
    let post = retry_policy::Attempt::new(1, Method::new("POST"))
        .expect("1-based")
        .with_status(503);
    assert!(!p.should_retry(&post));
    assert_eq!(
        p.decide(&post, None, full()).expect("attempt 1 is valid"),
        Decision::Stop {
            reason: StopReason::NotIdempotent
        }
    );
    // The same outcome on GET is repeated, so the method is the only difference.
    assert!(p.should_retry(&a));
}

// ported: tests/test_retry.py::test_post_is_retried_when_the_caller_declares_it_idempotent
// covers: the explicit declaration is what makes a non-idempotent method repeatable.
#[test]
fn post_is_retried_when_the_caller_declares_it() {
    let p = policy();
    let post = retry_policy::Attempt::new(1, Method::new("POST"))
        .expect("1-based")
        .with_status(503)
        .declared_idempotent();
    assert!(p.should_retry(&post));
}

// ported: tests/test_retry.py::test_idempotent_methods_retry_without_declaration
// covers: the six methods that are safe to repeat by definition, in upper and lower case.
#[test]
fn idempotent_methods_retry_without_a_declaration() {
    let p = policy();
    for name in ["GET", "HEAD", "OPTIONS", "PUT", "DELETE", "TRACE"] {
        for spelling in [name.to_owned(), name.to_lowercase()] {
            let a = retry_policy::Attempt::new(1, Method::new(&spelling))
                .expect("1-based")
                .with_status(503);
            assert!(p.should_retry(&a), "{spelling} must be repeated");
        }
    }
}

// ported: retry.py::should_retry line 110 (`method.upper() not in IDEMPOTENT_METHODS`)
// covers: the comparison is after upper-casing and nothing is trimmed, so a trailing space is a
// different method.
#[test]
fn a_method_is_compared_after_upper_casing_and_not_trimmed() {
    let p = policy();
    assert!(p.should_retry(&attempt(1).with_status(503)));

    let lower = retry_policy::Attempt::new(1, Method::new("get"))
        .expect("1-based")
        .with_status(503);
    assert!(p.should_retry(&lower), "lower-case get is GET");

    let padded = retry_policy::Attempt::new(1, Method::new("POST "))
        .expect("1-based")
        .with_status(503);
    assert!(!p.should_retry(&padded), "POST with a space is not POST");
    assert!(
        p.should_retry(&padded.declared_idempotent()),
        "but it is repeatable when the caller declares it"
    );
}

// --- the attempt bound -------------------------------------------------------------------------

// ported: tests/test_retry.py::test_attempts_are_bounded
// covers: attempt 2 of 3 is repeated, attempt 3 of 3 is not, and a budget of one never repeats.
#[test]
fn attempts_are_bounded() {
    let p = RetryPolicy::default()
        .with_max_attempts(3)
        .expect("three is at least one");
    assert!(p.should_retry(&status_attempt(2, 503)));
    assert!(!p.should_retry(&status_attempt(3, 503)));
    assert_eq!(
        p.decide(&status_attempt(3, 503), None, full())
            .expect("attempt 3 is valid"),
        Decision::Stop {
            reason: StopReason::AttemptsExhausted
        }
    );

    let once = RetryPolicy::default()
        .with_max_attempts(1)
        .expect("one is at least one");
    assert!(
        !once.should_retry(&status_attempt(1, 503)),
        "one attempt only"
    );
}

// --- the delay ---------------------------------------------------------------------------------

// ported: tests/test_retry.py::test_backoff_grows_exponentially
// covers: with an identity jitter and a base of one second, the first five waits double.
#[test]
fn backoff_grows_exponentially() {
    let p = RetryPolicy::new(1.0, 30.0, 4).expect("a valid policy");
    assert_eq!(delay_at(&p, 1), Some(1.0));
    assert_eq!(delay_at(&p, 2), Some(2.0));
    assert_eq!(delay_at(&p, 3), Some(4.0));
    assert_eq!(delay_at(&p, 4), Some(8.0));
    assert_eq!(delay_at(&p, 5), Some(16.0));
}

// ported: tests/test_retry.py::test_delay_is_capped
// covers: the wait stops at the cap, however far the exponent has run.
#[test]
fn delay_is_capped() {
    let p = RetryPolicy::new(1.0, 30.0, 4).expect("a valid policy");
    assert_eq!(delay_at(&p, 6), Some(30.0));
    assert_eq!(delay_at(&p, 10), Some(30.0));
    assert_eq!(delay_at(&p, 1000), Some(30.0));
}

// ported: tests/test_retry.py::test_retry_after_is_honoured
// covers: the server's wait is used instead of the exponent.
#[test]
fn retry_after_is_honoured() {
    let p = RetryPolicy::new(1.0, 30.0, 4).expect("a valid policy");
    let header = retry_policy::parse_retry_after(Some("7")).expect("seven seconds");
    let delay = p
        .delay_for(1, Some(header), JitterSample::FULL)
        .expect("attempt 1 is valid");
    assert_eq!(delay.as_secs_f64(), 7.0);
}

// ported: tests/test_retry.py::test_retry_after_is_capped
// covers: a mistaken or hostile day-long wait is capped, and so is a wait too large to represent.
#[test]
fn retry_after_is_capped() {
    let p = policy();
    for spelled in ["86400", "99999999999999999999999999999999999999999"] {
        let header = retry_policy::parse_retry_after(Some(spelled)).expect("a number of seconds");
        let delay = p
            .delay_for(1, Some(header), JitterSample::FULL)
            .expect("attempt 1 is valid");
        assert_eq!(delay.as_secs_f64(), 30.0, "{spelled} must be capped");
    }
}

// ported: retry.py::delay_for lines 86-88 (`if retry_after ... return min(...)`)
// covers: the header wins before the exponent is computed, so an attempt number far beyond any
// exponent is answered from the header rather than raising.
#[test]
fn retry_after_is_read_before_the_exponent() {
    let p = policy();
    let header = retry_policy::parse_retry_after(Some("5")).expect("five seconds");
    let delay = p
        .delay_for(5000, Some(header), JitterSample::FULL)
        .expect("attempt 5000 is valid");
    assert_eq!(delay.as_secs_f64(), 5.0);
}

// --- operation classes -------------------------------------------------------------------------

// ported: tests/test_retry.py::test_operation_class_sets_timeout_and_attempts
// covers: each class's attempt budget and per-attempt timeout, and that provisioning is given a
// longer timeout than reading metadata.
#[test]
fn operation_classes_set_timeout_and_attempts() {
    let expected = [
        (OperationClass::Metadata, 4, 10),
        (OperationClass::Create, 4, 30),
        (OperationClass::Provision, 3, 600),
        (OperationClass::Teardown, 2, 120),
    ];
    for (class, attempts, seconds) in expected {
        let resolved = class.resolve(RetryPolicy::default());
        assert_eq!(
            resolved.policy().max_attempts(),
            attempts,
            "{}",
            class.name()
        );
        assert_eq!(resolved.timeout().as_secs(), seconds, "{}", class.name());
        assert_eq!(class.policy().max_attempts(), attempts);
    }
    assert!(
        OperationClass::Provision.timeout().as_secs()
            > OperationClass::Metadata.timeout().as_secs()
    );
}

// ported: tests/test_retry.py::test_unknown_operation_class_is_an_error_not_a_default
// covers: an undeclared class is refused rather than silently defaulted, and so is a name that
// differs only in case or is empty.
#[test]
fn an_unknown_operation_class_is_refused() {
    for name in ["enormous", "", "Metadata", "metadata "] {
        match OperationClass::from_name(name) {
            Err(Refusal::UnknownClass { name: refused }) => assert_eq!(refused, name),
            other => panic!("{name:?} must be refused, got {other:?}"),
        }
    }
    assert_eq!(
        OperationClass::from_name("provision").expect("declared"),
        OperationClass::Provision
    );
}

// ported: retry.py::policy_for lines 136-138 (the minimum, not an override)
// covers: a caller's tighter budget survives and a wider one is pulled back to the class's.
#[test]
fn a_class_tightens_a_budget_and_never_widens_it() {
    let tight = RetryPolicy::default()
        .with_max_attempts(2)
        .expect("two is at least one");
    assert_eq!(
        OperationClass::Metadata
            .resolve(tight)
            .policy()
            .max_attempts(),
        2
    );

    let wide = RetryPolicy::default()
        .with_max_attempts(10)
        .expect("ten is at least one");
    assert_eq!(
        OperationClass::Metadata
            .resolve(wide)
            .policy()
            .max_attempts(),
        4
    );
}

// --- what a decision carries -------------------------------------------------------------------

// ported: retry.py::RetryPolicy (the question and the delay are one answer here)
// covers: the retry decision carries the capped delay, and only the retry decision carries one.
#[test]
fn a_retry_decision_carries_its_delay() {
    let p = RetryPolicy::new(1.0, 30.0, 4).expect("a valid policy");
    let decision = p
        .decide(&status_attempt(2, 503), None, JitterSample::FULL)
        .expect("attempt 2 is valid");
    assert!(decision.is_retry());
    assert_eq!(decision.after().map(|d| d.as_secs_f64()), Some(2.0));
    assert_eq!(decision.reason(), None);

    let stop = p
        .decide(&status_attempt(1, 400), None, JitterSample::FULL)
        .expect("attempt 1 is valid");
    assert!(!stop.is_retry());
    assert_eq!(stop.after(), None);
    assert_eq!(stop.reason(), Some(StopReason::NotTransient));
}

// ported: retry.py::RetryPolicy defaults (lines 67-70)
// covers: the defaults are the reference's, and the default class is the reference's.
#[test]
fn the_defaults_are_the_reference_defaults() {
    let p = RetryPolicy::default();
    assert_eq!(p.base_delay().as_secs_f64(), 0.5);
    assert_eq!(p.max_delay().as_secs_f64(), 30.0);
    assert_eq!(p.max_attempts(), 4);
    assert_eq!(retry_policy::DEFAULT_CLASS, OperationClass::Create);
}
