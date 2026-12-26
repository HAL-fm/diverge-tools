//! The authorized peer set: validated as a set, deduplicated, and ordered by identifier.
//!
//! A peer list is a set written as a list, so it is stored as one. Two properties come from that and
//! both are the point of this module:
//!
//! - **Order is the identifier's, not the declaration's.** The values are sorted by their normalised
//!   bytes, so `["mesh-b", "mesh-a", "mesh-b"]` and `["mesh-a", "mesh-b"]` are one set, and the same
//!   set renders and iterates identically whatever order it arrived in.
//! - **The fault a bad list reports is also the identifier's, not the declaration's.** When several
//!   peers are faulty the refusal names the one that sorts lowest, not the one that came first. A
//!   validator that reported the first fault it met would report a different fault for the same list
//!   in a different order, which makes an error log a function of the input ordering.
//!
//! Comparison is byte order on the normalised value: `mesh-10` sorts before `mesh-2`, which is a rule
//! rather than an accident, and it is the same rule
//! [`crate::TenantContext::assert_same_tenant`]'s sibling types use.

use std::collections::BTreeSet;
use std::fmt;

use crate::identifier::PeerNetwork;
use crate::refusal::Refusal;

/// The peers a tenant is authorized to reach, deduplicated and sorted by identifier.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Peers(Vec<PeerNetwork>);

impl Peers {
    /// Validate a declared peer list.
    ///
    /// Accepts anything iterable of string-like items, so a caller can pass `&[&str]`, a `Vec<String>`
    /// or an iterator. Duplicates that normalise to one identifier collapse; the empty list is a valid
    /// peer set.
    ///
    /// # Errors
    ///
    /// When at least one declared peer is faulty, the refusal for the faulty peer whose declared text
    /// sorts lowest. Every peer is measured before the selection is made, so the refusal does not
    /// depend on the order the list arrived in.
    pub fn validate<I, S>(declared: I) -> Result<Self, Refusal>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        let declared: Vec<String> = declared
            .into_iter()
            .map(|peer| peer.as_ref().to_owned())
            .collect();

        let mut faulty: Vec<(usize, Refusal)> = Vec::new();
        for (index, peer) in declared.iter().enumerate() {
            if let Err(refusal) = PeerNetwork::validate(peer) {
                faulty.push((index, refusal));
            }
        }
        if let Some((_, refusal)) = faulty
            .iter()
            .min_by(|a, b| declared[a.0].cmp(&declared[b.0]))
        {
            return Err(refusal.clone());
        }

        let mut ordered = BTreeSet::new();
        for peer in &declared {
            if let Ok(peer) = PeerNetwork::validate(peer) {
                ordered.insert(peer);
            }
        }
        Ok(Self(ordered.into_iter().collect()))
    }

    /// The peers, in identifier order.
    #[must_use]
    pub fn as_slice(&self) -> &[PeerNetwork] {
        &self.0
    }

    /// Iterate the peers, in identifier order.
    pub fn iter(&self) -> std::slice::Iter<'_, PeerNetwork> {
        self.0.iter()
    }

    /// How many peers are authorized.
    #[must_use]
    pub fn len(&self) -> usize {
        self.0.len()
    }

    /// Whether no peer is authorized.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Whether `network` is one of the authorized peers.
    ///
    /// Comparison is exact on the normalised identifier, so a network is its own peer only when the
    /// two strings are equal.
    #[must_use]
    pub fn contains(&self, network: &str) -> bool {
        self.0
            .binary_search_by(|peer| peer.as_str().cmp(network))
            .is_ok()
    }

    /// The peers as their identifiers, in order.
    pub fn names(&self) -> impl Iterator<Item = &'_ str> + '_ {
        self.0.iter().map(PeerNetwork::as_str)
    }
}

impl fmt::Display for Peers {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("[")?;
        for (index, peer) in self.0.iter().enumerate() {
            if index > 0 {
                f.write_str(", ")?;
            }
            write!(f, "{peer}")?;
        }
        f.write_str("]")
    }
}
