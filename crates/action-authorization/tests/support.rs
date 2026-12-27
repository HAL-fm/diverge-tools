//! Fixtures shared by the test binaries.
//!
//! A request that holds, and one builder per condition so a test can break exactly one thing and
//! say so. Nothing here reaches outside the crate: the clock, the hour's count and the last action
//! are all constants a test chose.

#![allow(dead_code)]

use action_authorization::{
    Check, GateVerdict, LastAction, Outcome, Policy, Reading, Refusal, Request, Severity, authorize,
};

/// The clock instant every test judges at.
pub const NOW: u64 = 1_700_000_000;

/// The action the policies in these tests grant.
pub const ACTION: &str = "restart_container";

/// An enforcing policy for [`ACTION`]: authority, remediation, a cap of 3, a one hour cooldown.
pub fn policy() -> Policy {
    Policy::enforcing(ACTION)
        .with_max_actions_per_hour(3)
        .with_cooldown_seconds(3600)
}

/// A verdict that carries [`ACTION`].
pub fn verdict() -> GateVerdict {
    GateVerdict::satisfied(ACTION)
}

/// A request against `policy`, judged at [`NOW`] with the measured side holding: nothing spent
/// this hour, nothing recent in scope.
pub fn request_of(policy: Policy, verdict: GateVerdict, reported: Severity) -> Request {
    Request::new(policy, verdict, reported)
        .at(NOW)
        .with_actions_this_hour(Reading::known(0))
        .with_last_action(Reading::known(LastAction::Never))
}

/// A request against `policy` where every condition but the policy's own holds.
pub fn request_with(policy: Policy) -> Request {
    request_of(policy, verdict(), Severity::Critical)
}

/// A request where every condition holds.
pub fn holding() -> Request {
    request_with(policy())
}

/// The refusal an outcome carries, or a panic naming the outcome - for use where the test has
/// already established that the outcome is a refusal.
pub fn refusal(outcome: &Outcome) -> &Refusal {
    outcome
        .refusal()
        .expect("the outcome was expected to be a refusal")
}

/// The condition a refusal came from.
pub fn check(outcome: &Outcome) -> Check {
    refusal(outcome).check()
}

/// Authorize a request built from the holding one, with one mutation applied.
pub fn authorize_mutated(mutate: impl FnOnce(Request) -> Request) -> Outcome {
    authorize(&mutate(holding()))
}
