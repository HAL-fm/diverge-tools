//! A conjunctive action unlock, and the one decision to let an action fire.
//!
//! An action fires only when five independent conditions all hold. Each is a separate reason to
//! refuse, and when any one of them does not hold the answer is *one* typed [`Refusal`] - not a
//! boolean, and not a list of everything that was wrong.
//!
//! | # | condition | holds when |
//! |---|---|---|
//! | 1 | [`Check::Policy`] | the gate has authority (enabled, enforce, no shadow), remediation is enabled, and the policy names a target action |
//! | 2 | [`Check::Reported`] | the severity the detector reported is at or above [`Severity::FLOOR`] |
//! | 3 | [`Check::Gate`] | the gate's verdict arrived, reported its thresholds satisfied, and named the action the policy grants |
//! | 4 | [`Check::Cooldown`] | no cooldown window is declared, or nothing has acted in it, or the window has passed since the last action |
//! | 5 | [`Check::Budget`] | the policy declares an hourly cap and the measured count for this hour is below it |
//!
//! The action itself comes from the policy and from nowhere else. The gate can withhold it; the
//! gate cannot grant one the policy does not name, and it cannot grant one the detector did not
//! report at the floor.
//!
//! # Unknown is never zero
//!
//! A store that did not answer is not a store that answered zero. Every arm where the measured
//! side fails to arrive is a refusal, and each has its own code:
//!
//! * a policy that declares no hourly cap is [`Refusal::BudgetCapMissing`] - a cap never named is
//!   not an unlimited cap;
//! * a budget count that did not arrive is [`Refusal::BudgetUnread`] - *not* "nothing spent this
//!   hour";
//! * a cooldown count that did not arrive is [`Refusal::CooldownUnread`] - *not* "no recent
//!   action";
//! * no gate verdict at all is [`Refusal::GateWithheld`] - an absent judgment does not stand in
//!   for an agreeing one;
//! * a severity a caller cannot place is not `critical`, so it does not clear the floor.
//!
//! The readings are typed so the mistake cannot be made by accident: [`Reading::unread`] is the
//! default, [`Reading::known`] carries a measurement, and [`LastAction`] keeps "measured, nothing
//! recorded" (`Never`) apart from "the store did not answer" (an unread reading). The two are
//! different facts and the crate will not collapse them.
//!
//! Two guards the reference made at run time are the type's job here, and neither can be
//! constructed: a count that is not a number (a string, a boolean) is not a [`u64`], and a negative
//! count is not one either. The reference refused all of them; this crate cannot be handed them.
//!
//! # The refusal a caller reads, and why that one
//!
//! Several conditions can fail at once. The one returned is the first that failed in this fixed
//! order, stated in [`Check::ORDER`] and in the variants of [`Check`]:
//!
//! 1. `policy` - the grant. The tenant's standing decision, and the outermost gate: without it
//!    there is no action to unlock, so nothing else can be the answer.
//! 2. `reported` - the floor. What the detector reported. No judgment can raise it, so a caller
//!    that reads this refusal knows the event was never an incident worth acting on.
//! 3. `gate` - the verdict. The judgment, once there is an action to judge.
//! 4. `cooldown` - the most recent action in scope.
//! 5. `budget` - the whole hour.
//!
//! The first three are properties of the decision and the last two are properties of the state, and
//! within the state the narrower fact is answered before the wider one: a cooldown is a statement
//! about the last action, a budget about every action this hour. A refusal that names a decision a
//! human can change is worth more than one that names a counter, so the decision comes first.
//!
//! Within one condition the arms are answered in a stated order too, so a reader does not have to
//! work it out from the code: the gate's absent verdict, then a verdict that withheld, then a
//! verdict for another action; the budget's undeclared cap, then an unread count, then a measured
//! count at the cap; the cooldown's unread count, then a cooldown inside its window. Unknown is
//! asked first wherever it can be, because a store that said nothing is the stricter finding: it
//! cannot even be told whether the condition failed.
//!
//! The order is a walk of [`Check::ORDER`], not the order the checks happen to be evaluated in, and
//! it is the same however the request was assembled - see [`Assessment::refusal`]. [`Assessment`]
//! carries every condition's outcome, so a caller sees the whole picture without the refusal having
//! to be a list.
//!
//! # Determinism
//!
//! * The refusal is selected by [`Check::ORDER`], so an input that fails three conditions answers
//!   the same refusal whichever order it was built in.
//! * [`Assessment`]'s display lists the conditions in [`Check::ORDER`] and is therefore a property
//!   of the request, not of the caller. No list this crate returns is ordered by arrival.
//! * Nothing here reads a clock: `now` arrives on the [`Request`], so a replay is judged at the
//!   instant it was recorded and a test cannot flake on a second boundary.
//!
//! # What it keeps, quirks included
//!
//! * A policy that names `none`, that names the empty string, or that has no action to name grants
//!   nothing, and the action the gate is judged against in those cases is `none` - so a verdict
//!   that itself says `none` can satisfy the gate condition while the grant withholds. The policy
//!   condition is checked first, so the answer does not move; only the recorded explanation does.
//! * A whitespace-only action is an action the policy named. It is not normalised here.
//! * A cooldown window of zero seconds is no cooldown: the window has always passed.
//! * A last-action instant in the future saturates to "just now", which keeps the cooldown in
//!   force rather than removing it.
//! * An hourly cap of zero refuses every action, because the count has reached the cap. The
//!   reference did the same.
//! * A count exactly at the cap refuses: the test is `count < cap`, not `count <= cap`.
//!
//! # Refusal codes
//!
//! Every refusal carries a stable [`code`](Refusal::code):
//! `policy_withheld`, `reported_below_floor`, `gate_withheld`, `cooldown_unread`,
//! `cooldown_active`, `budget_cap_missing`, `budget_unread`, `budget_exhausted`. A new reason gets a
//! new code; none is renamed. An authorized outcome's code is `authorized`.
//!
//! # No ambient authority
//!
//! No environment, no filesystem, no socket, no clock, no process, no unsafe, no dependency. Every
//! fact this crate decides from arrives as an argument, which is what lets the same tests run under
//! qemu on arm64 with no network.
//!
//! ```
//! use action_authorization::{
//!     GateVerdict, LastAction, Policy, Reading, Request, Severity, authorize,
//! };
//!
//! let policy = Policy::enforcing("restart_container")
//!     .with_max_actions_per_hour(3)
//!     .with_cooldown_seconds(3600);
//! let request = Request::new(
//!     policy,
//!     GateVerdict::satisfied("restart_container"),
//!     Severity::Critical,
//! )
//! .at(1_000_000)
//! .with_actions_this_hour(Reading::known(0))
//! .with_last_action(Reading::known(LastAction::Never));
//!
//! let outcome = authorize(&request);
//! assert!(outcome.is_authorized());
//! assert_eq!(outcome.action(), Some("restart_container"));
//! assert_eq!(outcome.code(), "authorized");
//!
//! // The same request with a budget that never arrived is refused, not read as zero.
//! let unread = Request::new(
//!     Policy::enforcing("restart_container").with_max_actions_per_hour(3),
//!     GateVerdict::satisfied("restart_container"),
//!     Severity::Critical,
//! )
//! .at(1_000_000)
//! .with_last_action(Reading::known(LastAction::Never));
//! let refused = authorize(&unread);
//! assert!(!refused.is_authorized());
//! assert_eq!(refused.code(), "budget_unread");
//! assert_eq!(refused.action(), None);
//! ```

#![deny(missing_docs)]

use std::fmt;

pub mod authorize;
pub mod policy;
pub mod reading;
pub mod verdict;

pub use authorize::{Assessment, Check, Outcome, Request, State, authorize};
pub use policy::{Mode, Policy, Withheld};
pub use reading::{LastAction, Reading};
pub use verdict::{GateVerdict, GateWithheld};

/// The severities a detector may report.
///
/// Declared highest first for reading, and *not* ordered by the type: [`Severity::rank`] is the
/// order, so nothing can derive `Critical < Error` from the declaration and get it wrong.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Severity {
    /// The only severity that clears the floor.
    Critical,
    /// A fault the detector considers an error.
    Error,
    /// A fault the detector considers a warning.
    Warning,
    /// Something the detector recorded and did not grade as a fault.
    Info,
}

impl Severity {
    /// The floor this crate requires. Only a reported `critical` unlocks an action.
    ///
    /// A gate verdict cannot lower it: a judgment that this is worth acting on does not make an
    /// event the detector did not call critical actionable.
    pub const FLOOR: Self = Self::Critical;

    /// The severity's rank, higher is more severe.
    #[must_use]
    pub const fn rank(self) -> u8 {
        match self {
            Self::Critical => 3,
            Self::Error => 2,
            Self::Warning => 1,
            Self::Info => 0,
        }
    }

    /// Whether this severity is at or above `floor`.
    #[must_use]
    pub const fn meets(self, floor: Self) -> bool {
        self.rank() >= floor.rank()
    }

    /// The severity's name, as a detector spells it.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Critical => "critical",
            Self::Error => "error",
            Self::Warning => "warning",
            Self::Info => "info",
        }
    }

    /// The severity a name spells, if it is one this crate knows.
    ///
    /// A caller reading a detector's string gets `None` for anything else, and `None` is not
    /// [`Severity::Critical`]: a severity that cannot be placed does not reach the floor. It is a
    /// refusal either way, which is the direction this crate fails in.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "critical" => Some(Self::Critical),
            "error" => Some(Self::Error),
            "warning" => Some(Self::Warning),
            "info" => Some(Self::Info),
            _ => None,
        }
    }
}

impl fmt::Display for Severity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// Why an action was refused.
///
/// One variant per reason, each carrying a stable [`code`](Self::code) and the
/// [`check`](Self::check) it came from. A refusal is never a partial answer: a refused outcome
/// carries exactly one of these and no action.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// The policy does not grant the action.
    PolicyWithheld {
        /// Which statement of the grant was not true.
        cause: Withheld,
    },
    /// The severity the detector reported is below the floor.
    ReportedBelowFloor {
        /// What was reported.
        reported: Severity,
    },
    /// The gate's verdict does not carry the action.
    GateWithheld {
        /// Why the verdict does not carry it.
        cause: GateWithheld,
    },
    /// The cooldown count did not arrive, so a cooldown may be in force.
    ///
    /// This is the unknown arm, and it refuses. A store that did not answer is not a store that
    /// answered "no recent action".
    CooldownUnread {
        /// The window that could not be ruled out, in seconds.
        window: u64,
    },
    /// The last action in scope is inside the cooldown window.
    CooldownActive {
        /// Seconds since that action, on the caller's clock.
        elapsed: u64,
        /// The declared window, in seconds.
        window: u64,
    },
    /// The policy declares no hourly cap, and a cap never named is not an unlimited one.
    BudgetCapMissing,
    /// The action count for this hour did not arrive, so the cap cannot be checked.
    ///
    /// This is the unknown arm, and it refuses. It is never read as "nothing spent".
    BudgetUnread {
        /// The cap that could not be checked against.
        cap: u64,
    },
    /// The measured count for this hour has reached the cap.
    ///
    /// A count exactly at the cap refuses: the test is `count < cap`.
    BudgetExhausted {
        /// The measured count.
        count: u64,
        /// The declared cap.
        cap: u64,
    },
}

impl Refusal {
    /// A stable code for this refusal.
    ///
    /// A consumer routes on this string and a log line carries it. It does not change between
    /// releases of a minor version.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::PolicyWithheld { .. } => "policy_withheld",
            Self::ReportedBelowFloor { .. } => "reported_below_floor",
            Self::GateWithheld { .. } => "gate_withheld",
            Self::CooldownUnread { .. } => "cooldown_unread",
            Self::CooldownActive { .. } => "cooldown_active",
            Self::BudgetCapMissing => "budget_cap_missing",
            Self::BudgetUnread { .. } => "budget_unread",
            Self::BudgetExhausted { .. } => "budget_exhausted",
        }
    }

    /// The condition this refusal came from.
    #[must_use]
    pub const fn check(&self) -> Check {
        match self {
            Self::PolicyWithheld { .. } => Check::Policy,
            Self::ReportedBelowFloor { .. } => Check::Reported,
            Self::GateWithheld { .. } => Check::Gate,
            Self::CooldownUnread { .. } | Self::CooldownActive { .. } => Check::Cooldown,
            Self::BudgetCapMissing | Self::BudgetUnread { .. } | Self::BudgetExhausted { .. } => {
                Check::Budget
            }
        }
    }

    /// Whether the condition failed because something that had to answer did not.
    ///
    /// An unknown refusal is never the same answer as a measured one - `budget_unread` and
    /// `budget_exhausted` are different facts about the world, even though both withhold - and a
    /// caller can tell them apart without matching on every variant. A cap the policy never
    /// declared is *not* unknown: that is a declaration that is missing, not a store that went
    /// quiet.
    #[must_use]
    pub const fn is_unknown(&self) -> bool {
        matches!(
            self,
            Self::CooldownUnread { .. }
                | Self::BudgetUnread { .. }
                | Self::GateWithheld {
                    cause: GateWithheld::Unavailable
                }
        )
    }
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::PolicyWithheld { cause } => write!(f, "the policy withholds the action: {cause}"),
            Self::ReportedBelowFloor { reported } => write!(
                f,
                "the reported severity {reported} is below the {} floor",
                Severity::FLOOR
            ),
            Self::GateWithheld { cause } => write!(f, "the gate withheld the action: {cause}"),
            Self::CooldownUnread { window } => write!(
                f,
                "the cooldown count did not arrive, so a {window}s cooldown may be in force"
            ),
            Self::CooldownActive { elapsed, window } => write!(
                f,
                "the last action was {elapsed}s ago, inside the {window}s cooldown"
            ),
            Self::BudgetCapMissing => f.write_str(
                "the policy declares no hourly action cap, and a cap never named is not an \
                 unlimited one",
            ),
            Self::BudgetUnread { cap } => write!(
                f,
                "the action count for this hour did not arrive, so the cap of {cap} cannot be \
                 checked"
            ),
            Self::BudgetExhausted { count, cap } => write!(
                f,
                "{count} action(s) already taken this hour against a cap of {cap}"
            ),
        }
    }
}

impl std::error::Error for Refusal {}
