//! What the caller declares: the pool, the labels, the policy, the peers, and who may be exempt.
//!
//! Every field here is a value the reference implementation looked up in an ambient execution
//! context, or wrote into an action as a constant. Nothing is looked up and nothing is constant in
//! this crate: the plan is a function of the declaration and the observation, and a declaration that
//! leaves something out is refused rather than completed with a value of the crate's choosing.
//!
//! The four values that used to arrive from metadata, with no default here at all:
//!
//! | declaration | reference behaviour when absent |
//! |---|---|
//! | [`PlanConfig::subnet`] | allocated from a pool compiled into the tool |
//! | [`PlanConfig::environment_label`] | labelled new nodes for an assumed environment |
//! | [`PlanConfig::policy`] | fell back to log-only, the least destructive policy |
//! | [`PlanConfig::network_id`] | required by the context, so absent only on a broken context |
//!
//! ... and the three constants it wrote into the actions it planned:
//!
//! | declaration | reference constant |
//! |---|---|
//! | [`PlanConfig::managed_group`] | one group name marking a node as managed |
//! | [`PlanConfig::exempt_groups`] | one group name exempting a node from deprovisioning |
//! | [`PlanConfig::peer_cidrs`], [`PlanConfig::peer_bidirectional`], [`PlanConfig::node_role`] | an allow list, a direction and a role string |

use crate::refusal::Refusal;
use crate::subnet::Subnet;

/// How orphan nodes are governed.
///
/// The policy is carried into every [`DeprovisionAction`](crate::DeprovisionAction) and this crate
/// does nothing with it beyond that: it plans, and the caller acts. There is no default policy and
/// no downgrade - a policy that cannot be read is refused, never spent as
/// [`DeprovisionPolicy::LogOnly`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum DeprovisionPolicy {
    /// Record the orphan and change nothing.
    LogOnly,
    /// Isolate the orphan from the rest of the mesh.
    Quarantine,
    /// Revoke the orphan's credentials and remove it from the mesh.
    RevokeAndDelete,
}

impl DeprovisionPolicy {
    /// The policy a declared name means.
    ///
    /// Case is not significant and surrounding whitespace is trimmed. The reference compared an
    /// upper-cased copy of the declared value, so case was already insignificant there; the trim is
    /// this crate's, because a value read out of a configuration file often carries a trailing
    /// newline, and a policy that is silently downgraded because of one is the failure this crate is
    /// trying to remove.
    ///
    /// # Errors
    ///
    /// [`Refusal::MissingDeprovisionPolicy`] when the name is empty,
    /// [`Refusal::UnknownDeprovisionPolicy`] when it is none of the three.
    pub fn from_name(value: &str) -> Result<Self, Refusal> {
        let name = value.trim();
        if name.is_empty() {
            return Err(Refusal::MissingDeprovisionPolicy);
        }
        if name.eq_ignore_ascii_case("LOG_ONLY") {
            return Ok(Self::LogOnly);
        }
        if name.eq_ignore_ascii_case("QUARANTINE") {
            return Ok(Self::Quarantine);
        }
        if name.eq_ignore_ascii_case("REVOKE_AND_DELETE") {
            return Ok(Self::RevokeAndDelete);
        }
        Err(Refusal::UnknownDeprovisionPolicy {
            value: name.to_owned(),
        })
    }

    /// The policy's stable name.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::LogOnly => "LOG_ONLY",
            Self::Quarantine => "QUARANTINE",
            Self::RevokeAndDelete => "REVOKE_AND_DELETE",
        }
    }
}

impl std::fmt::Display for DeprovisionPolicy {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.name())
    }
}

/// Everything a plan may consult, supplied by the caller.
///
/// [`PlanConfig::new`] declares the five values a plan cannot do without and leaves the rest empty;
/// the `with_*` methods declare the rest. [`PlanConfig::validate`] is what [`crate::plan`] calls
/// first, so a configuration built as a struct literal is checked on the same terms as one built
/// through the constructor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlanConfig {
    /// The address pool provisioning draws from.
    pub subnet: Subnet,
    /// The label a newly provisioned node carries for its environment.
    ///
    /// The whole label, not an environment name: the reference composed `env-` and the environment
    /// name itself, and that composition is a convention this crate does not hold.
    pub environment_label: String,
    /// The group every managed node is expected to carry.
    pub managed_group: String,
    /// Groups that exempt a node from deprovisioning, whatever the policy.
    ///
    /// A node carrying any of these is infrastructure, not an orphan.
    pub exempt_groups: Vec<String>,
    /// How orphan nodes are governed.
    pub policy: DeprovisionPolicy,
    /// The identity of the network being planned for.
    pub network_id: String,
    /// The peer networks this network is authorised to reach.
    pub peer_targets: Vec<String>,
    /// The allow list a new peer route carries.
    ///
    /// Required whenever [`PlanConfig::peer_targets`] is not empty: a route that reaches a peer and
    /// permits nothing through it is not a route this crate will plan.
    pub peer_cidrs: Vec<String>,
    /// Whether a new peer route is asked for in both directions.
    pub peer_bidirectional: bool,
    /// The role a provisioned node is asked for, or none to ask for no role.
    pub node_role: Option<String>,
}

impl PlanConfig {
    /// A configuration with a pool, an environment label, a managed group, a policy and a network
    /// identity, and no peers, no exemptions and no node role.
    #[must_use]
    pub fn new(
        subnet: Subnet,
        environment_label: impl Into<String>,
        managed_group: impl Into<String>,
        policy: DeprovisionPolicy,
        network_id: impl Into<String>,
    ) -> Self {
        Self {
            subnet,
            environment_label: environment_label.into(),
            managed_group: managed_group.into(),
            exempt_groups: Vec::new(),
            policy,
            network_id: network_id.into(),
            peer_targets: Vec::new(),
            peer_cidrs: Vec::new(),
            peer_bidirectional: false,
            node_role: None,
        }
    }

    /// Declare the groups that exempt a node from deprovisioning.
    #[must_use]
    pub fn with_exempt_groups<I, S>(mut self, groups: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.exempt_groups = groups.into_iter().map(Into::into).collect();
        self
    }

    /// Declare the peer targets, the allow list a route carries, and the direction asked for.
    #[must_use]
    pub fn with_peer_routes<I, J, S>(mut self, targets: I, cidrs: J, bidirectional: bool) -> Self
    where
        I: IntoIterator<Item = S>,
        J: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.peer_targets = targets.into_iter().map(Into::into).collect();
        self.peer_cidrs = cidrs.into_iter().map(Into::into).collect();
        self.peer_bidirectional = bidirectional;
        self
    }

    /// Declare the role a provisioned node is asked for.
    #[must_use]
    pub fn with_node_role(mut self, role: impl Into<String>) -> Self {
        self.node_role = Some(role.into());
        self
    }

    /// Check that the declaration is complete and self-consistent.
    ///
    /// # Errors
    ///
    /// [`Refusal::MissingEnvironmentLabel`], [`Refusal::MissingManagedGroup`],
    /// [`Refusal::MissingNetworkId`], [`Refusal::EmptyDeclaredValue`], [`Refusal::SelfPeering`] or
    /// [`Refusal::MissingPeerCidrs`].
    pub fn validate(&self) -> Result<(), Refusal> {
        if self.environment_label.trim().is_empty() {
            return Err(Refusal::MissingEnvironmentLabel);
        }
        if self.managed_group.trim().is_empty() {
            return Err(Refusal::MissingManagedGroup);
        }
        let network_id = self.network_id.trim();
        if network_id.is_empty() {
            return Err(Refusal::MissingNetworkId);
        }
        for group in &self.exempt_groups {
            if group.trim().is_empty() {
                return Err(Refusal::EmptyDeclaredValue {
                    field: "exempt group",
                });
            }
        }
        if let Some(role) = &self.node_role
            && role.trim().is_empty()
        {
            return Err(Refusal::EmptyDeclaredValue { field: "node role" });
        }
        for target in &self.peer_targets {
            let target = target.trim();
            if target.is_empty() {
                return Err(Refusal::EmptyDeclaredValue {
                    field: "peer target",
                });
            }
            if target == network_id {
                return Err(Refusal::SelfPeering {
                    network_id: network_id.to_owned(),
                });
            }
        }
        for cidr in &self.peer_cidrs {
            if cidr.trim().is_empty() {
                return Err(Refusal::EmptyDeclaredValue {
                    field: "peer allow list entry",
                });
            }
        }
        let declared_peers = self
            .peer_targets
            .iter()
            .filter(|target| !target.trim().is_empty())
            .count();
        if declared_peers > 0 && self.peer_cidrs.is_empty() {
            return Err(Refusal::MissingPeerCidrs { declared_peers });
        }
        Ok(())
    }
}
