//! The address pool: what the caller declared, and what is still free inside it.
//!
//! A [`Subnet`] is an IPv4 CIDR and a count of host addresses at its head that belong to
//! infrastructure rather than to managed nodes. Both arrive from the caller. There is no pool, no
//! size and no reserved head built into this crate: a plan whose pool is missing is refused rather
//! than drawn from a constant.
//!
//! Allocation is sequential and ascending: the lowest address at or after the end of the reserved
//! head that nobody is observed to hold. That rule, plus the caller's ordering agreement stated in
//! the crate docs, is what makes an assigned address a property of the observation rather than of
//! the order the observation arrived in.
//!
//! The reserved head is held back on the reference's terms, quirks included: the first
//! `reserved_hosts` addresses above the network address are never handed out by either the
//! sequential scan or a declared preference, and an address in that head is a refusal rather than
//! a warning. A preference that lies outside the pool, sits on the network or broadcast address, or
//! is already held is refused, in that order.

use std::collections::BTreeSet;
use std::fmt;

use crate::refusal::Refusal;

/// An IPv4 pool addresses are assigned from, as the caller declared it.
///
/// The CIDR is normalised on construction: host bits below the prefix are cleared, so
/// `10.200.0.17/20` and `10.200.0.0/20` are the same pool and [`Subnet::cidr`] renders both as
/// `10.200.0.0/20`. A prefix longer than `/30` is refused, because a pool with no address that can
/// be assigned is not a pool.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Subnet {
    network: u32,
    broadcast: u32,
    reserved: u32,
    cidr: String,
}

impl Subnet {
    /// A pool of `cidr` with its first `reserved_hosts` assignable addresses held back.
    ///
    /// # Errors
    ///
    /// [`Refusal::InvalidSubnet`] when the text is not a dotted-quad CIDR, when the prefix length is
    /// not a number between `0` and `32`, or when the prefix leaves no assignable address (`/31` and
    /// `/32`). A reserved head as large as the pool is not refused here: the pool is legal and
    /// merely has nothing left, which the first allocation reports as [`Refusal::SubnetExhausted`].
    pub fn new(cidr: &str, reserved_hosts: u32) -> Result<Self, Refusal> {
        let text = cidr.trim();
        if text.is_empty() {
            return Err(Refusal::InvalidSubnet {
                cidr: cidr.to_owned(),
                problem: "it is empty",
            });
        }
        let (address_text, prefix_text) =
            text.split_once('/').ok_or_else(|| Refusal::InvalidSubnet {
                cidr: cidr.to_owned(),
                problem: "it has no prefix length after a '/'",
            })?;
        let address = parse_ipv4(address_text).ok_or_else(|| Refusal::InvalidSubnet {
            cidr: cidr.to_owned(),
            problem: "the address is not four dotted decimal octets",
        })?;
        let prefix: u8 = prefix_text.parse().map_err(|_| Refusal::InvalidSubnet {
            cidr: cidr.to_owned(),
            problem: "the prefix length is not a number",
        })?;
        if prefix > 32 {
            return Err(Refusal::InvalidSubnet {
                cidr: cidr.to_owned(),
                problem: "the prefix length is greater than 32",
            });
        }
        if prefix > 30 {
            return Err(Refusal::InvalidSubnet {
                cidr: cidr.to_owned(),
                problem: "it has no assignable host address",
            });
        }
        // A /0 mask is all ones. Shifting a u32 by 32 is an overflow, so the zero prefix is handled
        // here rather than left to the shift operator: in a release build the shift wraps and the
        // mask silently becomes the opposite of what it should be.
        let mask = if prefix == 0 {
            0
        } else {
            u32::MAX << (32 - u32::from(prefix))
        };
        let network = address & mask;
        let broadcast = network | !mask;
        Ok(Self {
            network,
            broadcast,
            reserved: reserved_hosts,
            cidr: format!("{}/{prefix}", render(network)),
        })
    }

    /// The pool as normalised CIDR text.
    #[must_use]
    pub fn cidr(&self) -> &str {
        &self.cidr
    }

    /// How many addresses at the head of the pool are held back.
    #[must_use]
    pub const fn reserved_hosts(&self) -> u32 {
        self.reserved
    }

    /// How many addresses this pool can still assign after the reserved head.
    ///
    /// Zero is a legal answer and means every assignment is refused as
    /// [`Refusal::SubnetExhausted`].
    #[must_use]
    pub fn usable_hosts(&self) -> u64 {
        self.host_count().saturating_sub(u64::from(self.reserved))
    }

    /// Whether an address is inside the pool.
    #[must_use]
    pub fn contains(&self, address: u32) -> bool {
        address >= self.network && address <= self.broadcast
    }

    /// The number of assignable addresses, network and broadcast excluded.
    ///
    /// The span is computed in `u64` and saturated: a `/0` spans the whole address space, and a
    /// difference taken in `u32` would wrap at exactly that size.
    fn host_count(&self) -> u64 {
        let span = u64::from(self.broadcast) - u64::from(self.network) + 1;
        span.saturating_sub(2)
    }

    /// Assign one address: the caller's preference when it declares one, otherwise the lowest free.
    pub(crate) fn allocate(
        &self,
        held: &BTreeSet<u32>,
        host: &str,
        preferred: Option<&str>,
    ) -> Result<u32, Refusal> {
        if let Some(text) = preferred {
            let address = parse_ipv4(text).ok_or_else(|| Refusal::InvalidPreferredAddress {
                host: host.to_owned(),
                address: text.to_owned(),
            })?;
            if !self.contains(address) {
                return Err(Refusal::PreferredAddressOutsidePool {
                    host: host.to_owned(),
                    address: text.to_owned(),
                    subnet: self.cidr.clone(),
                });
            }
            if address == self.network || address == self.broadcast {
                return Err(Refusal::PreferredAddressNotAssignable {
                    host: host.to_owned(),
                    address: text.to_owned(),
                });
            }
            if address.saturating_sub(self.network) <= self.reserved {
                return Err(Refusal::PreferredAddressReserved {
                    host: host.to_owned(),
                    address: text.to_owned(),
                    reserved: self.reserved,
                });
            }
            if held.contains(&address) {
                return Err(Refusal::PreferredAddressInUse {
                    host: host.to_owned(),
                    address: text.to_owned(),
                });
            }
            return Ok(address);
        }

        let mut offset = u64::from(self.reserved) + 1;
        while offset <= self.host_count() {
            // Every offset the loop visits is at most the last assignable host, so the cast and the
            // addition both stay inside the pool.
            let address = self.network + (offset as u32);
            if !held.contains(&address) {
                return Ok(address);
            }
            offset += 1;
        }

        Err(Refusal::SubnetExhausted {
            subnet: self.cidr.clone(),
            usable: self.usable_hosts(),
            allocated: held
                .iter()
                .filter(|address| self.contains(**address))
                .count() as u64,
        })
    }
}

impl fmt::Display for Subnet {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.cidr)
    }
}

/// Parse strictly dotted-decimal IPv4 text into its value.
///
/// Leading zeros are refused rather than read as octal or as decimal: `010` is two different
/// addresses depending on who reads it, and an address that two readers disagree about is not a
/// usable key for "is this slot held".
pub(crate) fn parse_ipv4(text: &str) -> Option<u32> {
    let mut octets = [0u8; 4];
    let mut seen = 0usize;
    for part in text.split('.') {
        if seen == octets.len() {
            return None;
        }
        octets[seen] = parse_octet(part)?;
        seen += 1;
    }
    if seen != octets.len() {
        return None;
    }
    Some(u32::from_be_bytes(octets))
}

/// One dotted-decimal octet.
fn parse_octet(part: &str) -> Option<u8> {
    if part.is_empty() || part.len() > 3 {
        return None;
    }
    if part.len() > 1 && part.starts_with('0') {
        return None;
    }
    if !part.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    part.parse().ok()
}

/// Render an address as dotted decimal.
pub(crate) fn render(address: u32) -> String {
    format!(
        "{}.{}.{}.{}",
        (address >> 24) & 0xff,
        (address >> 16) & 0xff,
        (address >> 8) & 0xff,
        address & 0xff
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn host_bits_are_cleared_and_rendered_back() {
        let written_with_host_bits =
            Subnet::new("10.200.0.17/20", 10).map(|pool| pool.cidr().to_owned());
        let written_with_padding =
            Subnet::new(" 10.200.0.0/20 ", 0).map(|pool| pool.cidr().to_owned());
        assert_eq!(written_with_host_bits, written_with_padding);
        assert_eq!(
            written_with_host_bits.as_ref().map(String::as_str),
            Ok("10.200.0.0/20"),
            "both forms are the same pool, rendered normalised"
        );
    }

    #[test]
    fn a_leading_zero_octet_is_not_an_address() {
        assert_eq!(parse_ipv4("010.0.0.1"), None);
        assert_eq!(parse_ipv4("10.0.0.1"), Some(0x0a00_0001));
        assert_eq!(parse_ipv4("10.0.0"), None);
        assert_eq!(parse_ipv4("10.0.0.256"), None);
        assert_eq!(parse_ipv4("10.0.0.1.2"), None);
    }

    #[test]
    fn no_assignable_prefixes_are_refused() {
        assert!(Subnet::new("10.0.0.0/31", 0).is_err());
        assert!(Subnet::new("10.0.0.0/32", 0).is_err());
        assert!(Subnet::new("10.0.0.0/30", 0).is_ok());
    }
}
