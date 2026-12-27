//! One target's outcome: accepted, refused, abandoned, skipped, or never reported.
//!
//! The five variants are the whole of what a row can say, and they are kept apart because they mean
//! different things to an operator. "Refused" means the target said no and will keep saying no;
//! "abandoned" means the attempt budget ran out on a fault that might have cleared; "skipped" means
//! the row never went to the target at all; "unreported" means nobody knows. Only the first is a
//! publication.

use std::fmt;

use crate::{Refusal, Stage, Target};

/// What became of one target in a fan-out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// The target accepted the write, at this address.
    Accepted {
        /// Where the write landed, as the writer reported it. Opaque to this crate.
        url: String,
    },
    /// The target refused permanently, or the writer could not be obtained for it.
    Refused {
        /// Which half of the attempt stopped.
        stage: Stage,
        /// What the target or the wiring said.
        detail: String,
    },
    /// Every permitted attempt failed transiently, so the target was abandoned.
    Abandoned {
        /// Which half of the last attempt stopped.
        stage: Stage,
        /// What the last failure said.
        detail: String,
    },
    /// The target was never attempted.
    Skipped {
        /// Why no attempt was made.
        detail: String,
    },
    /// The target was requested and no result was recorded for it.
    Unreported,
}

impl Outcome {
    /// The outcome's stable name: `"accepted"`, `"refused"`, `"abandoned"`, `"skipped"` or
    /// `"unreported"`.
    #[must_use]
    pub const fn label(&self) -> &'static str {
        match self {
            Self::Accepted { .. } => "accepted",
            Self::Refused { .. } => "refused",
            Self::Abandoned { .. } => "abandoned",
            Self::Skipped { .. } => "skipped",
            Self::Unreported => "unreported",
        }
    }

    /// Whether this outcome is a publication.
    #[must_use]
    pub const fn is_accepted(&self) -> bool {
        matches!(self, Self::Accepted { .. })
    }

    /// Whether an attempt must stand behind this outcome.
    ///
    /// True for the three outcomes a write produced, false for a skip and for an unreported row,
    /// neither of which touched the target. [`TargetResult`] enforces the agreement, so a row cannot
    /// claim an acceptance with no attempt behind it.
    #[must_use]
    pub const fn requires_attempt(&self) -> bool {
        matches!(
            self,
            Self::Accepted { .. } | Self::Refused { .. } | Self::Abandoned { .. }
        )
    }

    /// Where the attempt stopped, for the outcomes that made one.
    #[must_use]
    pub const fn stage(&self) -> Option<Stage> {
        match self {
            Self::Refused { stage, .. } | Self::Abandoned { stage, .. } => Some(*stage),
            Self::Accepted { .. } | Self::Skipped { .. } | Self::Unreported => None,
        }
    }

    /// What was said about this outcome, when anything was.
    #[must_use]
    pub fn detail(&self) -> Option<&str> {
        match self {
            Self::Accepted { .. } | Self::Unreported => None,
            Self::Refused { detail, .. }
            | Self::Abandoned { detail, .. }
            | Self::Skipped { detail } => Some(detail),
        }
    }
}

impl fmt::Display for Outcome {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Accepted { url } => write!(f, "accepted at {url}"),
            Self::Refused { stage, detail } => {
                write!(f, "refused at {stage} (permanent): {detail}")
            }
            Self::Abandoned { stage, detail } => write!(
                f,
                "abandoned at {stage} (transient, attempts exhausted): {detail}"
            ),
            Self::Skipped { detail } => write!(f, "skipped: {detail}"),
            Self::Unreported => f.write_str("unreported: no result was recorded for this target"),
        }
    }
}

/// One target and what became of it, with the attempts behind that outcome.
///
/// Constructed through the five constructors so the outcome and the attempt count cannot disagree:
/// an acceptance riding on zero attempts is a claim with nothing behind it, and an unreported row
/// carrying an attempt is a contradiction. The count is rounds of the attempt loop, so a failure to
/// obtain a writer counts as one - it was an attempt that did not reach the target.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TargetResult {
    target: Target,
    outcome: Outcome,
    attempts: u32,
}

impl TargetResult {
    /// The target accepted the write, after `attempts` attempts.
    ///
    /// # Errors
    ///
    /// [`Refusal::InconsistentAttempts`] when `attempts` is zero, and [`Refusal::EmptyReceipt`] when
    /// the address is empty or whitespace only: an acceptance with no address is not evidence.
    pub fn accepted(
        target: Target,
        url: impl Into<String>,
        attempts: u32,
    ) -> Result<Self, Refusal> {
        let url = url.into();
        if url.trim().is_empty() {
            return Err(Refusal::EmptyReceipt(target));
        }
        Self::row(target, Outcome::Accepted { url }, attempts)
    }

    /// The target refused permanently, after `attempts` attempts.
    ///
    /// # Errors
    ///
    /// [`Refusal::InconsistentAttempts`] when `attempts` is zero, and [`Refusal::EmptyDetail`] when
    /// the detail says nothing.
    pub fn refused(
        target: Target,
        stage: Stage,
        detail: impl Into<String>,
        attempts: u32,
    ) -> Result<Self, Refusal> {
        let detail = detail.into();
        if detail.trim().is_empty() {
            return Err(Refusal::EmptyDetail(target));
        }
        Self::row(target, Outcome::Refused { stage, detail }, attempts)
    }

    /// The attempts were exhausted on a transient fault, after `attempts` attempts.
    ///
    /// # Errors
    ///
    /// [`Refusal::InconsistentAttempts`] when `attempts` is zero, and [`Refusal::EmptyDetail`] when
    /// the detail says nothing.
    pub fn abandoned(
        target: Target,
        stage: Stage,
        detail: impl Into<String>,
        attempts: u32,
    ) -> Result<Self, Refusal> {
        let detail = detail.into();
        if detail.trim().is_empty() {
            return Err(Refusal::EmptyDetail(target));
        }
        Self::row(target, Outcome::Abandoned { stage, detail }, attempts)
    }

    /// The target was never attempted, for the stated reason.
    ///
    /// # Errors
    ///
    /// [`Refusal::EmptyDetail`] when the reason says nothing.
    pub fn skipped(target: Target, detail: impl Into<String>) -> Result<Self, Refusal> {
        let detail = detail.into();
        if detail.trim().is_empty() {
            return Err(Refusal::EmptyDetail(target));
        }
        Ok(Self {
            target,
            outcome: Outcome::Skipped { detail },
            attempts: 0,
        })
    }

    /// The target was requested and no result was recorded for it.
    ///
    /// The row exists so that the absence is visible in the ledger rather than being an unmentioned
    /// gap between the request and the answer. It carries no attempt because nobody made one.
    #[must_use]
    pub fn unreported(target: Target) -> Self {
        Self {
            target,
            outcome: Outcome::Unreported,
            attempts: 0,
        }
    }

    fn row(target: Target, outcome: Outcome, attempts: u32) -> Result<Self, Refusal> {
        let consistent = if outcome.requires_attempt() {
            attempts >= 1
        } else {
            attempts == 0
        };
        if !consistent {
            return Err(Refusal::InconsistentAttempts {
                target,
                outcome: outcome.label(),
                attempts,
            });
        }
        Ok(Self {
            target,
            outcome,
            attempts,
        })
    }

    /// The target this row is about.
    #[must_use]
    pub fn target(&self) -> &Target {
        &self.target
    }

    /// What became of it.
    #[must_use]
    pub fn outcome(&self) -> &Outcome {
        &self.outcome
    }

    /// How many attempt rounds it took, zero when the target was never attempted.
    #[must_use]
    pub const fn attempts(&self) -> u32 {
        self.attempts
    }

    /// How many of those attempts were retries: one less than the attempt count, and never negative.
    #[must_use]
    pub const fn retries(&self) -> u32 {
        self.attempts.saturating_sub(1)
    }

    /// Whether the target accepted the write.
    #[must_use]
    pub const fn is_accepted(&self) -> bool {
        self.outcome.is_accepted()
    }

    /// Where the attempt stopped, for a row that made one.
    #[must_use]
    pub const fn stage(&self) -> Option<Stage> {
        self.outcome.stage()
    }
}

impl fmt::Display for TargetResult {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}: {} (attempts: {})",
            self.target, self.outcome, self.attempts
        )
    }
}
