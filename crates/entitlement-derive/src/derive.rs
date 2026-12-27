//! One record to its lanes and basis, and a record set to a derivation.
//!
//! [`lanes_for`] is the whole rule, in the order it is written: an explicit profile list, then the
//! first grant that matches the grammar, then the reviewer role, then no lane at all. [`derive`] runs
//! that rule over a record set, merges records that name one participant, and separates what could be
//! entitled from what could not.

use std::collections::BTreeMap;
use std::fmt;

use crate::finding::Finding;
use crate::grant::{self, Scope};
use crate::policy::Policy;
use crate::record::{self, Coverage, Record, consumes_inference};
use crate::{Refusal, sort_unique};

/// Which rule decided a record's entitlement.
///
/// The four shapes are the reference's, and so is the text: a basis reads `grant <gateway>/<scope>`,
/// `role <role>`, `explicit inference.profiles` or `no inference grant`. The gateway in the first is
/// the policy's, so a basis never has to be split on a delimiter to be read.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Basis {
    /// A grant decided, and this is its scope.
    Grant {
        /// The gateway name the policy declared.
        gateway: String,
        /// `*` or `model:<alias>`.
        scope: String,
    },
    /// The reviewer role decided.
    Role {
        /// The role the policy declared.
        role: String,
    },
    /// The record's explicit profile list decided.
    ExplicitProfiles,
    /// Nothing decided: no profile, no matching grant and no role.
    NoGrant,
}

impl Basis {
    /// A stable code for the rule that decided.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::Grant { .. } => "grant",
            Self::Role { .. } => "role",
            Self::ExplicitProfiles => "explicit_profiles",
            Self::NoGrant => "no_grant",
        }
    }

    /// The gateway a grant basis names, when this is a grant basis.
    #[must_use]
    pub fn gateway(&self) -> Option<&str> {
        match self {
            Self::Grant { gateway, .. } => Some(gateway),
            Self::Role { .. } | Self::ExplicitProfiles | Self::NoGrant => None,
        }
    }

    /// The scope a grant basis names, when this is a grant basis.
    #[must_use]
    pub fn scope(&self) -> Option<&str> {
        match self {
            Self::Grant { scope, .. } => Some(scope),
            Self::Role { .. } | Self::ExplicitProfiles | Self::NoGrant => None,
        }
    }
}

impl fmt::Display for Basis {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Grant { gateway, scope } => write!(f, "grant {gateway}/{scope}"),
            Self::Role { role } => write!(f, "role {role}"),
            Self::ExplicitProfiles => f.write_str("explicit inference.profiles"),
            Self::NoGrant => f.write_str("no inference grant"),
        }
    }
}

/// One participant, the lanes it is entitled to, the rule that decided and its kind.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Entitlement {
    participant: String,
    lanes: Vec<String>,
    basis: Basis,
    kind: String,
}

impl Entitlement {
    /// Build one, with the lanes in ascending order and without repeats.
    pub(crate) fn new(
        participant: String,
        mut lanes: Vec<String>,
        basis: Basis,
        kind: String,
    ) -> Self {
        sort_unique(&mut lanes);
        Self {
            participant,
            lanes,
            basis,
            kind,
        }
    }

    /// The participant name.
    #[must_use]
    pub fn participant(&self) -> &str {
        &self.participant
    }

    /// The lanes, ascending.
    #[must_use]
    pub fn lanes(&self) -> &[String] {
        &self.lanes
    }

    /// The rule that decided.
    #[must_use]
    pub fn basis(&self) -> &Basis {
        &self.basis
    }

    /// The participant's kind.
    #[must_use]
    pub fn kind(&self) -> &str {
        &self.kind
    }

    /// Whether this participant is entitled to a lane.
    #[must_use]
    pub fn holds(&self, lane: &str) -> bool {
        self.lanes.iter().any(|held| held == lane)
    }
}

impl fmt::Display for Entitlement {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} {} {} ({})",
            self.participant,
            self.kind,
            self.lanes.join(","),
            self.basis
        )
    }
}

/// A named participant that consumes inference and is entitled to no lane.
///
/// The reference lists these so that a record is never silently granted access it did not earn, and
/// never silently ignored either (lines 162-164). A record that consumes nothing is not a gap: it is
/// a participant that does not need a lane.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Gap {
    participant: String,
    kind: String,
    basis: Basis,
}

impl Gap {
    /// The participant name.
    #[must_use]
    pub fn participant(&self) -> &str {
        &self.participant
    }

    /// The participant's kind.
    #[must_use]
    pub fn kind(&self) -> &str {
        &self.kind
    }

    /// The basis that found no lane.
    #[must_use]
    pub fn basis(&self) -> &Basis {
        &self.basis
    }
}

impl fmt::Display for Gap {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} {} ({})", self.participant, self.kind, self.basis)
    }
}

/// A record set, resolved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Derivation {
    entitlements: Vec<Entitlement>,
    gaps: Vec<Gap>,
    findings: Vec<Finding>,
    coverage: Coverage,
}

impl Derivation {
    /// The participants with at least one lane, ascending by participant.
    #[must_use]
    pub fn entitlements(&self) -> &[Entitlement] {
        &self.entitlements
    }

    /// The participants that consume inference and hold no lane, ascending by participant.
    #[must_use]
    pub fn gaps(&self) -> &[Gap] {
        &self.gaps
    }

    /// Everything about the record set the caller should see.
    #[must_use]
    pub fn findings(&self) -> &[Finding] {
        &self.findings
    }

    /// Whether the caller declared this record set the whole one.
    #[must_use]
    pub fn coverage(&self) -> Coverage {
        self.coverage
    }

    /// The entitlement for one participant, when it has one.
    #[must_use]
    pub fn entitlement(&self, participant: &str) -> Option<&Entitlement> {
        self.entitlements
            .iter()
            .find(|held| held.participant == participant)
    }
}

/// The lanes one record is entitled to, and the rule that decided.
///
/// # Errors
///
/// [`Refusal::EmptyField`] for a malformed record - an empty role, grant, profile, kind, status or
/// runtime - and [`Refusal::UnknownLane`] for an explicit profile that names a lane the policy
/// vocabulary does not declare.
pub fn lanes_for(record: &Record, policy: &Policy) -> Result<(Vec<String>, Basis), Refusal> {
    record::validate(record)?;
    let reviewer = record
        .roles()
        .iter()
        .any(|role| role == policy.reviewer_role());

    if !record.profiles().is_empty() {
        for lane in record.profiles() {
            if !policy.lanes().holds(lane) {
                return Err(Refusal::UnknownLane { lane: lane.clone() });
            }
        }
        let mut lanes = record.profiles().to_vec();
        sort_unique(&mut lanes);
        return Ok((lanes, Basis::ExplicitProfiles));
    }

    for text in record.grants() {
        let Some(scope) = grant::parse(policy.grammar(), text) else {
            continue;
        };
        let basis = match scope {
            Scope::Wildcard => Basis::Grant {
                gateway: policy.grammar().gateway().to_owned(),
                scope: "*".to_owned(),
            },
            Scope::Model(alias) => Basis::Grant {
                gateway: policy.grammar().gateway().to_owned(),
                scope: format!("model:{alias}"),
            },
        };
        let lanes = match scope {
            Scope::Wildcard => policy.lanes().wildcard().to_vec(),
            Scope::Model(alias) => model_lanes(alias, reviewer, policy),
        };
        return Ok((lanes, basis));
    }

    if reviewer {
        return Ok((
            vec![policy.lanes().reviewer().to_owned()],
            Basis::Role {
                role: policy.reviewer_role().to_owned(),
            },
        ));
    }

    Ok((Vec::new(), Basis::NoGrant))
}

/// The lanes a `model:<alias>` scope admits, in the reference's order of checks (lines 128-133).
///
/// The local prefix is tested first and case-sensitively, then the primary alias exactly, and only
/// then does the alias admit every worker lane. A wildcard grant never arrives here, which is why a
/// wildcard never adds the reviewer lane while a model scope does when the role is held.
fn model_lanes(alias: &str, reviewer: bool, policy: &Policy) -> Vec<String> {
    let local = policy
        .local_alias_prefix()
        .is_some_and(|prefix| alias.starts_with(prefix));
    if local {
        return vec![policy.lanes().local().to_owned()];
    }
    let primary = policy
        .reviewer_alias()
        .is_some_and(|declared| declared == alias);
    if primary {
        return vec![policy.lanes().primary().to_owned()];
    }
    let mut lanes = policy.lanes().worker().to_vec();
    if reviewer {
        lanes.push(policy.lanes().reviewer().to_owned());
    }
    sort_unique(&mut lanes);
    lanes
}

/// Resolve a record set into entitlements, gaps and findings.
///
/// Records are read in the order the caller lists them, but the answer does not depend on it: the
/// entitlements come out ascending by participant, the gaps ascending, and two records that name one
/// participant are merged by intersection rather than by arrival.
///
/// # Errors
///
/// Every refusal [`lanes_for`] answers, which is a malformed record or an explicit profile naming an
/// unknown lane. One malformed record refuses the whole derivation, because an entitlement list built
/// while skipping a record is a list that silently dropped a participant - and under prune that is a
/// revocation.
pub fn derive(
    records: &[Record],
    policy: &Policy,
    coverage: Coverage,
) -> Result<Derivation, Refusal> {
    let mut groups: BTreeMap<String, Vec<Entitlement>> = BTreeMap::new();
    let mut consumes: BTreeMap<String, bool> = BTreeMap::new();
    let mut findings: Vec<Finding> = Vec::new();

    for record in records {
        if record.is_inactive() {
            continue;
        }
        record::validate(record)?;
        let (lanes, basis) = lanes_for(record, policy)?;
        let eats = consumes_inference(record, policy);
        let raw = record.participant().unwrap_or_default();
        let name = policy.identity().name(raw);
        if name.is_empty() {
            findings.push(Finding::UnidentifiableRecord {
                grants: record.grants().len(),
                consumes_inference: eats,
            });
            continue;
        }
        let kind = record
            .kind()
            .unwrap_or(crate::record::DEFAULT_KIND)
            .to_owned();
        let flag = consumes.entry(name.to_owned()).or_insert(false);
        *flag = *flag || eats;
        groups
            .entry(name.to_owned())
            .or_default()
            .push(Entitlement::new(name.to_owned(), lanes, basis, kind));
    }

    let mut entitlements: Vec<Entitlement> = Vec::new();
    let mut gaps: Vec<Gap> = Vec::new();
    for (participant, mut group) in groups {
        let records_here = group.len();
        let resolved = resolve(&participant, &mut group);
        if records_here > 1 {
            findings.push(Finding::DuplicateParticipant {
                participant: resolved.participant.clone(),
                records: records_here,
            });
        }
        if resolved.lanes.is_empty() {
            let eats = consumes.get(&participant).copied().unwrap_or(false);
            if eats {
                gaps.push(Gap {
                    participant: resolved.participant,
                    kind: resolved.kind,
                    basis: resolved.basis,
                });
            }
        } else {
            entitlements.push(resolved);
        }
    }

    sort_unique_findings(&mut findings);
    gaps.sort();
    entitlements.sort();
    Ok(Derivation {
        entitlements,
        gaps,
        findings,
        coverage,
    })
}

/// Merge the records that name one participant, without letting the order they arrived in decide.
///
/// The lanes are what every record in the group grants - an intersection - so a conflict can only
/// narrow an entitlement. The basis and the kind are the least record's under (lane count, basis,
/// kind), which is a total order on the records' own fields and not on their position, so the answer
/// is a property of the group. The reference keeps the last record it read and reports nothing (line
/// 166); this reports the conflict and keeps only what the records agree on.
fn resolve(participant: &str, group: &mut [Entitlement]) -> Entitlement {
    group.sort_by(|left, right| {
        left.lanes
            .len()
            .cmp(&right.lanes.len())
            .then_with(|| left.basis.cmp(&right.basis))
            .then_with(|| left.kind.cmp(&right.kind))
    });
    let mut records = group.iter();
    let Some(least) = records.next() else {
        return Entitlement::new(
            participant.to_owned(),
            Vec::new(),
            Basis::NoGrant,
            crate::record::DEFAULT_KIND.to_owned(),
        );
    };
    let mut lanes = least.lanes.clone();
    for other in records {
        lanes.retain(|lane| other.holds(lane));
    }
    Entitlement::new(
        least.participant.clone(),
        lanes,
        least.basis.clone(),
        least.kind.clone(),
    )
}

/// Sort findings and drop the repeats, so two runs answer one line per distinct problem.
fn sort_unique_findings(findings: &mut Vec<Finding>) {
    findings.sort();
    findings.dedup();
}
