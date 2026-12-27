//! The conjunction: five conditions, one answer, and one stated order for the refusal.
//!
//! [`authorize`] takes a [`Request`] - the policy, the gate's verdict, the reported severity, the
//! caller's clock instant, and the two readings - and answers an [`Outcome`]. An outcome is
//! authorized only when every condition held, and otherwise carries exactly one [`Refusal`] plus
//! the [`Assessment`] it was selected from.

use std::fmt;

use crate::policy::Policy;
use crate::reading::{LastAction, Reading};
use crate::verdict::{GateVerdict, GateWithheld};
use crate::{Refusal, Severity};

/// One of the five independent conditions an action has to meet.
///
/// The variants are declared in the crate's refusal order, and [`Check::ORDER`] is that order
/// spelled out, so a caller that reads a refusal knows which condition produced it and which ones
/// would have been asked before it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Check {
    /// The policy grants the action: the gate has authority, remediation is enabled, an action is
    /// named.
    Policy,
    /// The severity the detector reported is at or above the floor.
    Reported,
    /// The gate's verdict carries the action.
    Gate,
    /// The cooldown window has passed since the last action in scope.
    Cooldown,
    /// The action count for this hour is known and below the cap.
    Budget,
}

impl Check {
    /// The fixed order a refusal is selected in.
    ///
    /// Policy first, then the reported floor, then the gate, then the cooldown, then the budget.
    /// When several conditions fail at once, the first one in this list is the one that is
    /// returned - never the one that happened to be evaluated first.
    pub const ORDER: [Self; 5] = [
        Self::Policy,
        Self::Reported,
        Self::Gate,
        Self::Cooldown,
        Self::Budget,
    ];

    /// The condition's name, as it appears in an [`Assessment`]'s display and in a refusal's
    /// [`check`](Refusal::check).
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Policy => "policy",
            Self::Reported => "reported",
            Self::Gate => "gate",
            Self::Cooldown => "cooldown",
            Self::Budget => "budget",
        }
    }
}

impl fmt::Display for Check {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// What one condition came to.
///
/// Three values, and the third is not a quiet `false`: `Unknown` says the condition could not be
/// decided because a store or a producer did not answer, and it withholds exactly as `Refused`
/// does. Nothing in this crate treats `Unknown` as held.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum State {
    /// The condition holds.
    Held,
    /// The condition was decided, and it does not hold.
    Refused,
    /// The condition could not be decided: something that had to answer did not.
    Unknown,
}

impl State {
    /// The state's name, as it appears in an [`Assessment`]'s display.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Held => "held",
            Self::Refused => "refused",
            Self::Unknown => "unknown",
        }
    }
}

impl fmt::Display for State {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// One condition's verdict, with the refusal it produced when it did not hold.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Verdict {
    Held,
    Refused { refusal: Refusal },
    Unknown { refusal: Refusal },
}

impl Verdict {
    const fn held() -> Self {
        Self::Held
    }

    fn refused(refusal: Refusal) -> Self {
        Self::Refused { refusal }
    }

    fn unknown(refusal: Refusal) -> Self {
        Self::Unknown { refusal }
    }

    const fn state(&self) -> State {
        match self {
            Self::Held => State::Held,
            Self::Refused { .. } => State::Refused,
            Self::Unknown { .. } => State::Unknown,
        }
    }

    fn refusal(&self) -> Option<&Refusal> {
        match self {
            Self::Held => None,
            Self::Refused { refusal } | Self::Unknown { refusal } => Some(refusal),
        }
    }
}

/// Every condition, in the crate's order, with what it came to.
///
/// An assessment is the whole explanation: the outcome carries one so a caller can see that the
/// refusal it read was not the only condition that failed. Its display lists the conditions in
/// [`Check::ORDER`], so two assessments of the same request read identically however the request
/// was assembled.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Assessment {
    action: Option<String>,
    policy: Verdict,
    reported: Verdict,
    gate: Verdict,
    cooldown: Verdict,
    budget: Verdict,
}

impl Assessment {
    fn of(
        action: Option<String>,
        policy: Verdict,
        reported: Verdict,
        gate: Verdict,
        cooldown: Verdict,
        budget: Verdict,
    ) -> Self {
        Self {
            action,
            policy,
            reported,
            gate,
            cooldown,
            budget,
        }
    }

    fn verdict(&self, check: Check) -> &Verdict {
        match check {
            Check::Policy => &self.policy,
            Check::Reported => &self.reported,
            Check::Gate => &self.gate,
            Check::Cooldown => &self.cooldown,
            Check::Budget => &self.budget,
        }
    }

    /// What one condition came to.
    #[must_use]
    pub fn state(&self, check: Check) -> State {
        self.verdict(check).state()
    }

    /// The refusal one condition produced, if it did not hold.
    #[must_use]
    pub fn refusal_for(&self, check: Check) -> Option<&Refusal> {
        self.verdict(check).refusal()
    }

    /// The refusal a caller reads: the first condition, in [`Check::ORDER`], that did not hold.
    ///
    /// This is the whole of the selection rule. It does not depend on the order the checks were
    /// evaluated in, nor on the order the request was assembled in, because it is a walk of a
    /// constant list.
    #[must_use]
    pub fn refusal(&self) -> Option<&Refusal> {
        Check::ORDER
            .into_iter()
            .find_map(|check| self.verdict(check).refusal())
    }

    /// Whether every condition held.
    #[must_use]
    pub fn is_authorized(&self) -> bool {
        self.refusal().is_none()
    }

    /// The action every condition held for, or `None` when one did not.
    ///
    /// The action comes from the policy and only from the policy: a gate verdict that names an
    /// action can at most agree with it.
    #[must_use]
    pub fn action(&self) -> Option<&str> {
        self.action.as_deref()
    }

    /// Every condition and what it came to, in [`Check::ORDER`].
    pub fn checks(&self) -> impl Iterator<Item = (Check, State)> + '_ {
        Check::ORDER
            .into_iter()
            .map(|check| (check, self.state(check)))
    }
}

impl fmt::Display for Assessment {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (index, (check, state)) in self.checks().enumerate() {
            if index > 0 {
                f.write_str(" ")?;
            }
            write!(f, "{check}={state}")?;
        }
        Ok(())
    }
}

/// A request to unlock one action, with every fast-changing fact supplied by the caller.
///
/// The three facts this crate will not take from the world - the clock instant, the hour's action
/// count and the last action - arrive here. [`Request::new`] starts with the two readings unread
/// and the clock at zero, so a request that is not fully stated is refused rather than read as
/// "nothing has happened".
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    policy: Policy,
    verdict: GateVerdict,
    reported: Severity,
    now: u64,
    actions_this_hour: Reading<u64>,
    last_action: Reading<LastAction>,
}

impl Request {
    /// A request with no readings yet: the clock at zero, both readings unread.
    #[must_use]
    pub fn new(policy: Policy, verdict: GateVerdict, reported: Severity) -> Self {
        Self {
            policy,
            verdict,
            reported,
            now: 0,
            actions_this_hour: Reading::unread(),
            last_action: Reading::unread(),
        }
    }

    /// The caller's clock instant, in seconds. The crate never reads a clock of its own.
    #[must_use]
    pub fn at(mut self, now: u64) -> Self {
        self.now = now;
        self
    }

    /// The action count for this hour, as the caller measured it.
    #[must_use]
    pub fn with_actions_this_hour(mut self, count: Reading<u64>) -> Self {
        self.actions_this_hour = count;
        self
    }

    /// When the last action in scope was taken, as the caller measured it.
    #[must_use]
    pub fn with_last_action(mut self, last: Reading<LastAction>) -> Self {
        self.last_action = last;
        self
    }

    /// The policy this request is judged against.
    #[must_use]
    pub const fn policy(&self) -> &Policy {
        &self.policy
    }

    /// The gate's verdict.
    #[must_use]
    pub const fn verdict(&self) -> &GateVerdict {
        &self.verdict
    }

    /// The severity the detector reported.
    #[must_use]
    pub const fn reported(&self) -> Severity {
        self.reported
    }

    /// The caller's clock instant, in seconds.
    #[must_use]
    pub const fn now(&self) -> u64 {
        self.now
    }

    /// The action count for this hour.
    #[must_use]
    pub const fn actions_this_hour(&self) -> Reading<u64> {
        self.actions_this_hour
    }

    /// When the last action in scope was taken.
    #[must_use]
    pub const fn last_action(&self) -> Reading<LastAction> {
        self.last_action
    }
}

/// The answer: authorized for one action, or refused for exactly one reason.
///
/// The refusal is one variant and never a boolean, so a caller that routes on it can name what
/// stopped the action without re-deriving it, and [`Outcome::checks`] carries the whole assessment
/// beside it so nothing is hidden by the selection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outcome {
    action: Option<String>,
    checks: Assessment,
}

impl Outcome {
    /// Whether the action may fire.
    ///
    /// True exactly when every condition held. It is one fact with [`Outcome::action`] being
    /// `Some`, because both are read from the same pass.
    #[must_use]
    pub const fn is_authorized(&self) -> bool {
        self.action.is_some()
    }

    /// The action that may fire, or `None` when the outcome is a refusal.
    ///
    /// The reference answered `"none"` where this answers `None`; the two say the same thing and
    /// the type says it once.
    #[must_use]
    pub fn action(&self) -> Option<&str> {
        self.action.as_deref()
    }

    /// The one reason the action was refused, or `None` when it was authorized.
    #[must_use]
    pub fn refusal(&self) -> Option<&Refusal> {
        self.checks.refusal()
    }

    /// The stable code of this outcome: `authorized`, or the refusal's own code.
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self.refusal() {
            Some(refusal) => refusal.code(),
            None => "authorized",
        }
    }

    /// Every condition and what it came to.
    #[must_use]
    pub const fn checks(&self) -> &Assessment {
        &self.checks
    }
}

impl fmt::Display for Outcome {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match (self.action(), self.refusal()) {
            (Some(action), _) => write!(f, "authorized: {action}"),
            (None, Some(refusal)) => write!(f, "refused: {refusal}"),
            // Not reachable: an outcome is built from one assessment, and an assessment with no
            // refusal always carries the action it holds for.
            (None, None) => f.write_str("refused with no reason"),
        }
    }
}

/// Decide whether one action may fire.
///
/// Every condition is evaluated, in no particular order, because the order a caller reads is
/// [`Check::ORDER`] and not the order of these lines. The answer is authorized only when all five
/// held; otherwise it is one refusal, selected by that order, with the assessment beside it.
#[must_use]
pub fn authorize(request: &Request) -> Outcome {
    let (policy, action) = match check_policy(request.policy()) {
        Ok(action) => (Verdict::held(), Some(action)),
        Err(verdict) => (verdict, None),
    };
    let reported = check_reported(request.reported());
    let gate = check_gate(request.policy().judged_action(), request.verdict());
    let cooldown = check_cooldown(request.policy(), request.last_action(), request.now());
    let budget = check_budget(request.policy(), request.actions_this_hour());

    let checks = Assessment::of(action.clone(), policy, reported, gate, cooldown, budget);
    // The action only survives a refusal-free assessment: an action is what the policy granted,
    // and a policy that withheld contributed none.
    let action = if checks.refusal().is_none() {
        action
    } else {
        None
    };
    Outcome { action, checks }
}

/// The grant: authority, remediation, and a named action, answered in that order.
fn check_policy(policy: &Policy) -> Result<String, Verdict> {
    match policy.withheld() {
        Some(cause) => Err(Verdict::refused(Refusal::PolicyWithheld { cause })),
        None => Ok(policy.judged_action().to_owned()),
    }
}

/// The reported floor. Only a reported `critical` clears it; nothing above the crate can lower it.
fn check_reported(reported: Severity) -> Verdict {
    if reported.meets(Severity::FLOOR) {
        Verdict::held()
    } else {
        Verdict::refused(Refusal::ReportedBelowFloor { reported })
    }
}

/// The gate's verdict, judged against the action the policy grants.
///
/// A verdict that never arrived is the unknown arm: the judgment could not be asked, so the
/// condition could not be decided. It refuses exactly as a verdict that withheld does.
fn check_gate(granted: &str, verdict: &GateVerdict) -> Verdict {
    match verdict.withheld_because(granted) {
        Some(GateWithheld::Unavailable) => Verdict::unknown(Refusal::GateWithheld {
            cause: GateWithheld::Unavailable,
        }),
        Some(cause) => Verdict::refused(Refusal::GateWithheld { cause }),
        None => Verdict::held(),
    }
}

/// The cooldown: an unread count is unknown, not a window that has passed.
fn check_cooldown(policy: &Policy, last: Reading<LastAction>, now: u64) -> Verdict {
    let Some(window) = policy.cooldown_seconds() else {
        return Verdict::held();
    };
    let Some(last) = last.value().copied() else {
        return Verdict::unknown(Refusal::CooldownUnread { window });
    };
    match last.instant() {
        // Nothing has been recorded in this scope, and that is a measurement: no cooldown can be
        // in force.
        None => Verdict::held(),
        Some(instant) => {
            // A store that claims a future instant is read as "just now": the difference saturates
            // at zero, which keeps the cooldown in force rather than removing it.
            let elapsed = now.saturating_sub(instant);
            if elapsed < window {
                Verdict::refused(Refusal::CooldownActive { elapsed, window })
            } else {
                Verdict::held()
            }
        }
    }
}

/// The budget: a cap that was never declared refuses, and a count that never arrived is unknown.
fn check_budget(policy: &Policy, used: Reading<u64>) -> Verdict {
    let Some(cap) = policy.max_actions_per_hour() else {
        return Verdict::refused(Refusal::BudgetCapMissing);
    };
    let Some(count) = used.value().copied() else {
        return Verdict::unknown(Refusal::BudgetUnread { cap });
    };
    if count >= cap {
        Verdict::refused(Refusal::BudgetExhausted { count, cap })
    } else {
        Verdict::held()
    }
}
