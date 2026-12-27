//! One entry in the pool a draw picks from.

/// An item the pool offers.
///
/// `id` is the item's identity and the only field the canonical order and the duplicate rule read.
/// `tier` must be in the draw's vocabulary. `revision` is the item's revision when the pool was
/// read; it is copied onto every pick, so a draw records what it drew, not what the item became.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    /// The item's identifier. Unique within the pool; a repeated id is refused.
    pub id: u64,
    /// The item's tier, as the pool declares it.
    pub tier: String,
    /// The item's revision when the pool was read.
    pub revision: u64,
}

impl Item {
    /// An item at one id, tier and revision.
    #[must_use]
    pub fn new(id: u64, tier: impl Into<String>, revision: u64) -> Self {
        Self {
            id,
            tier: tier.into(),
            revision,
        }
    }
}
