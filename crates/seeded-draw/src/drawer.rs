//! The algorithm: the stream, the canonical pool order, the used set, and verification.
//!
//! Nothing here reads a clock, the environment, a socket or a random source. The seed is the only
//! entropy and it is the caller's.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use sha2::{Digest, Sha256};

use crate::draw::{Draw, Pick};
use crate::item::Item;
use crate::odds::Odds;
use crate::refusal::Refusal;
use crate::tier::TierSet;

/// The algorithm version this crate implements, and the only one it will verify.
///
/// Version 1 is byte-compatible with the reference: the same seed, collection, slot number and
/// candidate order give the same pick.
pub const ALGORITHM_VERSION: u32 = 1;

/// The largest draw a [`Drawer`] takes unless the caller raises the bound.
///
/// The source schema caps a draw at 30 picks. The reference implementation had no bound at all, so a
/// slot count of a million with duplicates allowed produced a million picks; the bound is checked
/// before anything is allocated.
pub const DEFAULT_MAX_DRAW_SIZE: u64 = 30;

/// The field delimiter of the version 1 stream preimage.
const DELIMITER: char = '|';

/// `hex(SHA-256(seed))`: the commitment a draw carries in place of its seed.
///
/// A caller holding the seed can confirm a published draw's `seed_hash` is its own without the draw
/// ever carrying the seed.
#[must_use]
pub fn hash_seed(seed: &str) -> String {
    hex(&Sha256::digest(seed.as_bytes()))
}

/// The stream value for one slot: the first 8 bytes of `SHA-256(seed|collection|slot)`, big-endian.
///
/// `slot` counts from 0 across the whole draw. This is a public function because a draw has to be
/// reproducible by a party that did not take it, and because the version 1 values are pinned as
/// reference vectors.
///
/// # Refusals
///
/// [`Refusal::NoSeed`] for an empty seed, and [`Refusal::AmbiguousStream`] when either input
/// contains `|`: the preimage is delimiter-joined, so `seed = "a|b"` with `collection = "c"` and
/// `seed = "a"` with `collection = "b|c"` would share one stream. Version 1 stays byte-compatible
/// with the reference by refusing those inputs rather than by inventing a second encoding under the
/// same version; a length-prefixed preimage, if it is ever wanted, is a later algorithm version.
pub fn stream_value(seed: &str, collection: &str, slot: u64) -> Result<u64, Refusal> {
    check_seed(seed)?;
    check_delimiter(seed, collection)?;
    Ok(slot_value(seed, collection, slot))
}

/// A draw machine: a tier vocabulary, a size bound, and the two operations over them.
///
/// [`generate`](Drawer::generate) takes a draw and [`verify`](Drawer::verify) re-derives one and
/// voids it on any disagreement. Holding the vocabulary and the bound in one value keeps them from
/// drifting apart between the draw and its verification.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Drawer {
    tiers: TierSet,
    max_draw_size: u64,
}

impl Drawer {
    /// A drawer over `tiers`, with the default size bound [`DEFAULT_MAX_DRAW_SIZE`].
    #[must_use]
    pub fn new(tiers: TierSet) -> Self {
        Self {
            tiers,
            max_draw_size: DEFAULT_MAX_DRAW_SIZE,
        }
    }

    /// The same drawer with a different bound on the declared total.
    ///
    /// A bound of 0 refuses every draw, which is coherent: a draw of zero picks is refused anyway.
    #[must_use]
    pub fn with_max_draw_size(mut self, max_draw_size: u64) -> Self {
        self.max_draw_size = max_draw_size;
        self
    }

    /// The bound this drawer holds a declared total to.
    #[must_use]
    pub fn max_draw_size(&self) -> u64 {
        self.max_draw_size
    }

    /// The tier vocabulary this drawer draws against.
    #[must_use]
    pub fn tiers(&self) -> &TierSet {
        &self.tiers
    }

    /// Take a draw: a pure function of the collection, the seed, the algorithm version and the pool.
    ///
    /// The order the pool arrives in does not matter; the order it is used in does, and it is the
    /// canonical one (ascending item id). See the crate docs for the exact rule.
    ///
    /// # Refusals
    ///
    /// [`Refusal::NoSeed`], [`Refusal::AmbiguousStream`], [`Refusal::OddsInvalid`],
    /// [`Refusal::DrawTooLarge`], [`Refusal::DuplicateItem`], [`Refusal::UnknownTier`] and
    /// [`Refusal::PoolEmpty`]. Which one wins is fixed: the seed, then the preimage, then the
    /// declaration, then the pool in ascending item-id order, then the slots in declared order. No
    /// verdict depends on the order the pool arrived in.
    pub fn generate(
        &self,
        collection: &str,
        odds: &Odds,
        pool: &[Item],
        seed: &str,
    ) -> Result<Draw, Refusal> {
        check_seed(seed)?;
        check_delimiter(seed, collection)?;
        odds.declared_total(self.max_draw_size)?;

        // Order is part of the algorithm. A pool handed back in a different order (a row updated, a
        // table rewritten) must not change the draw, so it is put in canonical order before
        // anything is picked.
        let mut ordered: Vec<&Item> = pool.iter().collect();
        ordered.sort_by_key(|item| item.id);

        let mut by_tier: BTreeMap<&str, Vec<&Item>> = BTreeMap::new();
        let mut seen: BTreeSet<u64> = BTreeSet::new();
        for item in &ordered {
            if !seen.insert(item.id) {
                return Err(Refusal::DuplicateItem { id: item.id });
            }
            if !self.tiers.contains(&item.tier) {
                return Err(Refusal::UnknownTier {
                    tier: item.tier.clone(),
                });
            }
            by_tier.entry(item.tier.as_str()).or_default().push(item);
        }

        // A slot naming a tier outside the vocabulary is a fault in the declaration, reported as
        // `unknown-tier`; a declared tier with no items is `pool-empty`.
        for slot in &odds.slots {
            if !self.tiers.contains(&slot.tier) {
                return Err(Refusal::UnknownTier {
                    tier: slot.tier.clone(),
                });
            }
        }

        let mut picks: Vec<Pick> = Vec::new();
        let mut used: BTreeSet<u64> = BTreeSet::new();
        let mut slot_no: u64 = 0;
        for slot in &odds.slots {
            let count = slot.checked_count()?;
            let candidates = by_tier
                .get(slot.tier.as_str())
                .ok_or_else(|| Refusal::PoolEmpty {
                    tier: slot.tier.clone(),
                })?;
            if candidates.is_empty() {
                return Err(Refusal::PoolEmpty {
                    tier: slot.tier.clone(),
                });
            }
            for _ in 0..count {
                // The used set spans the whole draw, across slots. Without duplicates, candidates
                // are the tier's items not yet used; with them, the whole tier.
                let available: Vec<&Item> = if slot.allow_duplicates {
                    candidates.clone()
                } else {
                    candidates
                        .iter()
                        .copied()
                        .filter(|item| !used.contains(&item.id))
                        .collect()
                };
                let value = slot_value(seed, collection, slot_no);
                let chosen = choose(&available, value, &slot.tier)?;
                picks.push(Pick::new(
                    slot_no,
                    chosen.id,
                    chosen.revision,
                    chosen.tier.clone(),
                ));
                used.insert(chosen.id);
                slot_no = slot_no.checked_add(1).ok_or_else(|| Refusal::OddsInvalid {
                    detail: "the slot number overflowed u64".to_owned(),
                })?;
            }
        }

        Ok(Draw {
            collection: collection.to_owned(),
            seed: seed.to_owned(),
            seed_hash: hash_seed(seed),
            algorithm_version: ALGORITHM_VERSION,
            picks,
        })
    }

    /// Re-derive `draw` from its inputs and say whether it holds.
    ///
    /// The comparison is structured: the collection, the seed hash, the algorithm version and the
    /// picks are compared by value, so no rendering can make two different draws look equal. A
    /// stored algorithm version this crate does not implement is invalid, and so is a pool or
    /// declaration the re-derivation refuses.
    #[must_use]
    pub fn verify(&self, draw: &Draw, odds: &Odds, pool: &[Item]) -> bool {
        if draw.algorithm_version != ALGORITHM_VERSION {
            return false;
        }
        let Ok(again) = self.generate(&draw.collection, odds, pool, draw.seed()) else {
            return false;
        };
        draw.collection == again.collection
            && draw.algorithm_version == again.algorithm_version
            && draw.seed_hash == again.seed_hash
            && draw.picks == again.picks
    }
}

/// Refuse an empty seed. The type makes an absent one unrepresentable, so this is the case the
/// reference caught as `None` as well as the empty string.
fn check_seed(seed: &str) -> Result<(), Refusal> {
    if seed.is_empty() {
        return Err(Refusal::NoSeed);
    }
    Ok(())
}

/// Refuse a seed or collection carrying the preimage delimiter, which would make the preimage
/// ambiguous.
fn check_delimiter(seed: &str, collection: &str) -> Result<(), Refusal> {
    if seed.contains(DELIMITER) {
        return Err(Refusal::AmbiguousStream { field: "seed" });
    }
    if collection.contains(DELIMITER) {
        return Err(Refusal::AmbiguousStream {
            field: "collection",
        });
    }
    Ok(())
}

/// The version 1 slot value. The preimage is checked for ambiguity by every caller first.
fn slot_value(seed: &str, collection: &str, slot: u64) -> u64 {
    let mut preimage = String::with_capacity(seed.len() + collection.len() + 21);
    preimage.push_str(seed);
    preimage.push(DELIMITER);
    preimage.push_str(collection);
    preimage.push(DELIMITER);
    preimage.push_str(&slot.to_string());

    let digest: [u8; 32] = Sha256::digest(preimage.as_bytes()).into();
    // A slice pattern over a 32-byte array: total at compile time, so there is no index to be out
    // of bounds.
    let [b0, b1, b2, b3, b4, b5, b6, b7, ..] = digest;
    u64::from_be_bytes([b0, b1, b2, b3, b4, b5, b6, b7])
}

/// Pick `available[value % len]`, in the candidate order it is given.
///
/// The modulo is biased when the candidate count does not divide 2^64: the first `2^64 % len`
/// candidates are reachable by one more value than the rest. That bias is part of algorithm version
/// 1 and is kept, because changing it would change every draw ever taken.
fn choose<'a>(available: &[&'a Item], value: u64, tier: &str) -> Result<&'a Item, Refusal> {
    let span = u64::try_from(available.len()).map_err(|_| Refusal::OddsInvalid {
        detail: format!("the candidate count at tier {tier:?} does not fit in u64"),
    })?;
    if span == 0 {
        return Err(Refusal::PoolEmpty {
            tier: tier.to_owned(),
        });
    }
    let offset = usize::try_from(value % span).map_err(|_| Refusal::OddsInvalid {
        detail: format!("the pick offset at tier {tier:?} does not fit in usize"),
    })?;
    available
        .get(offset)
        .copied()
        .ok_or_else(|| Refusal::OddsInvalid {
            detail: format!("the pick offset at tier {tier:?} is outside the candidate list"),
        })
}

/// Lower-case hex, one byte at a time.
fn hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().saturating_mul(2));
    for byte in bytes {
        // Writing into a String cannot fail; the result is discarded rather than unwrapped.
        let _ = write!(out, "{byte:02x}");
    }
    out
}
