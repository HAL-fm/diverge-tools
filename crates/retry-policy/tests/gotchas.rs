//! The gotchas: each one records what the reference did and pins what this crate does instead.
//!
//! A behaviour change is a decision only if the old answer is on the record beside the new one, so
//! every test here names the reference's behaviour in a comment and asserts the crate's. A reader
//! who disagrees with a deviation can see exactly what it replaced.

mod support;

use retry_policy::{
    Attempt, Decision, JitterSample, Method, OperationClass, Refusal, RetryPolicy, StopReason,
    parse_retry_after,
};
use support::{full, policy, status_attempt};

// --- gotcha 1: resolving a class rewrote the caller's policy ------------------------------------

// ported: retry.py::policy_for lines 136-138
// The reference did `p = policy or RetryPolicy(); p.max_attempts = min(...); return p, timeout`, so
// it returned the very object it was given and had already assigned onto it.
#[test]
fn gotcha_1_resolving_a_class_leaves_the_policy_it_was_given_alone() {
    let p0 = RetryPolicy::default();
    let resolved = OperationClass::Teardown.resolve(p0);

    assert_eq!(resolved.policy().max_attempts(), 2, "the class budget");
    assert_eq!(p0, RetryPolicy::default(), "the input is untouched");
    assert_eq!(p0.max_attempts(), 4);
}

// ported: retry.py::policy_for (the object identity the reference returned)
// The reference's `p is p0` meant a policy first resolved for teardown answered two attempts when
// it was later resolved for metadata, because the eight-attempt budget had been overwritten by the
// smaller one and the second resolution took the minimum of 2 and 4. This is the reuse case.
//
// This is the RED case. With the reference's shape restored -- `resolve(&mut RetryPolicy)`
// assigning onto the policy it was given -- this test fails on the metadata assertion with
// `left: 2, right: 4`, which is the reference's answer. With the by-value resolver it passes.
#[test]
fn gotcha_1_a_policy_resolved_twice_answers_the_second_class() {
    let p0 = RetryPolicy::default();

    let teardown = OperationClass::Teardown.resolve(p0);
    let metadata = OperationClass::Metadata.resolve(p0);

    assert_eq!(teardown.policy().max_attempts(), 2);
    assert_eq!(
        metadata.policy().max_attempts(),
        4,
        "the reference answered 2 here, carrying teardown's budget into metadata"
    );
    assert_eq!(p0.max_attempts(), 4, "and the shared input stayed at 4");
}

// ported: retry.py::policy_for line 137 (`min(p.max_attempts, int(spec[...]))`)
// A resolution reuses the caller's delays and only tightens the budget, so the new value is not a
// fresh default in the fields the caller did set.
#[test]
fn gotcha_1_a_resolution_reuses_the_delays_it_was_given() {
    let requested = RetryPolicy::new(1.0, 5.0, 10).expect("a valid policy");
    let resolved = OperationClass::Provision.resolve(requested);
    assert_eq!(resolved.policy().base_delay().as_secs_f64(), 1.0);
    assert_eq!(resolved.policy().max_delay().as_secs_f64(), 5.0);
    assert_eq!(resolved.policy().max_attempts(), 3);
    assert_eq!(requested.max_attempts(), 10, "the input is untouched");
}

// --- gotcha 2: a large attempt number overflowed ------------------------------------------------

// ported: retry.py::delay_for line 88 (`2 ** (attempt - 1)`)
// The reference raised OverflowError from attempt 1025 with the default base: the exponent is an
// unbounded integer and converting it to a float overflows. Here the cap is computed by doubling
// with a saturation check, so every attempt number has an answer.
#[test]
fn gotcha_2_a_huge_attempt_saturates_at_the_cap() {
    let p = policy();
    assert_eq!(
        p.delay_for(1024, None, full()).map(|d| d.as_secs_f64()),
        Ok(30.0)
    );
    assert_eq!(
        p.delay_for(1025, None, full()).map(|d| d.as_secs_f64()),
        Ok(30.0),
        "the reference raised OverflowError here"
    );
    assert_eq!(
        p.delay_for(5000, None, full()).map(|d| d.as_secs_f64()),
        Ok(30.0)
    );
    assert_eq!(
        p.delay_for(u32::MAX, None, full()).map(|d| d.as_secs_f64()),
        Ok(30.0)
    );
}

// ported: retry.py::delay_for line 88 (the same exponent, a base of zero)
// A base of zero is a valid policy and must not make the crate loop over an attempt number; the
// cap is zero without an iteration.
#[test]
fn gotcha_2_a_zero_base_answers_immediately_at_any_attempt() {
    let p = RetryPolicy::new(0.0, 30.0, 4).expect("a valid policy");
    assert_eq!(
        p.delay_for(u32::MAX, None, full()).map(|d| d.as_secs_f64()),
        Ok(0.0)
    );
}

// --- gotcha 3: Retry-After accepted more than seconds -------------------------------------------

// ported: retry.py::parse_retry_after lines 146-149 (`float(value)`)
// The reference's general-purpose parser read `nan`, `inf`, `Infinity`, `1_0` as ten and an
// Arabic-Indic digit as five. None of those is a number of seconds a caller can act on, so each is
// an absent header here and the backoff is used.
#[test]
fn gotcha_3_retry_after_is_ascii_decimal_seconds_only() {
    for text in ["nan", "inf", "Infinity", "1_0", "\u{0665}"] {
        assert_eq!(parse_retry_after(Some(text)), None, "{text:?}");
    }
    assert_eq!(
        parse_retry_after(Some("5")).map(|r| r.as_secs_f64()),
        Some(5.0)
    );
}

// ported: retry.py::parse_retry_after line 147 (`float(value)`, negative and exponent)
// The reference read `-3` as -3.0 and then its `> 0` gate ignored it; it read `1e3` as a thousand
// seconds. A negative number is not a wait, and a header that means seconds is read as seconds, so
// both are absent here. The delay is the same either way, because absence means the backoff.
#[test]
fn gotcha_3_a_negative_or_exponent_spelling_is_absent() {
    let p = RetryPolicy::new(1.0, 30.0, 4).expect("a valid policy");
    for text in ["-3", "1e3", "-0.5"] {
        assert_eq!(parse_retry_after(Some(text)), None, "{text:?}");
        let delay = p
            .delay_for(1, parse_retry_after(Some(text)), JitterSample::FULL)
            .expect("attempt 1 is valid");
        assert_eq!(delay.as_secs_f64(), 1.0);
    }
}

// --- gotcha 4: the jitter sample was trusted ----------------------------------------------------

// ported: retry.py::delay_for line 88 (`self.jitter(...)`)
// The reference's jitter was a callable it trusted: a sample of twice the cap produced a delay
// twice the cap, a negative sample produced a negative sleep, and a NaN sample produced a NaN
// delay, which neither the cap nor any comparison could repair. A jitter fraction is a position on
// [0, 1], so a sample outside that interval is refused instead of clamped into a lie.
#[test]
fn gotcha_4_a_sample_outside_the_unit_interval_is_refused() {
    assert_eq!(
        JitterSample::new(-1.0).err(),
        Some(Refusal::JitterSampleBelowZero)
    );
    assert_eq!(
        JitterSample::new(2.0).err(),
        Some(Refusal::JitterSampleAboveOne),
        "the reference returned 2.0 seconds for a sample of twice the cap"
    );
    assert_eq!(
        JitterSample::new(f64::NAN).err(),
        Some(Refusal::JitterSampleNotFinite),
        "the reference returned a NaN delay"
    );
    assert_eq!(
        JitterSample::new(f64::INFINITY).err(),
        Some(Refusal::JitterSampleNotFinite)
    );
    assert_eq!(
        JitterSample::new(f64::NEG_INFINITY).err(),
        Some(Refusal::JitterSampleNotFinite)
    );
}

// ported: retry.py::delay_for line 88 (`min(self.jitter(...), self.max_delay)`)
// The cap holds whatever the sample does: a sample at the top of the interval against a cap below
// the exponent's value gives the cap, not the exponent.
#[test]
fn gotcha_4_the_delay_is_clamped_to_the_cap() {
    let p = RetryPolicy::new(1.0, 5.0, 4).expect("a valid policy");
    let delay = p
        .delay_for(4, None, JitterSample::FULL)
        .expect("attempt 4 is valid");
    assert_eq!(
        delay.as_secs_f64(),
        5.0,
        "the exponent asks for 8, the cap is 5"
    );
}

// ported: retry.py::delay_for line 88 (a sample at the ends of the interval)
// A sample of zero is no wait and half the cap is half, which is the scaling this crate kept.
#[test]
fn gotcha_4_the_sample_scales_the_cap() {
    let p = RetryPolicy::new(1.0, 30.0, 4).expect("a valid policy");
    let none = JitterSample::new(0.0).expect("zero is in range");
    assert_eq!(
        p.delay_for(1, None, none).expect("attempt 1").as_secs_f64(),
        0.0
    );
    let half = JitterSample::new(0.5).expect("half is in range");
    assert_eq!(
        p.delay_for(1, None, half).expect("attempt 1").as_secs_f64(),
        0.5
    );
}

// --- gotcha 5: a missing method raised ----------------------------------------------------------

// ported: retry.py::should_retry line 110 (`method.upper()`)
// The reference raised AttributeError on `method=None` when the earlier checks passed, and returned
// False when they did not, so the same missing value was a crash or a verdict depending on the
// outcome. There is no optional method here: `Attempt::new` requires a `Method`, and the only
// method state a caller can express is a spelling, which is judged on its own.
#[test]
fn gotcha_5_the_method_is_required_and_a_spelling_is_judged_as_written() {
    let p = policy();
    let empty = Attempt::new(1, Method::new(""))
        .expect("1-based")
        .with_status(503);
    assert!(!p.should_retry(&empty), "an empty method is not idempotent");
    assert_eq!(
        p.decide(&empty, None, full()).expect("attempt 1 is valid"),
        Decision::Stop {
            reason: StopReason::NotIdempotent
        }
    );
    assert!(
        p.should_retry(&empty.declared_idempotent()),
        "and it repeats only when the caller says so"
    );
}

// --- gotcha 6: invalid policy values were accepted ----------------------------------------------

// ported: retry.py::RetryPolicy lines 67-70 (no validation anywhere)
// The reference accepted a negative base delay and produced a negative sleep, accepted a negative
// or NaN cap that capped nothing, and accepted `max_attempts=0`, which silently never retried.
// Each is a refusal here, with its own stable code.
#[test]
fn gotcha_6_a_policy_refuses_non_finite_negative_and_empty_budgets() {
    let cases: [(f64, f64, u32, Refusal, &str); 6] = [
        (
            f64::NAN,
            30.0,
            4,
            Refusal::BaseDelayNotFinite,
            "base_delay_not_finite",
        ),
        (
            f64::INFINITY,
            30.0,
            4,
            Refusal::BaseDelayNotFinite,
            "base_delay_not_finite",
        ),
        (
            -1.0,
            30.0,
            4,
            Refusal::BaseDelayNegative,
            "base_delay_negative",
        ),
        (
            0.5,
            f64::NAN,
            4,
            Refusal::MaxDelayNotFinite,
            "max_delay_not_finite",
        ),
        (
            0.5,
            -1.0,
            4,
            Refusal::MaxDelayNegative,
            "max_delay_negative",
        ),
        (
            0.5,
            30.0,
            0,
            Refusal::MaxAttemptsBelowOne,
            "max_attempts_below_one",
        ),
    ];
    for (base, max, attempts, refusal, code) in cases {
        assert_eq!(
            RetryPolicy::new(base, max, attempts).err(),
            Some(refusal.clone()),
            "{base} {max} {attempts}"
        );
        assert_eq!(refusal.code(), code);
    }
}

// ported: retry.py::RetryPolicy line 70 (`max_attempts: int = 4`)
// A width change goes through the same refusal, so a caller cannot narrow a budget to nothing by
// accident any more than it can construct one that way.
#[test]
fn gotcha_6_a_budget_cannot_be_narrowed_below_one() {
    assert_eq!(
        RetryPolicy::default().with_max_attempts(0).err(),
        Some(Refusal::MaxAttemptsBelowOne)
    );
    let one = RetryPolicy::default()
        .with_max_attempts(1)
        .expect("one is at least one");
    assert!(!one.should_retry(&status_attempt(1, 503)));
}

// ported: retry.py::RetryPolicy line 67 (`base_delay: float = 0.5`)
// Zero is allowed on both delays: a zero base or a zero cap is a caller that has chosen to repeat
// immediately, which is a policy rather than an invalid value.
#[test]
fn gotcha_6_zero_delays_are_a_policy_rather_than_a_refusal() {
    let immediate = RetryPolicy::new(0.0, 0.0, 4).expect("zero is not negative");
    assert_eq!(
        immediate
            .delay_for(3, None, full())
            .map(|d| d.as_secs_f64()),
        Ok(0.0)
    );
}

// --- gotcha 7: the promised idempotency key -----------------------------------------------------

// ported: retry.py::RetryPolicy docstring lines 23-27
// The docstring promised that supplying an idempotency key made a POST safe to repeat; no
// parameter of that name existed and nothing read one. Here the explicit declaration is the only
// thing that counts, and there is no parameter that would look like a promise.
#[test]
fn gotcha_7_only_the_declaration_makes_a_post_repeatable() {
    let p = policy();
    let undeclared = Attempt::new(1, Method::new("POST"))
        .expect("1-based")
        .with_status(503);
    assert!(!p.should_retry(&undeclared));
    assert!(p.should_retry(&undeclared.declared_idempotent()));
}

// --- gotcha 8: attempt zero was not rejected ----------------------------------------------------

// ported: retry.py::delay_for line 88 (attempt 0)
// The reference computed `0.5 * 2 ** -1` and returned 0.25 seconds for attempt 0. Attempts are
// 1-based: attempt 1 is the attempt that has already failed, so there is no attempt 0 to wait
// before, and the number is refused with its own code instead of answered.
#[test]
fn gotcha_8_attempt_zero_is_refused() {
    let p = policy();
    assert_eq!(
        p.delay_for(0, None, full()).err(),
        Some(Refusal::AttemptNotOneBased { attempt: 0 })
    );
    assert_eq!(
        Refusal::AttemptNotOneBased { attempt: 0 }.code(),
        "attempt_not_one_based"
    );
    assert_eq!(
        Attempt::new(0, Method::new("GET")).err(),
        Some(Refusal::AttemptNotOneBased { attempt: 0 })
    );
    // The number the reference produced is reachable, and it belongs to attempt 1 with half jitter.
    let half = JitterSample::new(0.5).expect("half is in range");
    let first = RetryPolicy::default()
        .delay_for(1, None, half)
        .expect("attempt 1 is valid");
    assert_eq!(first.as_secs_f64(), 0.25);
}
