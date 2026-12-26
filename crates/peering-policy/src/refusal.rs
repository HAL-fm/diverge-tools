//! Why a peering request was refused, with a code a caller can branch on.
//!
//! Every variant carries a stable [`code`](Refusal::code): the string a consumer routes on and a log
//! line carries. A new refusal gets a new code; an existing one does not change between minor
//! versions.

use std::fmt;

use crate::tier::Tier;

/// Which end of a peering pair a name belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Network {
    /// The requesting network.
    Source,
    /// The network being asked for.
    Target,
}

impl Network {
    /// The role's stable name.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Source => "source",
            Self::Target => "target",
        }
    }
}

impl fmt::Display for Network {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Why a request was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// A source or target network name is blank.
    InvalidNetwork {
        /// Which end of the pair.
        role: Network,
        /// The name that was refused.
        name: String,
    },
    /// A network was asked to peer with itself.
    SelfPeering {
        /// The network, on both sides.
        network: String,
    },
    /// The guard was built with no allow matrix at all.
    EmptyAllowMatrix,
    /// An allow matrix entry is blank.
    InvalidAllowMatrix {
        /// The key the entry was stored under.
        key: String,
        /// What was wrong with the entry.
        problem: &'static str,
    },
    /// The matrix does not name the target for this source or realm.
    TargetNotAllowed {
        /// The requesting network.
        source: String,
        /// The realm that owns it.
        realm: String,
        /// The target that was asked for.
        target: String,
        /// The union of the source's and the realm's lists, as the config expressed it.
        authorized: Vec<String>,
    },
    /// The request carries no environment, a blank one, or one that names no tier.
    UnknownSourceTier {
        /// The environment as supplied; `None` when none was supplied.
        environment: Option<String>,
    },
    /// The target's name carries no tier, so a production source cannot decide about it.
    UnknownTargetTier {
        /// The target whose tier could not be read.
        target: String,
    },
    /// A production source asked for a non-production target without the override.
    CrossTierBlocked {
        /// The production network.
        source: String,
        /// The non-production target.
        target: String,
        /// The source's tier.
        source_tier: Tier,
        /// The target's tier.
        target_tier: Tier,
    },
}

impl Refusal {
    /// A stable code for this refusal.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::InvalidNetwork { .. } => "invalid_network",
            Self::SelfPeering { .. } => "self_peering",
            Self::EmptyAllowMatrix => "empty_allow_matrix",
            Self::InvalidAllowMatrix { .. } => "invalid_allow_matrix",
            Self::TargetNotAllowed { .. } => "target_not_allowed",
            Self::UnknownSourceTier { .. } => "unknown_source_tier",
            Self::UnknownTargetTier { .. } => "unknown_target_tier",
            Self::CrossTierBlocked { .. } => "cross_tier_blocked",
        }
    }

    /// The target this refusal is about, when it names one.
    #[must_use]
    pub fn target(&self) -> Option<&str> {
        match self {
            Self::InvalidNetwork {
                role: Network::Target,
                name,
            }
            | Self::UnknownTargetTier { target: name }
            | Self::TargetNotAllowed { target: name, .. }
            | Self::CrossTierBlocked { target: name, .. } => Some(name),
            _ => None,
        }
    }
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidNetwork { role, name } => write!(
                f,
                "invalid {role} network {name:?}: a network name is required and cannot be blank"
            ),
            Self::SelfPeering { network } => {
                write!(
                    f,
                    "invalid peering: network {network:?} cannot peer with itself"
                )
            }
            Self::EmptyAllowMatrix => write!(
                f,
                "no allow matrix is configured: this guard permits only what an entry names, and an \
                 empty matrix names nothing (fail-closed)"
            ),
            Self::InvalidAllowMatrix { key, problem } => {
                write!(f, "invalid allow matrix entry {key:?}: {problem}")
            }
            Self::TargetNotAllowed {
                source,
                realm,
                target,
                authorized,
            } => write!(
                f,
                "peering refused: network {source:?} (realm {realm:?}) is not authorized to peer \
                 with {target:?}; authorized targets: {authorized:?}"
            ),
            Self::UnknownSourceTier { environment: None } => write!(
                f,
                "peering refused: no deployment tier was supplied for the source network \
                 (fail-closed)"
            ),
            Self::UnknownSourceTier {
                environment: Some(environment),
            } => write!(
                f,
                "peering refused: deployment tier {environment:?} is not a recognised tier \
                 (fail-closed)"
            ),
            Self::UnknownTargetTier { target } => write!(
                f,
                "peering refused: the tier of target {target:?} cannot be read from its name \
                 (fail-closed)"
            ),
            Self::CrossTierBlocked {
                source,
                target,
                source_tier,
                target_tier,
            } => write!(
                f,
                "Cross-tier peering blocked: {source_tier} network {source:?} cannot peer with \
                 {target_tier} target {target:?} without the explicit cross-tier override"
            ),
        }
    }
}

impl std::error::Error for Refusal {}
