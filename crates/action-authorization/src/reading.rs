//! A measured value, or the fact that the measurement did not arrive.
//!
//! Two readings are taken before an action fires: how many actions this hour has already spent,
//! and when the last one happened. Both come from a store the caller owns, and a store can fail
//! to answer. [`Reading`] is how that answer is carried, and it is the type that keeps the crate's
//! one rule honest: **a store that did not answer is not a store that answered zero.**

use std::fmt;

/// One value the caller measured, or the fact that its store did not answer.
///
/// The two arms are not an [`Option`] under another name. `Reading::known(0)` is a store saying
/// "nothing has been spent this hour"; `Reading::unread()` is a store saying nothing at all, and
/// the authorization refuses it. A default-constructed reading is [`Reading::unread`], so a caller
/// that forgets to measure is refused rather than waved through.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Reading<T> {
    value: Option<T>,
}

impl<T> Reading<T> {
    /// A reading the caller measured.
    #[must_use]
    pub const fn known(value: T) -> Self {
        Self { value: Some(value) }
    }

    /// A reading that did not arrive, because the store could not be read.
    #[must_use]
    pub const fn unread() -> Self {
        Self { value: None }
    }

    /// The measured value, or `None` when the reading is unread.
    #[must_use]
    pub fn value(&self) -> Option<&T> {
        self.value.as_ref()
    }

    /// Whether a value arrived.
    #[must_use]
    pub const fn is_known(&self) -> bool {
        self.value.is_some()
    }

    /// Whether the store did not answer.
    #[must_use]
    pub const fn is_unread(&self) -> bool {
        self.value.is_none()
    }

    /// Carry the value forward under another type, leaving an unread reading unread.
    #[must_use]
    pub fn map<U>(self, f: impl FnOnce(T) -> U) -> Reading<U> {
        Reading {
            value: self.value.map(f),
        }
    }
}

impl<T> Default for Reading<T> {
    /// Unread: the caller has not said, and a caller who has not said is refused.
    fn default() -> Self {
        Self::unread()
    }
}

impl<T: fmt::Display> fmt::Display for Reading<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.value {
            Some(value) => write!(f, "known {value}"),
            None => f.write_str("unread"),
        }
    }
}

/// When the last action in a scope was taken, as the caller measured it.
///
/// Three states, and they are three different facts: nothing has ever been recorded here
/// ([`LastAction::Never`]), something was recorded at an instant ([`LastAction::At`]), or the store
/// did not answer at all (a [`Reading`] that is unread). Collapsing the third into the first is the
/// mistake this crate exists to refuse - an unread cooldown is not a cooldown that never ran.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LastAction {
    /// The caller looked, and the scope holds no action. A measurement, not a gap.
    Never,
    /// An action was taken at this instant, in seconds on the caller's clock.
    At(u64),
}

impl LastAction {
    /// The instant, if one was recorded.
    #[must_use]
    pub const fn instant(self) -> Option<u64> {
        match self {
            Self::Never => None,
            Self::At(instant) => Some(instant),
        }
    }
}

impl fmt::Display for LastAction {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Never => f.write_str("never"),
            Self::At(instant) => write!(f, "at {instant}"),
        }
    }
}
