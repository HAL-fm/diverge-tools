//! The deployment tier a network belongs to, read from an environment or a network name.
//!
//! Tiers are matched by substring, which is the reference's rule and is kept: `"preproduction"` is
//! production, and a target named `net-dev-sandbox` is non-production. A string that carries no tier
//! word has no tier - it is not defaulted in either direction.

use std::fmt;

use crate::refusal::Refusal;

/// The word a source environment must contain to be production.
const PRODUCTION_TOKEN: &str = "prod";

/// The words that mark a non-production target, checked before the production word so that a name
/// carrying both reads as the restrictive one.
const NON_PRODUCTION_TOKENS: [&str; 4] = ["dev", "test", "sandbox", "qa"];

/// The word that marks a network as a shared, cross-tenant peer.
const SHARED_TOKEN: &str = "shared";

/// The deployment tier a network belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Tier {
    /// Production.
    Production,
    /// Development, test, sandbox or QA.
    NonProduction,
    /// A shared network that belongs to no single tenant's tier.
    Shared,
}

impl Tier {
    /// The tier an environment string names, or a refusal.
    ///
    /// Absent, blank and unrecognised environments are all
    /// [`Refusal::UnknownSourceTier`]: the reference defaulted the first to production and let the
    /// others fall through as non-production, and both are guesses this crate will not make.
    pub fn from_environment(environment: Option<&str>) -> Result<Self, Refusal> {
        let Some(environment) = environment else {
            return Err(Refusal::UnknownSourceTier { environment: None });
        };
        let lowered = environment.to_ascii_lowercase();
        if lowered.trim().is_empty() {
            return Err(Refusal::UnknownSourceTier {
                environment: Some(environment.to_owned()),
            });
        }
        if lowered.contains(PRODUCTION_TOKEN) {
            return Ok(Self::Production);
        }
        if NON_PRODUCTION_TOKENS
            .iter()
            .any(|token| lowered.contains(token))
        {
            return Ok(Self::NonProduction);
        }
        Err(Refusal::UnknownSourceTier {
            environment: Some(environment.to_owned()),
        })
    }

    /// The tier a network name names, if its name carries one.
    ///
    /// Non-production words are checked first, then the production word, then the shared word. A name
    /// with none of them has no tier: [`Guard`](crate::Guard) refuses it when a production source
    /// asks, and does not consult it otherwise.
    #[must_use]
    pub fn from_network_name(name: &str) -> Option<Self> {
        let lowered = name.to_ascii_lowercase();
        if NON_PRODUCTION_TOKENS
            .iter()
            .any(|token| lowered.contains(token))
        {
            return Some(Self::NonProduction);
        }
        if lowered.contains(PRODUCTION_TOKEN) {
            return Some(Self::Production);
        }
        if lowered.contains(SHARED_TOKEN) {
            return Some(Self::Shared);
        }
        None
    }

    /// The tier's stable name, for a log line.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Production => "production",
            Self::NonProduction => "non-production",
            Self::Shared => "shared",
        }
    }
}

impl fmt::Display for Tier {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}
