//! A pool: one block of addresses, cut into equal slots, addressed by index.
//!
//! A subnet pool is a block and the prefix length of one slot in it. `10.200.0.0/16` cut into
//! `/24` slots holds 256 slots, and index 7 of it is `10.200.7.0/24`. Nothing about that shape is
//! specific to `/16` and `/24`: the count is `2**(slot prefix - block prefix)` computed in `u64`,
//! so a `/0` block cut into `/32` slots holds 4294967296 slots and index 4294967295 of it is
//! `255.255.255.255/32`. A block cut into slots of its own prefix length holds exactly one slot.
//!
//! The index is the only number a ledger stores. The block is derived from it, which is what keeps
//! a tenant's allocation a single integer that a rename, a reordering or a deletion elsewhere
//! cannot move.

use std::fmt;

use crate::Refusal;
use crate::cidr::Cidr;

/// A block cut into equal slots.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pool {
    block: Cidr,
    slot_prefix_len: u8,
}

impl Pool {
    /// A pool from a block and the prefix length of one slot.
    ///
    /// # Errors
    ///
    /// [`Refusal::InvalidPool`] when the slot prefix length is greater than 32, or when it is
    /// shorter than the block's own prefix - a slot cannot be wider than the pool it comes from.
    pub fn new(block: Cidr, slot_prefix_len: u8) -> Result<Self, Refusal> {
        if slot_prefix_len > 32 {
            return Err(Refusal::InvalidPool {
                pool: block.to_string(),
                problem: "a slot prefix length is at most 32",
            });
        }
        if slot_prefix_len < block.prefix_len() {
            return Err(Refusal::InvalidPool {
                pool: block.to_string(),
                problem: "a slot cannot be wider than the block it comes from",
            });
        }
        Ok(Self {
            block,
            slot_prefix_len,
        })
    }

    /// A pool from the block's text and the prefix length of one slot.
    ///
    /// # Errors
    ///
    /// [`Refusal::InvalidPool`] when the text is not a block this crate can read, and for every
    /// reason [`Pool::new`] refuses the shape. The block is named as it arrived.
    pub fn parse(text: &str, slot_prefix_len: u8) -> Result<Self, Refusal> {
        let block = Cidr::parse(text).map_err(|error| Refusal::InvalidPool {
            pool: text.to_owned(),
            problem: match &error {
                Refusal::InvalidCidr { problem, .. } => problem,
                _ => "the block could not be read",
            },
        })?;
        Self::new(block, slot_prefix_len)
    }

    /// The block the slots are cut from.
    #[must_use]
    pub const fn block(&self) -> Cidr {
        self.block
    }

    /// The prefix length of one slot.
    #[must_use]
    pub const fn slot_prefix_len(&self) -> u8 {
        self.slot_prefix_len
    }

    /// How many slots the pool holds, at least one and at most 4294967296.
    #[must_use]
    pub const fn slots(&self) -> u64 {
        1u64 << (self.slot_prefix_len - self.block.prefix_len())
    }

    /// The number of addresses in one slot.
    #[must_use]
    pub const fn slot_size(&self) -> u64 {
        1u64 << (32 - self.slot_prefix_len)
    }

    /// The block of one slot.
    ///
    /// The index is a `u64` because the last slot of a `/0` pool cut into `/32` slots is
    /// 4294967295 and the index one past it is 4294967296, which no `u32` can hold. Every index the
    /// pool issues fits a `u32`; only the refusal boundary does not.
    ///
    /// # Errors
    ///
    /// [`Refusal::PoolExhausted`] when the index is at or past [`Pool::slots`]; the refusal names
    /// the pool and its size rather than wrapping the index around.
    pub fn slot(&self, index: u64) -> Result<Cidr, Refusal> {
        if index >= self.slots() {
            return Err(self.exhausted());
        }
        // The index is inside the pool, so the offset cannot carry the address past the block's
        // end; the arithmetic is done in `u64` and converted, so a pool that somehow did not mask
        // its block is refused rather than wrapped.
        let offset = index * self.slot_size();
        let bits = u64::from(self.block.network().to_bits()) + offset;
        match u32::try_from(bits) {
            Ok(bits) => Cidr::block_of(std::net::Ipv4Addr::from_bits(bits), self.slot_prefix_len),
            Err(_) => Err(Refusal::InvalidPool {
                pool: self.block.to_string(),
                problem: "the slot does not land inside the address space",
            }),
        }
    }

    /// The index of a block, when the block is one of this pool's slots.
    ///
    /// The prefix length must be the pool's own, the block must be inside the pool, and its offset
    /// must land on a slot boundary. `10.200.255.0/24` is slot 255 of `10.200.0.0/16`, and
    /// `10.200.0.0/25` is no slot of it at all.
    #[must_use]
    pub fn slot_of(&self, block: Cidr) -> Option<u32> {
        if block.prefix_len() != self.slot_prefix_len {
            return None;
        }
        let base = u64::from(self.block.network().to_bits());
        let bits = u64::from(block.network().to_bits());
        if bits < base {
            return None;
        }
        let offset = bits - base;
        let size = self.slot_size();
        if offset % size != 0 {
            return None;
        }
        let index = offset / size;
        if index >= self.slots() {
            return None;
        }
        u32::try_from(index).ok()
    }

    /// The refusal for a pool with nothing left to issue.
    #[must_use]
    pub fn exhausted(&self) -> Refusal {
        Refusal::PoolExhausted {
            pool: self.block.to_string(),
            slot_prefix_len: self.slot_prefix_len,
            slots: self.slots(),
        }
    }
}

impl fmt::Display for Pool {
    /// `10.200.0.0/16 with 256 slots of /24`, which is how a refusal names the pool.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} with {} slots of /{}",
            self.block,
            self.slots(),
            self.slot_prefix_len
        )
    }
}
