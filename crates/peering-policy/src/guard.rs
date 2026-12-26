//! The request, the guard, and the verdict.

use std::fmt;

use crate::matrix::{AllowMatrix, Match};
use crate::refusal::{Network, Refusal};
use crate::tier::Tier;

/// One peering question: may `source` reach `target` for a tenant in `realm`?
///
/// `environment` is the deployment tier the source runs in, as the caller knows it. It is an `Option`
/// rather than a defaulted string: absent is a fact this crate refuses to decide without, and the
/// request is where that absence is visible.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Request<'a> {
    source: &'a str,
    target: &'a str,
    realm: &'a str,
    environment: Option<&'a str>,
    allow_cross_tier: bool,
}

impl<'a> Request<'a> {
    /// A request from `source` to `target`, with a blank realm, no environment and no override.
    #[must_use]
    pub fn new(source: &'a str, target: &'a str) -> Self {
        Self {
            source,
            target,
            realm: "",
            environment: None,
            allow_cross_tier: false,
        }
    }

    /// The realm that owns the source network, which the matrix may key on.
    #[must_use]
    pub fn for_realm(mut self, realm: &'a str) -> Self {
        self.realm = realm;
        self
    }

    /// The deployment tier the source runs in.
    #[must_use]
    pub fn in_environment(mut self, environment: &'a str) -> Self {
        self.environment = Some(environment);
        self
    }

    /// Offer the cross-tier override.
    ///
    /// This is the only way a production source may reach a non-production target, and it is a
    /// `bool`: a string such as `"false"` has no path here, which is the point. The override does not
    /// bypass the matrix - the target must still be named there.
    #[must_use]
    pub fn allowing_cross_tier(mut self) -> Self {
        self.allow_cross_tier = true;
        self
    }

    /// The requesting network.
    #[must_use]
    pub fn source(&self) -> &'a str {
        self.source
    }

    /// The network being asked for.
    #[must_use]
    pub fn target(&self) -> &'a str {
        self.target
    }

    /// The realm that owns the source network.
    #[must_use]
    pub fn realm(&self) -> &'a str {
        self.realm
    }

    /// The deployment tier the source runs in, as supplied.
    #[must_use]
    pub fn environment(&self) -> Option<&'a str> {
        self.environment
    }

    /// Whether the request carries the cross-tier override.
    #[must_use]
    pub fn cross_tier_allowed(&self) -> bool {
        self.allow_cross_tier
    }
}

/// What a request was admitted by.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Allowance {
    matched: Match,
}

impl Allowance {
    /// How the matrix admitted the pair.
    #[must_use]
    pub const fn matched(&self) -> Match {
        self.matched
    }
}

impl fmt::Display for Allowance {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "allowed, matched by {}", self.matched)
    }
}

/// A decision.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    /// The pair is admitted, and this is what admitted it.
    Allow(Allowance),
    /// The pair is refused, and this is why.
    Deny(Refusal),
}

impl Verdict {
    /// Whether this verdict admits the pair.
    #[must_use]
    pub fn is_allowed(&self) -> bool {
        matches!(self, Self::Allow(_))
    }

    /// The refusal, when the pair is refused.
    #[must_use]
    pub fn refusal(&self) -> Option<&Refusal> {
        match self {
            Self::Allow(_) => None,
            Self::Deny(refusal) => Some(refusal),
        }
    }

    /// The allowance, when the pair is admitted.
    #[must_use]
    pub fn allowance(&self) -> Option<&Allowance> {
        match self {
            Self::Allow(allowance) => Some(allowance),
            Self::Deny(_) => None,
        }
    }

    /// `"allow"`, or the refusal's code. This is the value a log line records.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::Allow(_) => "allow",
            Self::Deny(refusal) => refusal.code(),
        }
    }
}

impl fmt::Display for Verdict {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Allow(allowance) => write!(f, "{allowance}"),
            Self::Deny(refusal) => write!(f, "{refusal}"),
        }
    }
}

/// A fail-closed cross-network peering guard.
///
/// The matrix is the whole of the configuration: there is no global switch to turn the tier rule
/// off, and no empty matrix that means "allow". [`check`](Self::check) is total - every path returns
/// a [`Verdict`] - and the only constructor that succeeds is one with at least one entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Guard {
    matrix: AllowMatrix,
}

impl Guard {
    /// A guard over a matrix.
    ///
    /// Refuses [`Refusal::EmptyAllowMatrix`]. The reference checked its matrix only when it was
    /// truthy, so an absent one allowed every pair; here an absent one cannot become a guard.
    pub fn new(matrix: AllowMatrix) -> Result<Self, Refusal> {
        if matrix.is_empty() {
            return Err(Refusal::EmptyAllowMatrix);
        }
        Ok(Self { matrix })
    }

    /// A guard built straight from `(key, targets)` pairs.
    pub fn from_pairs<I, K, T, S>(pairs: I) -> Result<Self, Refusal>
    where
        I: IntoIterator<Item = (K, T)>,
        K: Into<String>,
        T: IntoIterator<Item = S>,
        S: Into<String>,
    {
        Self::new(AllowMatrix::from_pairs(pairs)?)
    }

    /// The matrix this guard enforces.
    #[must_use]
    pub fn matrix(&self) -> &AllowMatrix {
        &self.matrix
    }

    /// Decide one request.
    ///
    /// In order: blank names, self-peering, the allow matrix, then tier isolation. Each refusal names
    /// the rule that fired, so a caller that wants to know whether it was the matrix or the tier reads
    /// [`Refusal::code`] rather than the message.
    #[must_use]
    pub fn check(&self, request: &Request<'_>) -> Verdict {
        for (role, name) in [
            (Network::Source, request.source),
            (Network::Target, request.target),
        ] {
            if name.trim().is_empty() {
                return Verdict::Deny(Refusal::InvalidNetwork {
                    role,
                    name: name.to_owned(),
                });
            }
        }

        if request.source == request.target {
            return Verdict::Deny(Refusal::SelfPeering {
                network: request.source.to_owned(),
            });
        }

        let Some(matched) = self
            .matrix
            .permits(request.source, request.realm, request.target)
        else {
            return Verdict::Deny(Refusal::TargetNotAllowed {
                source: request.source.to_owned(),
                realm: request.realm.to_owned(),
                target: request.target.to_owned(),
                authorized: self
                    .matrix
                    .authorized_targets(request.source, request.realm)
                    .into_iter()
                    .map(str::to_owned)
                    .collect(),
            });
        };

        let source_tier = match Tier::from_environment(request.environment) {
            Ok(tier) => tier,
            Err(refusal) => return Verdict::Deny(refusal),
        };

        if source_tier == Tier::Production {
            let Some(target_tier) = Tier::from_network_name(request.target) else {
                return Verdict::Deny(Refusal::UnknownTargetTier {
                    target: request.target.to_owned(),
                });
            };
            if target_tier == Tier::NonProduction && !request.allow_cross_tier {
                return Verdict::Deny(Refusal::CrossTierBlocked {
                    source: request.source.to_owned(),
                    target: request.target.to_owned(),
                    source_tier,
                    target_tier,
                });
            }
        }

        Verdict::Allow(Allowance { matched })
    }
}
