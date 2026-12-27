//! Shared fixtures: attempts, policies and delays the vector files build on.
//!
//! Compiled into each test binary, so an item used by only one of them looks dead to the others;
//! the whole module is test scaffolding and none of it ships.

#![allow(dead_code)]

use retry_policy::{
    Attempt, ErrorKind, JitterSample, Method, RetryAfter, RetryPolicy, parse_retry_after,
};

/// The method every vector uses unless the vector is about a method.
pub const GET: Method<'static> = Method::new("GET");

/// A method that is not idempotent by definition.
pub const POST: Method<'static> = Method::new("POST");

/// The default policy, which is the reference's: base 0.5, cap 30, four attempts.
pub fn policy() -> RetryPolicy {
    RetryPolicy::default()
}

/// The identity jitter the reference's tests injected.
pub fn full() -> JitterSample {
    JitterSample::FULL
}

/// Attempt `number` of `GET`, with no outcome yet.
pub fn attempt(number: u32) -> Attempt<'static> {
    Attempt::new(number, GET).expect("the fixtures use a 1-based attempt number")
}

/// Attempt `number` of `GET` that produced `status`.
pub fn status_attempt(number: u32, status: u16) -> Attempt<'static> {
    attempt(number).with_status(status)
}

/// Attempt `number` of `GET` that failed in `kind`.
pub fn error_attempt(number: u32, kind: ErrorKind) -> Attempt<'static> {
    attempt(number).with_error(kind)
}

/// The delay before `attempt` under full jitter, or `None` when the policy refused the attempt.
pub fn delay_at(policy: &RetryPolicy, attempt: u32) -> Option<f64> {
    policy
        .delay_for(attempt, None, JitterSample::FULL)
        .ok()
        .map(|delay| delay.as_secs_f64())
}

/// The wait a header value names, as seconds.
pub fn header(value: &str) -> Option<f64> {
    parse_retry_after(Some(value)).map(RetryAfter::as_secs_f64)
}
