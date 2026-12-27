//! The broker gate: a group is served only to agents that subscribe to it, and only for its tools.
//!
//! A broker in front of one group answers two questions and forwards everything else. Does the
//! calling agent hold a live subscription to this group? And, for a tool call, is the tool one the
//! group offers? That is the whole gate.
//!
//! # The empty-string match
//!
//! The reference compared an unset group constant and an unset agent identity with subscriptions,
//! and `"" == ""` matched: a broker with no group configured accepted a subscription filed under no
//! group, and a caller the token did not identify matched a subscription with no actor. Both are
//! gotcha 10. Here an unconfigured broker is [`BrokerRefusal::NotConfigured`] and an unidentified
//! agent is [`BrokerRefusal::UnidentifiedAgent`], before any subscription is read.
//!
//! # Membership and tool permission only
//!
//! Methods other than tool listing and tool calling are forwarded after the membership check and
//! **without the tool allowlist**: the allowlist is about tools, and a method that is not a tool is
//! not a tool. The gate does not authenticate the token, does not inspect arguments, does not decide
//! whether the upstream method exists, and does not read or rewrite the payload. It decides
//! membership and tool permission, and it says so in its answer
//! ([`Admission::Forwarded`]).
//!
//! # The subscription chosen
//!
//! When several live subscriptions match, the one with the lowest numeric identifier is returned,
//! so the answer does not depend on the order the source listed them in.

use std::collections::BTreeSet;

use crate::seams::Unavailable;

/// What one group's broker is configured to serve.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BrokerConfig {
    /// The group this broker serves. Empty means unconfigured.
    pub group: String,
    /// The tools the group offers. Empty offers no tool; it is not unconfigured.
    pub tools: BTreeSet<String>,
}

impl BrokerConfig {
    /// Configure a broker for a group and the tools the group offers.
    pub fn new(
        group: impl Into<String>,
        tools: impl IntoIterator<Item = impl Into<String>>,
    ) -> Self {
        Self {
            group: group.into(),
            tools: tools.into_iter().map(Into::into).collect(),
        }
    }

    /// Whether a group was configured at all.
    #[must_use]
    pub fn is_configured(&self) -> bool {
        !self.group.is_empty()
    }
}

/// One subscription the group's subscription source knows about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Subscription {
    /// The subscription's own numeric identifier.
    pub id: u64,
    /// The group the subscription lists.
    pub group: String,
    /// The agent the subscription belongs to.
    pub actor: String,
    /// Whether the subscription is live.
    pub live: bool,
}

/// The subscriptions an agent holds, as the group's source reports them.
pub trait GroupSubscriptions {
    /// Every subscription for an agent, live or not.
    ///
    /// # Errors
    ///
    /// [`Unavailable`] when the source could not be read, which refuses.
    fn subscriptions(&self, agent: &str) -> Result<Vec<Subscription>, Unavailable>;
}

/// What the caller is asking the broker to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Method<'a> {
    /// List the tools the group offers.
    ListTools,
    /// Call one named tool.
    CallTool {
        /// The tool's name.
        name: &'a str,
    },
    /// Any other method. It is forwarded without the tool allowlist.
    Other {
        /// The method's name.
        name: &'a str,
    },
}

/// The subscription a request was admitted under.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Held {
    /// The subscription's identifier.
    pub id: u64,
    /// The group it lists.
    pub group: String,
    /// The agent it belongs to.
    pub actor: String,
}

/// An admitted request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Admission {
    /// The tool list may be answered.
    ///
    /// The caller filters the upstream tool list through [`BrokerGate::offered`] before answering.
    ListTools {
        /// The subscription that admitted the request.
        subscription: Held,
    },
    /// One tool may be called.
    CallTool {
        /// The subscription that admitted the request.
        subscription: Held,
        /// The tool, exactly as the caller named it.
        tool: String,
    },
    /// The method is forwarded after the membership check, without the tool allowlist.
    Forwarded {
        /// The subscription that admitted the request.
        subscription: Held,
        /// The method, exactly as the caller named it.
        method: String,
    },
}

/// Why the broker refused a request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BrokerRefusal {
    /// The broker has no group configured.
    NotConfigured,
    /// The caller's agent identity is empty.
    UnidentifiedAgent,
    /// The subscription source could not be read.
    SubscriptionsUnavailable,
    /// The agent holds no live subscription to this group.
    NoLiveSubscription,
    /// The tool is not one the group offers.
    ToolNotOffered {
        /// The tool the caller named.
        tool: String,
    },
}

impl BrokerRefusal {
    /// The stable code for this refusal.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::NotConfigured => "not_configured",
            Self::UnidentifiedAgent => "unidentified_agent",
            Self::SubscriptionsUnavailable => "subscriptions_unavailable",
            Self::NoLiveSubscription => "no_live_subscription",
            Self::ToolNotOffered { .. } => "tool_not_offered",
        }
    }
}

/// The gate in front of one group.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BrokerGate {
    config: BrokerConfig,
}

impl BrokerGate {
    /// Put a configured broker behind a gate.
    #[must_use]
    pub const fn new(config: BrokerConfig) -> Self {
        Self { config }
    }

    /// The configuration the gate enforces.
    #[must_use]
    pub const fn config(&self) -> &BrokerConfig {
        &self.config
    }

    /// Filter an upstream tool listing to the tools the group offers.
    ///
    /// The result is sorted and deduplicated, so the answer is the same whatever order the upstream
    /// method listed its tools in.
    #[must_use]
    pub fn offered<'a>(&self, upstream: impl IntoIterator<Item = &'a str>) -> Vec<String> {
        let mut offered: Vec<String> = upstream
            .into_iter()
            .filter(|name| self.config.tools.contains(*name))
            .map(str::to_owned)
            .collect();
        offered.sort();
        offered.dedup();
        offered
    }

    /// Admit one request, or refuse it.
    ///
    /// # Errors
    ///
    /// [`BrokerRefusal::NotConfigured`] for an empty group,
    /// [`BrokerRefusal::UnidentifiedAgent`] for an empty agent,
    /// [`BrokerRefusal::SubscriptionsUnavailable`] when the source could not be read,
    /// [`BrokerRefusal::NoLiveSubscription`] when no live subscription matches, and
    /// [`BrokerRefusal::ToolNotOffered`] for a tool outside the group's list.
    pub fn admit(
        &self,
        agent: &str,
        method: &Method<'_>,
        source: &dyn GroupSubscriptions,
    ) -> Result<Admission, BrokerRefusal> {
        if !self.config.is_configured() {
            return Err(BrokerRefusal::NotConfigured);
        }
        if agent.is_empty() {
            return Err(BrokerRefusal::UnidentifiedAgent);
        }
        let subscriptions = source
            .subscriptions(agent)
            .map_err(|_| BrokerRefusal::SubscriptionsUnavailable)?;
        let held = subscriptions
            .into_iter()
            .filter(|subscription| {
                subscription.live
                    && subscription.group == self.config.group
                    && subscription.actor == agent
            })
            .min_by_key(|subscription| subscription.id)
            .ok_or(BrokerRefusal::NoLiveSubscription)?;
        let held = Held {
            id: held.id,
            group: held.group,
            actor: held.actor,
        };
        match method {
            Method::ListTools => Ok(Admission::ListTools { subscription: held }),
            Method::CallTool { name } => {
                if self.config.tools.contains(*name) {
                    Ok(Admission::CallTool {
                        subscription: held,
                        tool: (*name).to_owned(),
                    })
                } else {
                    Err(BrokerRefusal::ToolNotOffered {
                        tool: (*name).to_owned(),
                    })
                }
            }
            Method::Other { name } => Ok(Admission::Forwarded {
                subscription: held,
                method: (*name).to_owned(),
            }),
        }
    }
}
