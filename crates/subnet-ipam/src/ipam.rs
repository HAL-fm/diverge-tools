//! The allocator: one block per tenancy, a reserved range it never hands out, and stats.

use std::net::Ipv4Addr;

use crate::IpamError;
use crate::cidr::Block;
use crate::stats::{SubnetStats, round_percentage};

/// The pool a tenancy gets when the caller names none, as the reference's own default.
pub const DEFAULT_SUBNET_CIDR: &str = "10.200.0.0/20";

/// The number of leading host addresses reserved for infrastructure when the caller names none.
pub const DEFAULT_RESERVED_INFRASTRUCTURE_COUNT: u32 = 10;

/// One tenancy's IPv4 pool.
///
/// The allocator holds no addresses of its own: the tenancy's allocated set arrives on every call,
/// so the crate never becomes the source of truth and two callers cannot diverge by holding stale
/// copies. The pool is fixed at construction - a canonical block, a reserved infrastructure range,
/// and the usable host count derived from both.
///
/// # The ordering rule
///
/// **The order of the allocated set never reaches a decision.** Every entry point sorts the slice
/// it is given into ascending numeric address order and drops repeats before it looks at anything,
/// so allocation and statistics are functions of the *set* of allocated addresses and of nothing
/// else. Feeds the same set in ascending, descending, or any other order and the answer is
/// identical, which is what makes a plan reproducible across runs and across machines.
///
/// This is where the crate is deliberately stricter than its reference, whose allocated set is a
/// hash-ordered collection: any answer that depended on walking it would differ between runs. The
/// crate does not depend on walking it, and `tests/determinism.rs` proves it over several orders.
///
/// # The reserved range
///
/// The reserved infrastructure range is the first `reserved_infrastructure_count` addresses of the
/// host walk, in ascending order, starting at the first host. Allocation skips it entirely and a
/// preferred address inside it is refused; the range's ends are available from
/// [`SubnetIpam::reserved_range`]. An infrastructure address that a caller reports as allocated is
/// still counted by [`SubnetIpam::stats`], because the set is the record of what is in use.
///
/// # Preferred addresses
///
/// A preferred address is honoured only when all four hold: it is inside the block, it is neither
/// the network nor the broadcast address, it is outside the reserved range, and it is not in the
/// allocated set. Each failure is a distinct [`IpamError`], and none of them falls back to the next
/// free address: a caller that asked for an address gets that address or a reason.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SubnetIpam {
    /// The masked block.
    block: Block,
    /// The canonical text of the block, kept so a refusal can name it.
    text: String,
    /// How many leading hosts are reserved for infrastructure.
    reserved: u32,
    /// Hosts allocation may hand out: the host walk less the reserved range.
    total_usable: u64,
}

impl Default for SubnetIpam {
    fn default() -> Self {
        // The default pool is a constant of this crate, built from parts rather than parsed, so the
        // default construction has no failure path and no fallback arm.
        Self::assemble(
            Block::new(Ipv4Addr::new(10, 200, 0, 0), 20),
            DEFAULT_RESERVED_INFRASTRUCTURE_COUNT,
        )
    }
}

impl SubnetIpam {
    /// A pool over `cidr`, reserving the first `reserved_infrastructure_count` hosts.
    ///
    /// # Errors
    ///
    /// [`IpamError::InvalidCidr`] when `cidr` is not an IPv4 block this crate can read.
    pub fn new(cidr: &str, reserved_infrastructure_count: u32) -> Result<Self, IpamError> {
        let block = Block::parse(cidr)?;
        Ok(Self::assemble(block, reserved_infrastructure_count))
    }

    /// Build the pool from an already-masked block.
    fn assemble(block: Block, reserved_infrastructure_count: u32) -> Self {
        let hosts = block.total_addresses().saturating_sub(2);
        Self {
            block,
            text: block.text(),
            reserved: reserved_infrastructure_count,
            total_usable: hosts.saturating_sub(u64::from(reserved_infrastructure_count)),
        }
    }

    /// Allocate the lowest free host address.
    ///
    /// The search starts at the first host after the reserved range and walks upwards in numeric
    /// order, so the answer is the smallest usable address the allocated set does not hold. The
    /// caller's order of `allocated` is irrelevant; repeats in it are counted once.
    ///
    /// # Errors
    ///
    /// [`IpamError::SubnetExhausted`] when every usable host is already allocated, carrying the
    /// statistics at the moment of refusal.
    pub fn allocate(&self, allocated: &[Ipv4Addr]) -> Result<Ipv4Addr, IpamError> {
        let used = ordered(allocated);
        let (first, last) = self.block.host_range();
        let start = u64::from(first.to_bits()) + u64::from(self.reserved);
        if start > u64::from(last.to_bits()) {
            return Err(self.exhausted(&used));
        }

        // The smallest candidate not in the set: walk the sorted set once, advancing the candidate
        // only while it is exactly what the set holds. This is the sequential walk's answer without
        // walking a pool of up to four billion addresses.
        let mut candidate = start;
        for address in &used {
            let value = u64::from(address.to_bits());
            if value < candidate {
                continue;
            }
            if value == candidate {
                candidate += 1;
            } else {
                break;
            }
        }

        if candidate <= u64::from(last.to_bits()) {
            // Bounded by `last`, which is a `u32`.
            Ok(Ipv4Addr::from_bits(candidate as u32))
        } else {
            Err(self.exhausted(&used))
        }
    }

    /// Allocate `preferred` if it is free and usable, or refuse with the reason it is not.
    ///
    /// The checks run in the reference's order, because the first reason is the one a caller reads:
    /// outside the block, then network or broadcast address, then inside the reserved range, then
    /// already allocated.
    ///
    /// # Errors
    ///
    /// [`IpamError::PreferredOutsideSubnet`], [`IpamError::PreferredNetworkOrBroadcast`],
    /// [`IpamError::PreferredReserved`], or [`IpamError::PreferredAlreadyAllocated`].
    pub fn allocate_preferred(
        &self,
        allocated: &[Ipv4Addr],
        preferred: Ipv4Addr,
    ) -> Result<Ipv4Addr, IpamError> {
        if !self.block.contains(preferred) {
            return Err(IpamError::PreferredOutsideSubnet {
                preferred,
                subnet: self.text.clone(),
            });
        }
        if preferred == self.block.network() || preferred == self.block.broadcast() {
            return Err(IpamError::PreferredNetworkOrBroadcast { preferred });
        }
        if self.is_reserved(preferred) {
            return Err(IpamError::PreferredReserved {
                preferred,
                reserved_count: self.reserved,
            });
        }
        let used = ordered(allocated);
        if used.binary_search(&preferred).is_ok() {
            return Err(IpamError::PreferredAlreadyAllocated { preferred });
        }
        Ok(preferred)
    }

    /// The block's utilisation, computed from the allocated set.
    ///
    /// Only distinct addresses inside the block are counted, and the caller's order of `allocated`
    /// is irrelevant.
    #[must_use]
    pub fn stats(&self, allocated: &[Ipv4Addr]) -> SubnetStats {
        self.stats_of(&ordered(allocated))
    }

    /// The statistics of an already sorted, deduplicated set.
    fn stats_of(&self, used: &[Ipv4Addr]) -> SubnetStats {
        let allocated_hosts = used
            .iter()
            .filter(|address| self.block.contains(**address))
            .count() as u64;
        let available_hosts = self.total_usable.saturating_sub(allocated_hosts);
        let utilization_percentage = if self.total_usable > 0 {
            round_percentage(allocated_hosts as f64 / self.total_usable as f64 * 100.0)
        } else {
            100.0
        };
        SubnetStats {
            subnet_cidr: self.text.clone(),
            total_addresses: self.block.total_addresses(),
            reserved_infrastructure_count: self.reserved,
            total_usable_hosts: self.total_usable,
            allocated_hosts,
            available_hosts,
            utilization_percentage,
        }
    }

    /// The refusal for a pool with nothing left in it, carrying the figures at that moment.
    fn exhausted(&self, used: &[Ipv4Addr]) -> IpamError {
        IpamError::SubnetExhausted(self.stats_of(used))
    }

    /// The canonical text of the block, `<network>/<prefix>`.
    #[must_use]
    pub fn subnet_cidr(&self) -> &str {
        &self.text
    }

    /// The masked network address.
    #[must_use]
    pub const fn network_address(&self) -> Ipv4Addr {
        self.block.network()
    }

    /// The last address of the block.
    #[must_use]
    pub const fn broadcast_address(&self) -> Ipv4Addr {
        self.block.broadcast()
    }

    /// The number of leading network bits.
    #[must_use]
    pub const fn prefix_len(&self) -> u8 {
        self.block.prefix_len()
    }

    /// How many leading hosts allocation never hands out.
    #[must_use]
    pub const fn reserved_infrastructure_count(&self) -> u32 {
        self.reserved
    }

    /// How many hosts allocation may hand out.
    #[must_use]
    pub const fn total_usable_hosts(&self) -> u64 {
        self.total_usable
    }

    /// Whether the block holds the address, end addresses included.
    #[must_use]
    pub const fn contains(&self, address: Ipv4Addr) -> bool {
        self.block.contains(address)
    }

    /// Whether the address is inside the reserved infrastructure range.
    #[must_use]
    pub fn is_reserved(&self, address: Ipv4Addr) -> bool {
        if self.reserved == 0 {
            return false;
        }
        let (first, last) = self.block.host_range();
        let (first, last, value) = (first.to_bits(), last.to_bits(), address.to_bits());
        if value < first || value > last {
            return false;
        }
        u64::from(value - first) < u64::from(self.reserved)
    }

    /// The first and last reserved host address, or `None` when nothing is reserved.
    ///
    /// A reservation longer than the host walk is reported as the walk: the range never names an
    /// address outside the pool.
    #[must_use]
    pub fn reserved_range(&self) -> Option<(Ipv4Addr, Ipv4Addr)> {
        if self.reserved == 0 {
            return None;
        }
        let (first, last) = self.block.host_range();
        let start = u64::from(first.to_bits());
        let end = start + u64::from(self.reserved) - 1;
        let last = u64::from(last.to_bits());
        // `start` is a host address, so `end` is at least `start` and at most just past the pool.
        Some((first, Ipv4Addr::from_bits(end.min(last) as u32)))
    }
}

/// The allocated set in ascending numeric order, with repeats dropped.
///
/// This is the crate's one ordering rule. Sorting here rather than trusting the caller is what makes
/// allocation and statistics independent of how the set was assembled.
fn ordered(allocated: &[Ipv4Addr]) -> Vec<Ipv4Addr> {
    let mut used = allocated.to_vec();
    used.sort_unstable();
    used.dedup();
    used
}
