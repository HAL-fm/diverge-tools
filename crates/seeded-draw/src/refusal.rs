//! Why a draw was not taken.

use std::fmt;

/// A reason a draw was refused.
///
/// Each variant carries a stable [`code`](Refusal::code), which is the string a consumer routes on.
/// The codes are the reference's, hyphenated as it wrote them, so a caller moving from the reference
/// keeps the same strings; `no-seed` and `odds-invalid` are exactly the two it pinned.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// The seed is absent or empty. A draw is never taken from ambient randomness, so there is no
    /// fallback: this is the whole point of the crate.
    NoSeed,
    /// The seed or the collection contains the field delimiter `|`, so the stream preimage would be
    /// ambiguous: `a|b` with `c` and `a` with `b|c` would share one stream.
    ///
    /// `field` is `"seed"` or `"collection"`.
    AmbiguousStream {
        /// Which input carried the delimiter.
        field: &'static str,
    },
    /// The declared slot list, a slot count, a declared draw size, or the arithmetic over them does
    /// not describe a draw.
    OddsInvalid {
        /// What is wrong with the declaration.
        detail: String,
    },
    /// The declared draw size is above the configured bound, refused before anything is allocated.
    DrawTooLarge {
        /// The declared total: the sum of the slot counts.
        total: u64,
        /// The bound this draw was held to.
        max: u64,
    },
    /// Two pool entries carry the same item id. With duplicates disallowed the second entry would be
    /// unreachable once the first was used, so the pool is ambiguous and is refused.
    DuplicateItem {
        /// The repeated id.
        id: u64,
    },
    /// A tier is not in the declared vocabulary. Reported for a pool item and for a slot alike: an
    /// undeclared tier is a fault in the declaration, not an empty pool.
    UnknownTier {
        /// The tier that was not declared.
        tier: String,
    },
    /// A declared tier has no items, either because the pool holds none or because duplicates are
    /// disallowed and every item of that tier is already used.
    PoolEmpty {
        /// The declared tier that ran out.
        tier: String,
    },
    /// The tier vocabulary itself is not usable: empty, or naming one tier twice.
    TierVocabularyInvalid {
        /// What is wrong with the vocabulary.
        detail: String,
    },
}

impl Refusal {
    /// A stable code for this refusal.
    ///
    /// These strings do not change within a major version; a new refusal gets a new code.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::NoSeed => "no-seed",
            Self::AmbiguousStream { .. } => "stream-ambiguous",
            Self::OddsInvalid { .. } => "odds-invalid",
            Self::DrawTooLarge { .. } => "draw-too-large",
            Self::DuplicateItem { .. } => "duplicate-item",
            Self::UnknownTier { .. } => "unknown-tier",
            Self::PoolEmpty { .. } => "pool-empty",
            Self::TierVocabularyInvalid { .. } => "tier-invalid",
        }
    }

    /// The detail this refusal carries, rendered for a log line.
    #[must_use]
    pub fn detail(&self) -> String {
        match self {
            Self::NoSeed => "a draw is never taken from ambient randomness".to_owned(),
            Self::AmbiguousStream { field } => {
                format!(
                    "{field} contains the field delimiter '|', so the stream preimage is ambiguous"
                )
            }
            Self::OddsInvalid { detail } => detail.clone(),
            Self::DrawTooLarge { total, max } => {
                format!("the declared draw size {total} is above the bound {max}")
            }
            Self::DuplicateItem { id } => {
                format!("item {id} appears more than once in the pool")
            }
            Self::UnknownTier { tier } => {
                format!("tier {tier:?} is not in the declared vocabulary")
            }
            Self::PoolEmpty { tier } => format!("no items of tier {tier:?} are available"),
            Self::TierVocabularyInvalid { detail } => detail.clone(),
        }
    }
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code(), self.detail())
    }
}

impl std::error::Error for Refusal {}
