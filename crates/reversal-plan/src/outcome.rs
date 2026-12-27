//! What one planned step reported, and how far an operation got.

/// What the caller's adapter reported for one planned step.
///
/// The outcomes arrive positionally, one per planned step, because a step recorded twice is planned
/// twice and the two attempts can differ ([gotcha 5](crate#gotchas)). A map keyed by step name
/// could not say that.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StepOutcome {
    /// The adapter did what the plan asked.
    Done,
    /// The adapter refused or failed, and this is what it said.
    Failed {
        /// The adapter's own words. Carried through unchanged, never re-worded.
        reason: String,
    },
}

impl StepOutcome {
    /// A failure carrying this reason.
    #[must_use]
    pub fn failed(reason: &str) -> Self {
        Self::Failed {
            reason: reason.to_owned(),
        }
    }

    /// Whether this step was done.
    #[must_use]
    pub const fn is_done(&self) -> bool {
        matches!(self, Self::Done)
    }
}

/// How much of an operation was carried out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Completeness {
    /// Every planned step was done.
    Complete,
    /// At least one planned step failed; see the result's `failed` list.
    Partial,
}

impl Completeness {
    /// The stable word for this completeness.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Complete => "complete",
            Self::Partial => "partial",
        }
    }
}
