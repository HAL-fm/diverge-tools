//! The declaration a caller makes, and the context it becomes once every value has been checked.

use std::fmt;

use crate::identifier::{Network, Realm, Scope, Subdomain, TenantId};
use crate::peers::Peers;
use crate::refusal::{Boundary, Refusal};

/// What a caller declares about a tenant, before anything has been checked.
///
/// Every value is text the caller supplies. There is no default, no environment lookup and no
/// fallback: a field left out of a [`Declaration`] is a field the caller has to fill in, and a field
/// filled with an empty string is refused rather than defaulted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Declaration<'a> {
    /// The identity scope the tenant's principals are authenticated in.
    pub realm: &'a str,
    /// The storage scope the tenant's records live under.
    pub scope: &'a str,
    /// The tenant's routing subdomain.
    pub subdomain: &'a str,
    /// The tenant's own network identifier.
    pub network: &'a str,
    /// The peers the tenant is authorized to reach, in any order.
    pub peers: &'a [&'a str],
}

impl<'a> Declaration<'a> {
    /// A declaration of the four required values, with no peers.
    #[must_use]
    pub const fn new(realm: &'a str, scope: &'a str, subdomain: &'a str, network: &'a str) -> Self {
        Self {
            realm,
            scope,
            subdomain,
            network,
            peers: &[],
        }
    }

    /// The same declaration, with these peers.
    #[must_use]
    pub const fn peering_with(mut self, peers: &'a [&'a str]) -> Self {
        self.peers = peers;
        self
    }
}

/// A tenant context that has passed every check: the values are validated, the peers are a
/// deduplicated ordered set, and the tenant's own network is not among them.
///
/// There is no other way to get one. Every accessor returns a value that a grammar already admitted,
/// so a caller that holds a `&TenantContext` holds a proven statement about the tenant's boundaries.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TenantContext {
    realm: Realm,
    scope: Scope,
    subdomain: Subdomain,
    network: Network,
    peers: Peers,
    tenant_id: TenantId,
}

impl TenantContext {
    /// Validate a declaration, in a fixed order, and build the context.
    ///
    /// # The order
    ///
    /// 1. [`realm`](Field::Realm), 2. [`scope`](Field::Scope), 3. [`subdomain`](Field::Subdomain),
    /// 4. [`network`](Field::Network), 5. every declared peer, 6. self-peering.
    ///
    /// The order is fixed by the code and does not depend on the order anything arrived in: the four
    /// single values are named fields, not a list, and the peer list has its own stated selection rule
    /// ([`Peers::validate`]). A declaration with several faults therefore reports the same one every
    /// time - the earliest field, and within peers the lowest-sorting faulty peer.
    ///
    /// Validation runs before the self-peering check, so a peer that is both invalid and equal to the
    /// network is reported as invalid, which is the fault that can be fixed.
    ///
    /// # Errors
    ///
    /// A [`Refusal`] for the first fault in the order above.
    pub fn validate(declared: &Declaration<'_>) -> Result<Self, Refusal> {
        let realm = Realm::validate(declared.realm)?;
        let scope = Scope::validate(declared.scope)?;
        let subdomain = Subdomain::validate(declared.subdomain)?;
        let network = Network::validate(declared.network)?;
        let peers = Peers::validate(declared.peers)?;
        if peers.contains(network.as_str()) {
            return Err(Refusal::SelfPeering {
                network: network.as_str().to_owned(),
            });
        }
        let tenant_id = TenantId::new(&realm, &subdomain);
        Ok(Self {
            realm,
            scope,
            subdomain,
            network,
            peers,
            tenant_id,
        })
    }

    /// The identity scope.
    #[must_use]
    pub fn realm(&self) -> &str {
        self.realm.as_str()
    }

    /// The storage scope, normalised.
    #[must_use]
    pub fn scope(&self) -> &str {
        self.scope.as_str()
    }

    /// The routing subdomain, normalised.
    #[must_use]
    pub fn subdomain(&self) -> &str {
        self.subdomain.as_str()
    }

    /// The tenant's own network identifier.
    #[must_use]
    pub fn network(&self) -> &str {
        self.network.as_str()
    }

    /// The authorized peers, deduplicated and in identifier order.
    #[must_use]
    pub fn peers(&self) -> &Peers {
        &self.peers
    }

    /// The tenant identifier, rendered `realm::subdomain`.
    #[must_use]
    pub fn tenant_id(&self) -> &TenantId {
        &self.tenant_id
    }

    /// Refuse unless `other` shares this context's identity and storage boundaries.
    ///
    /// # What is compared
    ///
    /// The identity scope and the storage scope, and nothing else. That is the reference's rule and
    /// it is kept, quirk included: two contexts that render different
    /// [`tenant_id`](Self::tenant_id)s - because their routing subdomains differ - still pass this
    /// assertion, and so do two contexts whose networks or peers differ. A caller that needs the
    /// routing subdomain to agree has to compare [`tenant_id`](Self::tenant_id) as well, and the
    /// crate says so rather than quietly widening the assertion.
    ///
    /// # The refusal
    ///
    /// Every differing boundary is reported, in [`Boundary`] order (`realm`, then `scope`), never just
    /// the first one found. The list is built in that fixed order, so it is the same list whichever
    /// context is the receiver and whichever is the argument.
    ///
    /// # Errors
    ///
    /// [`Refusal::CrossTenant`] when either boundary differs.
    pub fn assert_same_tenant(&self, other: &Self) -> Result<(), Refusal> {
        let mut boundaries = Vec::new();
        if self.realm != other.realm {
            boundaries.push(Boundary::Realm);
        }
        if self.scope != other.scope {
            boundaries.push(Boundary::Scope);
        }
        if boundaries.is_empty() {
            return Ok(());
        }
        Err(Refusal::CrossTenant {
            this: self.tenant_id.clone(),
            other: other.tenant_id.clone(),
            boundaries,
        })
    }
}

impl fmt::Display for TenantContext {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} network={} scope={} peers={}",
            self.tenant_id, self.network, self.scope, self.peers
        )
    }
}
