//! Why a plan was refused.
//!
//! A plan that cannot be computed is never replaced by a plan that looks computable. Every variant
//! here is a case where the reference implementation substituted a value and carried on: a pool it
//! invented, an environment it assumed, a deprovision policy it downgraded, an ambiguous join key it
//! resolved to whichever observation it happened to see last. This crate refuses instead, and every
//! refusal carries a stable [`code`](Refusal::code) so a consumer can route it without matching on
//! text.
//!
//! The codes do not change between minor versions; a new refusal gets a new code.

use std::fmt;

/// A plan that could not be computed, and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// The declared address pool is not a usable IPv4 CIDR.
    InvalidSubnet {
        /// The text that was refused, as the caller declared it.
        cidr: String,
        /// What is wrong with it.
        problem: &'static str,
    },
    /// The declared pool has no address left to assign.
    SubnetExhausted {
        /// The pool, normalised.
        subnet: String,
        /// How many addresses the pool could assign after its reserved head.
        usable: u64,
        /// How many of those are observed to be held.
        allocated: u64,
    },
    /// A host declared an address that is not dotted-decimal IPv4.
    InvalidPreferredAddress {
        /// The host whose preference it was.
        host: String,
        /// The text that was refused.
        address: String,
    },
    /// A host declared an address outside the declared pool.
    PreferredAddressOutsidePool {
        /// The host whose preference it was.
        host: String,
        /// The address it declared.
        address: String,
        /// The pool it is not inside.
        subnet: String,
    },
    /// A host declared the network or broadcast address of the pool.
    PreferredAddressNotAssignable {
        /// The host whose preference it was.
        host: String,
        /// The address it declared.
        address: String,
    },
    /// A host declared an address inside the reserved head of the pool.
    PreferredAddressReserved {
        /// The host whose preference it was.
        host: String,
        /// The address it declared.
        address: String,
        /// How many addresses the head holds.
        reserved: u32,
    },
    /// A host declared an address something else is already observed to hold.
    PreferredAddressInUse {
        /// The host whose preference it was.
        host: String,
        /// The address it declared.
        address: String,
    },
    /// No deprovision policy was declared.
    MissingDeprovisionPolicy,
    /// The declared deprovision policy is not one this crate knows.
    UnknownDeprovisionPolicy {
        /// The text that was refused.
        value: String,
    },
    /// No environment label was declared.
    MissingEnvironmentLabel,
    /// No group marking a managed node was declared.
    MissingManagedGroup,
    /// No mesh network identity was declared.
    MissingNetworkId,
    /// A declared value is present but empty.
    EmptyDeclaredValue {
        /// Which declaration it is.
        field: &'static str,
    },
    /// A peer target is the network's own identity.
    SelfPeering {
        /// The network that was named on both sides.
        network_id: String,
    },
    /// Peer targets were declared with no allow list to reach them through.
    MissingPeerCidrs {
        /// How many peer targets were declared.
        declared_peers: usize,
    },
    /// Two observations claim the same join key, so which one a host means is not a fact.
    AmbiguousObservation {
        /// The key: `host.id`, `node.serial` or `node.fleet_host_id`.
        key: &'static str,
        /// The value both observations claim.
        value: String,
        /// The observations that claim it, sorted.
        candidates: Vec<String>,
    },
}

impl Refusal {
    /// A stable code for this refusal.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::InvalidSubnet { .. } => "invalid_subnet",
            Self::SubnetExhausted { .. } => "subnet_exhausted",
            Self::InvalidPreferredAddress { .. } => "invalid_preferred_address",
            Self::PreferredAddressOutsidePool { .. } => "preferred_address_outside_pool",
            Self::PreferredAddressNotAssignable { .. } => "preferred_address_not_assignable",
            Self::PreferredAddressReserved { .. } => "preferred_address_reserved",
            Self::PreferredAddressInUse { .. } => "preferred_address_in_use",
            Self::MissingDeprovisionPolicy => "missing_deprovision_policy",
            Self::UnknownDeprovisionPolicy { .. } => "unknown_deprovision_policy",
            Self::MissingEnvironmentLabel => "missing_environment_label",
            Self::MissingManagedGroup => "missing_managed_group",
            Self::MissingNetworkId => "missing_network_id",
            Self::EmptyDeclaredValue { .. } => "empty_declared_value",
            Self::SelfPeering { .. } => "self_peering",
            Self::MissingPeerCidrs { .. } => "missing_peer_cidrs",
            Self::AmbiguousObservation { .. } => "ambiguous_observation",
        }
    }
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidSubnet { cidr, problem } => {
                write!(f, "address pool '{cidr}' is not usable: {problem}")
            }
            Self::SubnetExhausted {
                subnet,
                usable,
                allocated,
            } => write!(
                f,
                "address pool '{subnet}' is exhausted: {allocated} of {usable} assignable addresses are held"
            ),
            Self::InvalidPreferredAddress { host, address } => write!(
                f,
                "host '{host}' declares preferred address '{address}', which is not dotted-decimal IPv4"
            ),
            Self::PreferredAddressOutsidePool {
                host,
                address,
                subnet,
            } => write!(
                f,
                "host '{host}' declares preferred address '{address}', which is outside address pool '{subnet}'"
            ),
            Self::PreferredAddressNotAssignable { host, address } => write!(
                f,
                "host '{host}' declares preferred address '{address}', which is the network or broadcast address"
            ),
            Self::PreferredAddressReserved {
                host,
                address,
                reserved,
            } => write!(
                f,
                "host '{host}' declares preferred address '{address}', which is inside the reserved head of {reserved} addresses"
            ),
            Self::PreferredAddressInUse { host, address } => write!(
                f,
                "host '{host}' declares preferred address '{address}', which is already held"
            ),
            Self::MissingDeprovisionPolicy => {
                f.write_str("no deprovision policy was declared; there is no default policy")
            }
            Self::UnknownDeprovisionPolicy { value } => {
                write!(f, "deprovision policy '{value}' is not one this plan knows")
            }
            Self::MissingEnvironmentLabel => {
                f.write_str("no environment label was declared; there is no assumed environment")
            }
            Self::MissingManagedGroup => {
                f.write_str("no managed group was declared; there is no assumed group name")
            }
            Self::MissingNetworkId => {
                f.write_str("no mesh network identity was declared; there is no assumed network")
            }
            Self::EmptyDeclaredValue { field } => {
                write!(f, "a declared {field} is present but empty")
            }
            Self::SelfPeering { network_id } => write!(
                f,
                "network '{network_id}' is declared as its own peer target"
            ),
            Self::MissingPeerCidrs { declared_peers } => write!(
                f,
                "{declared_peers} peer targets were declared with no allow list to reach them through"
            ),
            Self::AmbiguousObservation {
                key,
                value,
                candidates,
            } => write!(
                f,
                "observations {} all claim {key} '{value}', so which one a host means is not a fact",
                candidates.join(", ")
            ),
        }
    }
}

impl std::error::Error for Refusal {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_variant_has_its_own_code() {
        let codes = [
            Refusal::InvalidSubnet {
                cidr: String::new(),
                problem: "",
            },
            Refusal::SubnetExhausted {
                subnet: String::new(),
                usable: 0,
                allocated: 0,
            },
            Refusal::InvalidPreferredAddress {
                host: String::new(),
                address: String::new(),
            },
            Refusal::PreferredAddressOutsidePool {
                host: String::new(),
                address: String::new(),
                subnet: String::new(),
            },
            Refusal::PreferredAddressNotAssignable {
                host: String::new(),
                address: String::new(),
            },
            Refusal::PreferredAddressReserved {
                host: String::new(),
                address: String::new(),
                reserved: 0,
            },
            Refusal::PreferredAddressInUse {
                host: String::new(),
                address: String::new(),
            },
            Refusal::MissingDeprovisionPolicy,
            Refusal::UnknownDeprovisionPolicy {
                value: String::new(),
            },
            Refusal::MissingEnvironmentLabel,
            Refusal::MissingManagedGroup,
            Refusal::MissingNetworkId,
            Refusal::EmptyDeclaredValue { field: "" },
            Refusal::SelfPeering {
                network_id: String::new(),
            },
            Refusal::MissingPeerCidrs { declared_peers: 0 },
            Refusal::AmbiguousObservation {
                key: "",
                value: String::new(),
                candidates: Vec::new(),
            },
        ];
        let mut seen = std::collections::BTreeSet::new();
        for refusal in &codes {
            assert!(
                seen.insert(refusal.code()),
                "duplicate code {}",
                refusal.code()
            );
            assert!(!refusal.to_string().is_empty());
        }
        assert_eq!(seen.len(), codes.len());
    }
}
