//! `subnet-ipam` -- deterministic, collision-free IPv4 address allocation for one tenancy.
//!
//! A tenancy gets one IPv4 block. Nodes in it need addresses, and the addresses must not collide,
//! must not land on the block's ends, must leave a range free for whatever the platform runs before
//! any node exists, and must be reproducible: two runs over the same set of allocations have to
//! agree, or a plan cannot be reviewed and a drift report cannot be trusted. This crate does exactly
//! that and nothing else.
//!
//! # The shapes
//!
//! - A [`SubnetIpam`] is one tenancy's pool: a canonical block, a reserved infrastructure range, and
//!   the usable host count derived from both. [`SubnetIpam::new`] parses the block and takes the
//!   reserved count as data; there is no default pool, because a pool this crate chose would be one a
//!   caller could hand out by forgetting to configure anything.
//! - [`SubnetIpam::allocate`] returns the lowest free host address.
//! - [`SubnetIpam::allocate_preferred`] honours a requested address or refuses with the reason.
//! - A [`SubnetStats`] is total addresses, usable hosts, allocated hosts, available hosts and
//!   utilisation, computed from the allocated set.
//! - An [`IpamError`] is the typed refusal, each variant with a stable
//!   [`code`](IpamError::code).
//!
//! The allocated set never lives in this crate. It arrives on every call as a slice of
//! [`Ipv4Addr`], which keeps the crate free of a store seam, a clock and a lock, and keeps the
//! caller's record the only truth.
//!
//! # The ordering rule
//!
//! **The order of the allocated set never reaches a decision.** Every entry point sorts its input
//! into ascending numeric address order and drops repeats before it looks at anything, so allocation
//! and statistics are functions of the *set* of allocated addresses and of nothing else. The same
//! set fed in ascending, descending or any other order produces the identical address and the
//! identical statistics, which is what makes an allocation reproducible across runs and platforms.
//!
//! This is the one place the crate is deliberately stricter than its reference, whose allocated set
//! is a hash-ordered collection: an answer that depended on walking it would vary between runs. The
//! crate never walks the caller's order, and `tests/determinism.rs` proves the invariant over
//! several permutations of one set.
//!
//! # The reserved infrastructure range
//!
//! The reserved range is the first `reserved_infrastructure_count` addresses of the host walk, in
//! ascending numeric order, starting at the first host. Allocation skips it; a preferred address
//! inside it is refused; [`SubnetIpam::reserved_range`] names its ends and
//! [`SubnetIpam::is_reserved`] answers for one address. The range is a count rather than a list of
//! addresses, so it is the same range in every pool of the same shape.
//!
//! An infrastructure address reported in the allocated set is still counted by
//! [`SubnetIpam::stats`]: the count is a statement about the set, not a claim about who may use what.
//!
//! # Preferred addresses fail closed
//!
//! A preferred address is honoured only when all four hold:
//!
//! 1. it is inside the block ([`IpamError::PreferredOutsideSubnet`]);
//! 2. it is neither the network nor the broadcast address
//!    ([`IpamError::PreferredNetworkOrBroadcast`]);
//! 3. it is outside the reserved range ([`IpamError::PreferredReserved`]);
//! 4. it is not in the allocated set ([`IpamError::PreferredAlreadyAllocated`]).
//!
//! Each refusal is checked in that order, because the first reason is the one a caller reads. None
//! of them falls back to the next free address: a caller that asked for an address gets that
//! address or a reason, and an address handed out silently in place of one that was asked for is
//! how two nodes end up believing they own the same name.
//!
//! # Exhaustion is typed
//!
//! [`SubnetIpam::allocate`] answers [`IpamError::SubnetExhausted`] rather than an empty result, and
//! the refusal carries the [`SubnetStats`] at the moment it happened: `available_hosts` of zero and
//! a utilisation of 100 percent are readable from the error, so a caller can report capacity without
//! re-deriving it.
//!
//! # No ambient authority
//!
//! No clock, no environment, no socket, no filesystem, no `unsafe`, no dependency outside the
//! standard library. Addresses arrive as [`std::net::Ipv4Addr`] and leave the same way, which is
//! what lets the ported tests run under qemu on arm64 with no network.
//!
//! ```
//! use std::net::Ipv4Addr;
//!
//! use subnet_ipam::{IpamError, SubnetIpam};
//!
//! # fn main() -> Result<(), IpamError> {
//! let ipam = SubnetIpam::new("10.200.0.0/24", 10)?;
//!
//! // The first ten hosts are reserved, so the first allocation is the eleventh.
//! let first = ipam.allocate(&[])?;
//! assert_eq!(first, Ipv4Addr::new(10, 200, 0, 11));
//!
//! // The allocated set is the caller's, and its order does not matter.
//! let taken = [Ipv4Addr::new(10, 200, 0, 12), first];
//! assert_eq!(ipam.allocate(&taken)?, Ipv4Addr::new(10, 200, 0, 13));
//!
//! // A preferred address is honoured when it is free.
//! let wanted = Ipv4Addr::new(10, 200, 0, 55);
//! assert_eq!(ipam.allocate_preferred(&taken, wanted)?, wanted);
//!
//! // One inside the reserved range is refused with a coded reason.
//! let refused = ipam.allocate_preferred(&taken, Ipv4Addr::new(10, 200, 0, 5));
//! assert_eq!(refused.err().map(|error| error.code()), Some("preferred_reserved"));
//!
//! // The figures come from the set, not from a counter this crate keeps.
//! let stats = ipam.stats(&taken);
//! assert_eq!(stats.total_usable_hosts, 244);
//! assert_eq!(stats.allocated_hosts, 2);
//! assert_eq!(stats.available_hosts, 242);
//! # Ok(())
//! # }
//! ```

#![deny(missing_docs)]

use std::fmt;
use std::net::Ipv4Addr;

mod cidr;
mod ipam;
mod stats;

pub use ipam::SubnetIpam;
pub use stats::SubnetStats;

/// Why an operation on a subnet was refused.
///
/// Every variant carries a stable [`code`](Self::code): a refusal is read by a caller that has to
/// route it - report capacity, ask a person, pick another address - and a code that moves between
/// releases is a routing table that silently stops working. A new refusal gets a new code; none is
/// renamed.
///
/// A refusal means nothing was allocated, so the caller has no permission to act on the address it
/// asked about.
#[derive(Debug, Clone, PartialEq)]
pub enum IpamError {
    /// The pool's CIDR text was not an IPv4 block this crate can read.
    InvalidCidr {
        /// The text as it arrived, untrimmed.
        cidr: String,
        /// The first thing wrong with it.
        problem: &'static str,
    },
    /// The preferred address is outside the tenancy's block.
    PreferredOutsideSubnet {
        /// The address that was asked for.
        preferred: Ipv4Addr,
        /// The block, in canonical form.
        subnet: String,
    },
    /// The preferred address is the block's network or broadcast address.
    PreferredNetworkOrBroadcast {
        /// The address that was asked for.
        preferred: Ipv4Addr,
    },
    /// The preferred address falls inside the reserved infrastructure range.
    PreferredReserved {
        /// The address that was asked for.
        preferred: Ipv4Addr,
        /// How many leading hosts are reserved.
        reserved_count: u32,
    },
    /// The preferred address is already in the allocated set.
    PreferredAlreadyAllocated {
        /// The address that was asked for.
        preferred: Ipv4Addr,
    },
    /// The block has no free host left, with the figures at the moment of refusal.
    SubnetExhausted(SubnetStats),
}

impl IpamError {
    /// A stable code for this refusal.
    ///
    /// A consumer routes on this string and a log line carries it. It does not change between
    /// releases of a minor version.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::InvalidCidr { .. } => "invalid_cidr",
            Self::PreferredOutsideSubnet { .. } => "preferred_outside_subnet",
            Self::PreferredNetworkOrBroadcast { .. } => "preferred_network_or_broadcast",
            Self::PreferredReserved { .. } => "preferred_reserved",
            Self::PreferredAlreadyAllocated { .. } => "preferred_already_allocated",
            Self::SubnetExhausted(_) => "subnet_exhausted",
        }
    }

    /// The statistics of an exhausted block, when this refusal is an exhaustion.
    #[must_use]
    pub const fn stats(&self) -> Option<&SubnetStats> {
        match self {
            Self::SubnetExhausted(stats) => Some(stats),
            _ => None,
        }
    }
}

impl fmt::Display for IpamError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidCidr { cidr, problem } => {
                write!(f, "the subnet CIDR {cidr:?} was refused: {problem}")
            }
            Self::PreferredOutsideSubnet { preferred, subnet } => write!(
                f,
                "preferred IP {preferred} is outside tenant subnet {subnet}; an address is \
                 allocated only from the tenancy's own block"
            ),
            Self::PreferredNetworkOrBroadcast { preferred } => write!(
                f,
                "preferred IP {preferred} is the network or broadcast address of its block, which \
                 names the block rather than a node"
            ),
            Self::PreferredReserved {
                preferred,
                reserved_count,
            } => write!(
                f,
                "preferred IP {preferred} falls within reserved infrastructure range (1-{reserved_count}), \
                 which allocation never hands out"
            ),
            Self::PreferredAlreadyAllocated { preferred } => write!(
                f,
                "preferred IP {preferred} is already allocated to another node"
            ),
            Self::SubnetExhausted(stats) => write!(
                f,
                "tenant subnet {} is completely exhausted: usable capacity {}, allocated {}",
                stats.subnet_cidr, stats.total_usable_hosts, stats.allocated_hosts
            ),
        }
    }
}

impl std::error::Error for IpamError {}
