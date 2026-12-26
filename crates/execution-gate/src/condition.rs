//! Extra withholding conditions, and why the shape of this trait cannot grant anything.

use crate::action::Action;

/// A further reason to withhold, added by a deployment on top of the two base conditions.
///
/// A deployment adds a second allowlist, a time window, a kill switch -- whatever its environment needs.
/// It arrives through [`Gate::with_condition`](crate::Gate::with_condition), which appends, and the gate
/// folds every condition with a short-circuiting conjunction evaluated only after the mode and the
/// allowlist have already permitted the action.
///
/// The trait answers one question, [`permits`](Self::permits), and `false` withholds. That is
/// deliberate: there is no third answer (no "abstain", no "not applicable", no "unknown") and no
/// separate deny variant, because a third answer is what makes an `any` look reasonable to write. With
/// two-valued answers the only composition the API invites is "all of them", every extra condition
/// narrows, and no sequence of them can widen what the base conditions allow. `true` from a condition is
/// a yes to a question the base conditions have already answered; it is never a grant.
///
/// # Errors are not an answer
///
/// A condition that cannot decide -- a window whose instant is unknown, a kill switch whose state could
/// not be read -- must return `false`. There is no way to report "I could not tell" as permission here,
/// which is the failure mode this trait's shape removes.
pub trait Condition: Send + Sync {
    /// A name for the record, which appears in
    /// [`Refusal::ConditionFailed`](crate::Refusal::ConditionFailed). It should name the condition, not
    /// the action: the action is on the outcome already.
    fn name(&self) -> &'static str;

    /// Whether this condition permits the action. `false` withholds it.
    fn permits(&self, action: &Action) -> bool;
}
