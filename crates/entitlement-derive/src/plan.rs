//! Entitlements to per-lane allowlists, and the differences from what the store holds.
//!
//! [`plan`] reads a registry and a derivation and answers a [`Plan`]: one [`LanePlan`] per registry
//! lane with the allowlist it holds and the allowlist it would hold, the entitlements behind those
//! allowlists, the gaps that were never granted, and the findings. Nothing is written and nothing is
//! mutated - the registry is borrowed, and a second call on the same arguments answers the same plan.
//!
//! # Union and prune
//!
//! A plan is taken one of two ways, and the difference is the whole point of the second one:
//!
//! * **Union** adds the participants the records entitle to a lane to the allowlist the lane already
//!   holds. Nobody loses access; a grant that was withdrawn stays in effect until a prune. This is
//!   the reference's default, and it is why the reference's retired participant keeps his place.
//! * **Prune** replaces the allowlist with exactly the participants the records entitle. This is how
//!   a revoked grant actually loses access: a lane nobody is entitled to comes out empty, and the
//!   participant who held it by union does not hand it to someone else on the way out.
//!
//! # What is compared
//!
//! The comparison is between the new allowlist and the stored one, both canonically ordered, and a
//! lane is a change when they differ as lists. That is what makes a stored `[a, a]` visible - the
//! reference compares as sets and rewrites the store to `[a]` without recording a change - and it is
//! also why a store that merely lists an allowlist in another order is not a change: the canonical
//! form is the one written back.

use std::collections::BTreeSet;
use std::fmt;

use crate::derive::{Derivation, Entitlement, Gap, derive};
use crate::finding::Finding;
use crate::policy::Policy;
use crate::record::{Coverage, Record};
use crate::registry::{LaneEntry, Registry, normalise};
use crate::{Refusal, sort_unique};

/// One lane, the allowlist the store holds and the allowlist the plan would store.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LanePlan {
    lane: String,
    before: Vec<String>,
    after: Vec<String>,
}

impl LanePlan {
    /// The lane's name.
    #[must_use]
    pub fn lane(&self) -> &str {
        &self.lane
    }

    /// The allowlist the store holds, canonically ordered.
    ///
    /// Canonical, not as stored: the order and the repeats a store happens to carry are not part of
    /// what the lane says, and a plan that echoed them would differ whenever a store rewrote its own
    /// file. A repeated name is reported as
    /// [`Finding::DuplicateAllowlistEntry`](crate::Finding::DuplicateAllowlistEntry) instead.
    #[must_use]
    pub fn before(&self) -> &[String] {
        &self.before
    }

    /// The allowlist this plan would store, ascending.
    #[must_use]
    pub fn after(&self) -> &[String] {
        &self.after
    }

    /// Whether the plan would change this lane.
    #[must_use]
    pub fn changed(&self) -> bool {
        self.before != self.after
    }
}

impl fmt::Display for LanePlan {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} [{}] -> [{}]",
            self.lane,
            self.before.join(","),
            self.after.join(",")
        )
    }
}

/// A plan over every lane in the registry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    lanes: Vec<LanePlan>,
    entitlements: Vec<Entitlement>,
    gaps: Vec<Gap>,
    findings: Vec<Finding>,
}

impl Plan {
    /// One entry per registry lane, ascending by lane name.
    #[must_use]
    pub fn lanes(&self) -> &[LanePlan] {
        &self.lanes
    }

    /// The lanes the plan would change, ascending by lane name.
    pub fn changes(&self) -> impl Iterator<Item = &LanePlan> + '_ {
        self.lanes.iter().filter(|lane| lane.changed())
    }

    /// The participants the records entitle, ascending by participant.
    #[must_use]
    pub fn entitlements(&self) -> &[Entitlement] {
        &self.entitlements
    }

    /// The participants that consume inference and hold no lane, ascending.
    #[must_use]
    pub fn gaps(&self) -> &[Gap] {
        &self.gaps
    }

    /// Everything about the input the caller should see, ascending.
    ///
    /// The derivation's findings, the lanes a participant needs and the registry does not carry, and
    /// the stored allowlists that repeat a name. A lane the registry lacks is reported and never
    /// created: this crate carries no lane template, so the lane a participant needs is the caller's
    /// to declare.
    #[must_use]
    pub fn findings(&self) -> &[Finding] {
        &self.findings
    }

    /// The registry this plan would store.
    ///
    /// A new value: the registry the plan was built from is untouched. Applying a plan to its own
    /// result is a plan with no changes, which is what makes a half-applied write visible as a
    /// difference rather than as a change that never lands.
    ///
    /// # Errors
    ///
    /// A refusal from [`Registry::new`] for a lane name or contract the plan could not have produced
    /// from a valid registry; in practice this answers `Ok`.
    pub fn updated_registry(&self) -> Result<Registry, Refusal> {
        let mut entries = Vec::with_capacity(self.lanes.len());
        for lane in &self.lanes {
            entries.push(LaneEntry::new(lane.lane.clone(), lane.after.clone())?);
        }
        Registry::new(entries)
    }
}

impl fmt::Display for Plan {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} lane(s), {} change(s), {} gap(s), {} finding(s)",
            self.lanes.len(),
            self.changes().count(),
            self.gaps.len(),
            self.findings.len()
        )
    }
}

/// Turn a derivation into a plan over a registry, without touching either.
///
/// `prune` picks the mode: `false` unions the derived participants into each stored allowlist, `true`
/// replaces each allowlist with exactly the derived participants.
///
/// # Errors
///
/// [`Refusal::IncompleteRecords`] when `prune` is asked for over a derivation whose record set was
/// declared partial: replacing an allowlist from a set that is missing a record revokes that record's
/// access as though it had been retired.
pub fn plan(registry: &Registry, derivation: &Derivation, prune: bool) -> Result<Plan, Refusal> {
    if prune && derivation.coverage() == Coverage::Partial {
        return Err(Refusal::IncompleteRecords);
    }

    let mut findings = derivation.findings().to_vec();
    let mut lanes = Vec::with_capacity(registry.len());

    for entry in registry.lanes() {
        // A registry refuses a lane with no contract, so this arm is unreachable through
        // `Registry::new`; it is written out anyway rather than assumed, because the alternative is a
        // `panic` on data the crate did not build.
        let stored: &[String] = match entry.contract() {
            Some(contract) => contract.allowlist(),
            None => &[],
        };
        for (index, name) in stored.iter().enumerate() {
            let repeated = stored
                .iter()
                .skip(index.saturating_add(1))
                .any(|other| other == name);
            if repeated {
                findings.push(Finding::DuplicateAllowlistEntry {
                    lane: entry.name().to_owned(),
                    entry: name.clone(),
                });
            }
        }

        let before = normalise(stored);
        let mut wanted: Vec<String> = derivation
            .entitlements()
            .iter()
            .filter(|entitlement| entitlement.holds(entry.name()))
            .map(|entitlement| entitlement.participant().to_owned())
            .collect();
        sort_unique(&mut wanted);

        let after = if prune {
            wanted
        } else {
            let mut union = before.clone();
            union.extend(wanted);
            sort_unique(&mut union);
            union
        };

        lanes.push(LanePlan {
            lane: entry.name().to_owned(),
            before,
            after,
        });
    }

    let carried: BTreeSet<&str> = registry.names().into_iter().collect();
    for entitlement in derivation.entitlements() {
        for lane in entitlement.lanes() {
            if !carried.contains(lane.as_str()) {
                findings.push(Finding::LaneNotInRegistry {
                    participant: entitlement.participant().to_owned(),
                    lane: lane.clone(),
                });
            }
        }
    }

    findings.sort();
    findings.dedup();

    Ok(Plan {
        lanes,
        entitlements: derivation.entitlements().to_vec(),
        gaps: derivation.gaps().to_vec(),
        findings,
    })
}

/// Derive a record set and then plan over it, in one call.
///
/// # Errors
///
/// Every refusal [`derive`] and [`plan`] answer.
pub fn plan_records(
    registry: &Registry,
    records: &[Record],
    policy: &Policy,
    coverage: Coverage,
    prune: bool,
) -> Result<Plan, Refusal> {
    let derivation = derive(records, policy, coverage)?;
    plan(registry, &derivation, prune)
}
