//! The typed refusals: one variant and one stable code per value this crate will not act on.
//!
//! None of these is a panic and none of them is a silently defaulted field. A policy delay that is
//! not finite, a delay that is negative, an attempt number below one, a jitter sample outside the
//! unit interval and an operation class nobody declares are each a value with its own
//! [`code`](Refusal::code), so a consumer routes on the code rather than on a rendered message.
//!
//! The variants are declared in the order the fields are checked: base delay, then max delay, then
//! the attempt budget, then the per-call arguments. A caller holding a policy that is wrong in two
//! ways reads the same refusal every time, because the check order is fixed rather than derived
//! from the values themselves.

use std::fmt;

/// A value this crate refuses to act on.
///
/// Every variant carries a stable [`code`](Self::code). Its [`Display`](fmt::Display) text is for a
/// human reading a log line and is not a contract.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Refusal {
    /// A base delay that is not finite: `NaN` or an infinity.
    ///
    /// An infinity here reaches every delay the policy produces, and a `NaN` comparison is false
    /// against every cap, so neither can be acted on.
    BaseDelayNotFinite,
    /// A negative base delay.
    ///
    /// The reference accepted one and produced a negative sleep, which a caller's sleep either
    /// treats as no wait at all or rejects. A budget below zero is not a budget.
    BaseDelayNegative,
    /// A max delay that is not finite.
    MaxDelayNotFinite,
    /// A negative max delay.
    ///
    /// The cap is the one number that makes every delay finite and short, so a negative cap would
    /// cap nothing while reading like a cap.
    MaxDelayNegative,
    /// An attempt budget below one.
    ///
    /// Zero attempts means no request is ever sent, which is a policy that cannot complete a call
    /// rather than a tight one.
    MaxAttemptsBelowOne,
    /// An attempt number below one, naming the number that arrived.
    ///
    /// Attempts are 1-based: attempt 1 has already failed and is the one whose delay is computed.
    /// The reference computed `base * 2 ** (attempt - 1)` for attempt 0 and returned a delay
    /// shorter than the base.
    AttemptNotOneBased {
        /// The attempt number that was supplied.
        attempt: u32,
    },
    /// A jitter sample that is not finite.
    ///
    /// The reference trusted its sample: a `NaN` sample produced a `NaN` delay, which no clamp
    /// could repair and no comparison could sort.
    JitterSampleNotFinite,
    /// A jitter sample below zero.
    ///
    /// A negative sample produced a negative delay in the reference. A jitter fraction is a
    /// position on `[0, 1]`, so a value below zero is a broken draw rather than a small one.
    JitterSampleBelowZero,
    /// A jitter sample above one.
    ///
    /// The sample scales the cap; a fraction above one asks for a delay longer than the cap the
    /// policy set, which is the cap's decision to make rather than the sample's.
    JitterSampleAboveOne,
    /// An operation class nobody declares, naming the name that was requested.
    ///
    /// The reference raised rather than defaulting, because a default applies one class's budgets
    /// to another class's work. The name is kept so the refusal says what was asked for.
    UnknownClass {
        /// The class name that was requested, exactly as it arrived.
        name: String,
    },
}

impl Refusal {
    /// A stable code for this refusal.
    ///
    /// The codes are the contract; the `Display` text is not. A consumer that routes on these
    /// strings keeps working when the wording changes.
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::BaseDelayNotFinite => "base_delay_not_finite",
            Self::BaseDelayNegative => "base_delay_negative",
            Self::MaxDelayNotFinite => "max_delay_not_finite",
            Self::MaxDelayNegative => "max_delay_negative",
            Self::MaxAttemptsBelowOne => "max_attempts_below_one",
            Self::AttemptNotOneBased { .. } => "attempt_not_one_based",
            Self::JitterSampleNotFinite => "jitter_sample_not_finite",
            Self::JitterSampleBelowZero => "jitter_sample_below_zero",
            Self::JitterSampleAboveOne => "jitter_sample_above_one",
            Self::UnknownClass { .. } => "unknown_class",
        }
    }
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::BaseDelayNotFinite => {
                f.write_str("base delay must be a finite number of seconds")
            }
            Self::BaseDelayNegative => f.write_str("base delay must not be negative"),
            Self::MaxDelayNotFinite => f.write_str("max delay must be a finite number of seconds"),
            Self::MaxDelayNegative => f.write_str("max delay must not be negative"),
            Self::MaxAttemptsBelowOne => f.write_str("max attempts must be at least one"),
            Self::AttemptNotOneBased { attempt } => {
                write!(
                    f,
                    "attempt {attempt} is not 1-based; the first attempt is 1"
                )
            }
            Self::JitterSampleNotFinite => {
                f.write_str("jitter sample must be a finite number in [0, 1]")
            }
            Self::JitterSampleBelowZero => f.write_str("jitter sample must not be below 0"),
            Self::JitterSampleAboveOne => f.write_str("jitter sample must not be above 1"),
            Self::UnknownClass { name } => write!(f, "unknown operation class {name:?}"),
        }
    }
}

impl std::error::Error for Refusal {}
