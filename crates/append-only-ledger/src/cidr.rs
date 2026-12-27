//! IPv4 block arithmetic: reading a block, masking it, and counting what is in it.
//!
//! Everything here works on [`Ipv4Addr`] and integers, so the crate keeps its zero-dependency
//! shape and no address arithmetic hides behind a library. The rules are the ones the reference
//! implementation got from its network library, restated so they can be read without one:
//!
//! - **A block is `<address>/<prefix length>`.** A bare address is its own `/32` block, and a
//!   contiguous dotted netmask in the prefix position (`10.0.0.0/255.255.255.0`) is the number of
//!   leading one bits that mask sets.
//! - **Host bits are refused, not cleared.** `10.0.0.1/24` names an address in a block rather than
//!   the block, and a reader that quietly clears the host bits is guessing which block was meant.
//! - **Surrounding whitespace is refused.** The reference's parser did not trim, so a block with a
//!   space around it was never a block; the crate refuses it rather than repairing it.
//! - **The address count is exact at every prefix length.** `2**(32 - prefix)` is computed in
//!   `u64`, so a `/0` block has 4294967296 addresses, a `/31` has 2 and a `/32` has 1. The mask
//!   shift is guarded at prefix 0 because shifting a `u32` by 32 is a panic in a debug build and a
//!   wrong answer in a release build; `tests/cidr.rs` exercises both ends of that.

use std::fmt;
use std::net::Ipv4Addr;

use crate::Refusal;

/// The number of addresses in a block of that prefix length, from 1 (`/32`) to 4294967296 (`/0`).
///
/// Computed in `u64`, because the count of a `/0` block does not fit anything narrower.
#[must_use]
pub const fn addresses(prefix_len: u8) -> u64 {
    1u64 << (32 - prefix_len)
}

/// The network mask of a prefix length, in host order.
///
/// A prefix length of zero has no one bits at all, and is answered without shifting: a `u32` shift
/// by 32 is undefined behaviour's Rust shape, a panic in a debug build.
#[must_use]
pub const fn mask(prefix_len: u8) -> u32 {
    if prefix_len == 0 {
        0
    } else {
        u32::MAX << (32 - prefix_len)
    }
}

/// A parsed, masked IPv4 block.
///
/// Two blocks are equal when their network address and prefix length are equal, so every spelling
/// of one block - `10.200.0.0/24`, `10.200.0.0/255.255.255.0` - compares equal.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Cidr {
    network: Ipv4Addr,
    prefix_len: u8,
}

impl Cidr {
    /// A block from an already-masked network address and a prefix length of at most 32.
    ///
    /// Crate-private: every caller has already proved the prefix bound, and [`Cidr::block_of`] is
    /// the fallible door for a caller that has not.
    pub(crate) const fn from_parts(network: Ipv4Addr, prefix_len: u8) -> Self {
        Self {
            network,
            prefix_len,
        }
    }

    /// Parse `<address>/<prefix length>`.
    ///
    /// # Errors
    ///
    /// [`Refusal::InvalidCidr`] for an empty text, an address that is not a dotted quad, a prefix
    /// that is neither a decimal number of at most 32 bits nor a contiguous netmask, an empty
    /// prefix position, or an address that carries host bits.
    pub fn parse(text: &str) -> Result<Self, Refusal> {
        if text.is_empty() {
            return Err(refuse(
                text,
                "a block is written as '<address>/<prefix length>'",
            ));
        }
        let (address_text, prefix_text) = match text.split_once('/') {
            Some((address_text, prefix_text)) => (address_text, prefix_text),
            // A bare address is the single-address block, as the reference reads it.
            None => (text, "32"),
        };
        let Ok(address) = address_text.parse::<Ipv4Addr>() else {
            return Err(refuse(
                text,
                "the address must be a dotted quad IPv4 address",
            ));
        };
        let prefix_len = prefix_length(text, prefix_text)?;
        if address.to_bits() & !mask(prefix_len) != 0 {
            return Err(refuse(text, "the address carries host bits"));
        }
        Ok(Self::from_parts(address, prefix_len))
    }

    /// The block an address belongs to at a prefix length, with the host bits cleared.
    ///
    /// # Errors
    ///
    /// [`Refusal::InvalidCidr`] when the prefix length is greater than 32.
    pub fn block_of(address: Ipv4Addr, prefix_len: u8) -> Result<Self, Refusal> {
        if prefix_len > 32 {
            return Err(Refusal::InvalidCidr {
                text: format!("{address}/{prefix_len}"),
                problem: "the prefix length must be at most 32",
            });
        }
        Ok(Self::from_parts(
            Ipv4Addr::from_bits(address.to_bits() & mask(prefix_len)),
            prefix_len,
        ))
    }

    /// The network address: the address with every host bit cleared.
    #[must_use]
    pub const fn network(&self) -> Ipv4Addr {
        self.network
    }

    /// The number of leading network bits, at most 32.
    #[must_use]
    pub const fn prefix_len(&self) -> u8 {
        self.prefix_len
    }

    /// The block's mask in host order.
    #[must_use]
    pub const fn mask(&self) -> u32 {
        mask(self.prefix_len)
    }

    /// The number of addresses in the block: 4294967296 for `/0`, 2 for `/31`, 1 for `/32`.
    #[must_use]
    pub const fn addresses(&self) -> u64 {
        addresses(self.prefix_len)
    }

    /// The last address of the block, where every host bit is set.
    #[must_use]
    pub const fn broadcast(&self) -> Ipv4Addr {
        Ipv4Addr::from_bits(self.network.to_bits() | !self.mask())
    }

    /// Whether the block holds the address.
    #[must_use]
    pub const fn contains(&self, address: Ipv4Addr) -> bool {
        address.to_bits() & self.mask() == self.network.to_bits()
    }
}

impl fmt::Display for Cidr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}/{}", self.network, self.prefix_len)
    }
}

impl fmt::Debug for Cidr {
    /// The canonical text, so a failure message quotes the block rather than a struct dump.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

/// Build the refusal for a block this crate cannot read, quoting the text as it arrived.
fn refuse(text: &str, problem: &'static str) -> Refusal {
    Refusal::InvalidCidr {
        text: text.to_owned(),
        problem,
    }
}

/// The prefix length in a block's prefix position: a bit count, or a contiguous dotted netmask.
fn prefix_length(text: &str, prefix_text: &str) -> Result<u8, Refusal> {
    if prefix_text.is_empty() {
        return Err(refuse(
            text,
            "the prefix position must carry a prefix length",
        ));
    }
    if prefix_text.bytes().all(|byte| byte.is_ascii_digit()) {
        return match prefix_text.parse::<u32>() {
            // The bound is read from the number, because `u8` would report 256 as an overflow and
            // say the wrong thing about it.
            Ok(bits) if bits <= 32 => Ok(bits as u8),
            _ => Err(refuse(text, "the prefix length must be at most 32")),
        };
    }
    let Ok(netmask) = prefix_text.parse::<Ipv4Addr>() else {
        return Err(refuse(
            text,
            "the prefix position must be a bit count or a contiguous netmask",
        ));
    };
    match leading_ones(netmask.to_bits()) {
        Some(bits) => Ok(bits),
        None => Err(refuse(
            text,
            "the netmask must be one contiguous run of leading one bits",
        )),
    }
}

/// The number of leading one bits of a mask, when the mask is one contiguous run.
///
/// `None` for a mask with a zero between two ones, which names no prefix length and is refused
/// rather than rounded to the nearest one that exists.
fn leading_ones(netmask: u32) -> Option<u8> {
    let inverted = !netmask;
    if inverted & inverted.wrapping_add(1) == 0 {
        Some(netmask.count_ones() as u8)
    } else {
        None
    }
}
