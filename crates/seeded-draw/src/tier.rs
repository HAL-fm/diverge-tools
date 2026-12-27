//! The tier vocabulary: caller-declared data with an order, never a constant in the algorithm.

use crate::Refusal;

/// The tier names a draw starts from when the caller declares none: the four generic names.
///
/// The names are product vocabulary, not algorithm: a caller drawing against its own tiers builds a
/// [`TierSet`] from its own list and the draw behaves identically.
pub const DEFAULT_TIERS: &[&str] = &["common", "uncommon", "rare", "mythic"];

/// The tiers a draw may name, in the order the caller declared them.
///
/// The order is the caller's and is kept as declared, so a rendering of the vocabulary is stable.
/// Membership is exact: `Rare` and `rare` are different tiers, and a tier the set does not name is
/// refused rather than defaulted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TierSet {
    tiers: Vec<String>,
}

impl TierSet {
    /// Build a vocabulary from the caller's names, refusing one that cannot describe a draw.
    ///
    /// Refused with [`Refusal::TierVocabularyInvalid`] (`tier-invalid`): an empty list, an empty
    /// name, or a name declared twice.
    pub fn new(names: &[&str]) -> Result<Self, Refusal> {
        if names.is_empty() {
            return Err(Refusal::TierVocabularyInvalid {
                detail: "the tier vocabulary is empty".to_owned(),
            });
        }
        let mut tiers: Vec<String> = Vec::with_capacity(names.len());
        for name in names {
            if name.is_empty() {
                return Err(Refusal::TierVocabularyInvalid {
                    detail: "the tier vocabulary contains an empty name".to_owned(),
                });
            }
            if tiers.iter().any(|known| known == name) {
                return Err(Refusal::TierVocabularyInvalid {
                    detail: format!("tier {name:?} is declared twice"),
                });
            }
            tiers.push((*name).to_owned());
        }
        Ok(Self { tiers })
    }

    /// The four generic names, [`DEFAULT_TIERS`].
    ///
    /// This is the one constructor that does not validate, because it ships its own literals: they
    /// are non-empty and distinct, and `tests/gotchas.rs` walks them through [`TierSet::new`] so a
    /// malformed default fails the suite instead of a caller's run.
    #[must_use]
    pub fn default_tiers() -> Self {
        Self {
            tiers: DEFAULT_TIERS
                .iter()
                .map(|name| (*name).to_owned())
                .collect(),
        }
    }

    /// Whether this vocabulary declares `tier`, exactly.
    #[must_use]
    pub fn contains(&self, tier: &str) -> bool {
        self.tiers.iter().any(|known| known == tier)
    }

    /// The names, in declared order.
    #[must_use]
    pub fn names(&self) -> &[String] {
        &self.tiers
    }

    /// How many tiers the vocabulary declares. A vocabulary is never empty, so this is at least one.
    #[must_use]
    pub fn len(&self) -> usize {
        self.tiers.len()
    }

    /// Whether the vocabulary is empty. Always `false`: a [`TierSet`] cannot be constructed empty.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.tiers.is_empty()
    }
}

impl Default for TierSet {
    fn default() -> Self {
        Self::default_tiers()
    }
}
