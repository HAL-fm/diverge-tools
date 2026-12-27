//! The draw and its picks.

use std::fmt;

/// One pick: which slot it filled, what it drew, and the item's revision and tier at draw time.
///
/// `slot` counts from 0 across the whole draw, not from 0 within a slot: it is the third field of the
/// stream preimage, so two picks can never be given the same number by two slots.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pick {
    /// The slot number this pick filled, counting from 0 across the whole draw.
    pub slot: u64,
    /// The id of the item drawn.
    pub item_id: u64,
    /// The item's revision when the draw was taken.
    pub revision: u64,
    /// The item's tier.
    pub tier: String,
}

impl Pick {
    /// A pick of one item into one slot.
    #[must_use]
    pub fn new(slot: u64, item_id: u64, revision: u64, tier: impl Into<String>) -> Self {
        Self {
            slot,
            item_id,
            revision,
            tier: tier.into(),
        }
    }
}

/// A completed draw: the collection and seed it was taken from, and the picks in slot order.
///
/// The seed is carried so the draw can be re-derived, and it is never rendered: [`fmt::Debug`] shows
/// `seed_hash`, which is `hex(SHA-256(seed))`. A published draw therefore commits to its seed
/// without revealing it, and the holder of the seed can show the commitment is theirs.
#[derive(Clone, PartialEq, Eq)]
pub struct Draw {
    pub(crate) collection: String,
    pub(crate) seed: String,
    pub(crate) seed_hash: String,
    pub(crate) algorithm_version: u32,
    pub(crate) picks: Vec<Pick>,
}

impl Draw {
    /// Rebuild a draw from stored fields, including the seed it was taken from.
    ///
    /// A draw is a value, so a stored one is read back rather than re-generated and compared by its
    /// rendering. Nothing here is trusted: [`Drawer::verify`](crate::Drawer::verify) re-derives the
    /// draw from its inputs and voids it on any disagreement, so a `from_parts` draw that disagrees
    /// with its own inputs is exactly what verification is for.
    #[must_use]
    pub fn from_parts(
        collection: impl Into<String>,
        seed: impl Into<String>,
        seed_hash: impl Into<String>,
        algorithm_version: u32,
        picks: Vec<Pick>,
    ) -> Self {
        Self {
            collection: collection.into(),
            seed: seed.into(),
            seed_hash: seed_hash.into(),
            algorithm_version,
            picks,
        }
    }

    /// The collection this draw was taken from.
    #[must_use]
    pub fn collection(&self) -> &str {
        &self.collection
    }

    /// `hex(SHA-256(seed))`: the commitment a published draw carries in place of its seed.
    #[must_use]
    pub fn seed_hash(&self) -> &str {
        &self.seed_hash
    }

    /// The algorithm version the draw was taken with.
    #[must_use]
    pub fn algorithm_version(&self) -> u32 {
        self.algorithm_version
    }

    /// The picks, in slot order.
    #[must_use]
    pub fn picks(&self) -> &[Pick] {
        &self.picks
    }

    /// The seed, for re-derivation only. Never part of a rendering.
    pub(crate) fn seed(&self) -> &str {
        &self.seed
    }
}

impl fmt::Debug for Draw {
    /// Renders the draw without its seed. The seed hash stands in for it.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Draw")
            .field("collection", &self.collection)
            .field("seed_hash", &self.seed_hash)
            .field("algorithm_version", &self.algorithm_version)
            .field("picks", &self.picks)
            .finish()
    }
}
