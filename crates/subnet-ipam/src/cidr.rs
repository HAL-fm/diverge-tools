//! IPv4 block arithmetic: parsing one CIDR text, masking it, and walking its hosts.
//!
//! Everything here works on `std::net::Ipv4Addr` and `u32`, so the crate keeps its zero-dependency
//! shape and no address arithmetic is hidden behind a library. The host walk reproduces the
//! reference's notion of a host: the two interior addresses for a prefix of 30 or less, both
//! addresses of a `/31`, and the single address of a `/32`.

use std::net::Ipv4Addr;

use crate::IpamError;

/// A parsed and masked IPv4 block.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Block {
    /// The network address: the address text with every host bit cleared.
    network: Ipv4Addr,
    /// The number of leading network bits, at most 32.
    prefix_len: u8,
}

impl Block {
    /// A block from an already-masked network address and a prefix length.
    ///
    /// The caller guarantees `prefix_len <= 32`; [`Block::parse`] is the fallible door.
    pub(crate) const fn new(network: Ipv4Addr, prefix_len: u8) -> Self {
        Self {
            network,
            prefix_len,
        }
    }

    /// Parse `<dotted quad>/<prefix length>`.
    ///
    /// Host bits in the address text are cleared rather than refused, and surrounding whitespace is
    /// trimmed, so a caller that passes an interface address with its own prefix gets the block that
    /// address belongs to. Two shorthand forms are read as the reference reads them: a bare address
    /// with no prefix is its own `/32` block, and a contiguous dotted netmask in the prefix position
    /// (`10.0.0.0/255.255.255.0`) is the number of leading bits that mask sets.
    ///
    /// # Errors
    ///
    /// [`IpamError::InvalidCidr`] for an empty text, an address that is not a dotted quad, a prefix
    /// that is neither a decimal number of at most 32 bits nor a contiguous netmask, or a non-empty
    /// prefix position that carries no prefix at all.
    pub(crate) fn parse(cidr: &str) -> Result<Self, IpamError> {
        let text = cidr.trim();
        if text.is_empty() {
            return Err(refuse(
                cidr,
                "a block is written as '<address>/<prefix length>'",
            ));
        }
        let (address_text, prefix_text) = match text.split_once('/') {
            Some((address_text, prefix_text)) => (address_text, prefix_text),
            // A block with no prefix is the single-host block, which is what the reference reads.
            None => (text, "32"),
        };
        let Ok(address) = address_text.parse::<Ipv4Addr>() else {
            return Err(refuse(
                cidr,
                "the address must be a dotted quad IPv4 address",
            ));
        };
        let prefix_len = prefix_length(cidr, prefix_text)?;
        Ok(Self::new(
            Ipv4Addr::from_bits(address.to_bits() & Self::mask(prefix_len)),
            prefix_len,
        ))
    }

    /// The network mask of a prefix length, as a host-order integer.
    const fn mask(prefix_len: u8) -> u32 {
        if prefix_len == 0 {
            0
        } else {
            u32::MAX << (32 - prefix_len)
        }
    }

    /// The masked network address.
    pub(crate) const fn network(&self) -> Ipv4Addr {
        self.network
    }

    /// The number of leading network bits.
    pub(crate) const fn prefix_len(&self) -> u8 {
        self.prefix_len
    }

    /// The canonical text of the block: the masked network address and the prefix length.
    pub(crate) fn text(&self) -> String {
        format!("{}/{}", self.network, self.prefix_len)
    }

    /// The last address of the block, where every host bit is set.
    pub(crate) const fn broadcast(&self) -> Ipv4Addr {
        Ipv4Addr::from_bits(self.network.to_bits() | !Self::mask(self.prefix_len))
    }

    /// The number of addresses in the block, from 1 (`/32`) to 4294967296 (`/0`).
    pub(crate) const fn total_addresses(&self) -> u64 {
        1u64 << (32 - self.prefix_len)
    }

    /// Whether the block holds the address.
    pub(crate) const fn contains(&self, address: Ipv4Addr) -> bool {
        address.to_bits() & Self::mask(self.prefix_len) == self.network.to_bits()
    }

    /// The first and last host address, in ascending numeric order.
    ///
    /// The walk is the reference's: a `/31` has two hosts (its network and broadcast addresses) and
    /// a `/32` has one, so `total_addresses() - 2` is a usable-host count only for a prefix of 30 or
    /// less. Both facts are kept as the reference states them.
    pub(crate) const fn host_range(&self) -> (Ipv4Addr, Ipv4Addr) {
        let network = self.network.to_bits();
        let broadcast = self.broadcast().to_bits();
        match self.prefix_len {
            32 => (self.network, self.network),
            31 => (self.network, self.broadcast()),
            _ => (
                Ipv4Addr::from_bits(network + 1),
                Ipv4Addr::from_bits(broadcast - 1),
            ),
        }
    }
}

/// Build the refusal for a CIDR this crate cannot read, naming what was wrong.
pub(crate) fn refuse(cidr: &str, problem: &'static str) -> IpamError {
    IpamError::InvalidCidr {
        cidr: cidr.to_owned(),
        problem,
    }
}

/// The prefix length in a block's prefix position: a bit count, or a contiguous dotted netmask.
fn prefix_length(cidr: &str, text: &str) -> Result<u8, IpamError> {
    if text.is_empty() {
        return Err(refuse(
            cidr,
            "the prefix length must be a decimal number of bits",
        ));
    }
    if text.bytes().all(|byte| byte.is_ascii_digit()) {
        return match text.parse::<u32>() {
            // `u8` would refuse 33 and above as an overflow, so the bound is checked on the number.
            Ok(bits) if bits <= 32 => Ok(bits as u8),
            _ => Err(refuse(cidr, "the prefix length must be at most 32")),
        };
    }
    let Ok(netmask) = text.parse::<Ipv4Addr>() else {
        return Err(refuse(
            cidr,
            "the prefix length must be a decimal number of bits or a contiguous netmask",
        ));
    };
    match leading_ones(netmask.to_bits()) {
        Some(bits) => Ok(bits),
        None => Err(refuse(
            cidr,
            "the netmask must be a run of leading one bits",
        )),
    }
}

/// The number of leading one bits of a mask, when the mask is one contiguous run.
///
/// `None` for a mask with a zero between two ones, which names no prefix length and is refused
/// rather than rounded to the nearest one that exists.
fn leading_ones(mask: u32) -> Option<u8> {
    let inverted = !mask;
    if inverted & inverted.wrapping_add(1) == 0 {
        Some(mask.count_ones() as u8)
    } else {
        None
    }
}
