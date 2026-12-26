//! The lineage: the claims, the revocations, and the rules between them.
//!
//! [`Lineage`] is the only place the three properties this crate exists for are enforced: a claim is
//! appended and never rewritten, supersession and revocation are two facts computed from two
//! different records, and a fork is one of the answers rather than something to be resolved away.
//!
//! # Append-only, and why there is no update
//!
//! There is no `replace`, no `delete` and no method that takes a claim and a new value, so a store
//! built on this type cannot express the rewrite by accident. A superseded claim keeps the bytes it
//! was recorded with: probing it returns the statement it made, its identifier, its subject and its
//! instant, and the only thing that changed is [`Status::superseded`], which is computed from a link
//! some other claim carries.
//!
//! # The two facts, computed
//!
//! [`Status`] holds `superseded` and `revoked` as two separate booleans, set by two separate kinds of
//! record:
//!
//! * `superseded` is true when some claim in the lineage names this one as its
//!   [`predecessor`](Claim::supersedes). Nothing is written into the claim, so revoking the successor
//!   does not un-supersede it - that would be a rewrite of the record in the other direction.
//! * `revoked` is true when a [`Revocation`] naming this claim has been appended, and never otherwise.
//!
//! Neither is derived from the other, and no operation sets both. [`Status::current`] needs both to be
//! false; [`Status::valid_history`] is decided by revocation alone, which is exactly the statement
//! that a superseded claim was true when it was made and remains valid history.
//!
//! # A fork is an answer
//!
//! [`Lineage::resolve`] answers [`Resolution::Current`] only when exactly one claim is current. Two or
//! more current claims are [`Resolution::Forked`] with a [`ForkReport`] naming every one of them and
//! the predecessor each group shares. Nothing in this crate sorts current claims by instant or by
//! identifier to pick a winner: an order that turned a fork into a resolution would be the crate
//! inventing a fact, and the identifier order it would use is the caller's spelling, not a decision
//! anybody recorded.

use std::collections::BTreeMap;
use std::fmt;

use crate::Refusal;
use crate::claim::{Claim, Revocation};

/// The standing of one claim, in two flags that are never one flag.
///
/// Built by [`Lineage::status`] from the records and from nothing else. The four combinations all
/// occur and all mean something different:
///
/// | superseded | revoked | [`code`](Self::code) | meaning |
/// |---|---|---|---|
/// | no | no | `current` | this claim speaks |
/// | yes | no | `superseded` | a newer claim speaks; this one is still valid history |
/// | no | yes | `revoked` | this claim was withdrawn and nothing replaced it |
/// | yes | yes | `superseded_and_revoked` | a newer claim speaks and this one was withdrawn |
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Status {
    superseded: bool,
    revoked: bool,
}

impl Status {
    /// The status of a claim with these two facts. Crate-private: the lineage is the authority.
    pub(crate) const fn of(superseded: bool, revoked: bool) -> Self {
        Self {
            superseded,
            revoked,
        }
    }

    /// Whether a newer claim names this one as its predecessor.
    ///
    /// True says a newer claim now speaks. It says nothing about whether this claim was wrong, and
    /// nothing about whether it may be read: see [`Self::valid_history`].
    #[must_use]
    pub const fn superseded(self) -> bool {
        self.superseded
    }

    /// Whether this claim was withdrawn by a [`Revocation`].
    #[must_use]
    pub const fn revoked(self) -> bool {
        self.revoked
    }

    /// Whether this claim speaks now: not superseded and not revoked.
    #[must_use]
    pub const fn current(self) -> bool {
        !self.superseded && !self.revoked
    }

    /// Whether this claim remains valid history: everything except a revoked claim.
    ///
    /// This is the predicate that says a superseded claim was true when it was made. It is decided by
    /// revocation alone, so superseding a claim cannot take it out of the history and revoking one
    /// cannot make a newer claim's link disappear.
    #[must_use]
    pub const fn valid_history(self) -> bool {
        !self.revoked
    }

    /// A stable code for this standing: `current`, `superseded`, `revoked` or
    /// `superseded_and_revoked`.
    #[must_use]
    pub const fn code(self) -> &'static str {
        match (self.superseded, self.revoked) {
            (false, false) => "current",
            (true, false) => "superseded",
            (false, true) => "revoked",
            (true, true) => "superseded_and_revoked",
        }
    }
}

impl fmt::Display for Status {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.code())
    }
}

/// Two or more current claims that share a predecessor: a fork, named as one.
///
/// A group of current claims is formed by the predecessor they name, so this is exactly the shape of
/// "both supersede the same claim". The two claims that both supersede one predecessor are one fork,
/// and so are three. Current claims that supersede nothing - competing first claims about one
/// subject - are one fork whose [`predecessor`](Self::predecessor) is `None`, because there is no
/// earlier claim to point at and leaving them out would resolve them by omission.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fork {
    predecessor: Option<String>,
    claims: Vec<String>,
}

impl Fork {
    /// The claim every member of the fork supersedes, or `None` for competing first claims.
    #[must_use]
    pub fn predecessor(&self) -> Option<&str> {
        self.predecessor.as_deref()
    }

    /// Every current claim in the fork, in identifier order.
    #[must_use]
    pub fn claims(&self) -> &[String] {
        &self.claims
    }

    /// How many current claims the fork has. Always two or more.
    #[must_use]
    pub fn len(&self) -> usize {
        self.claims.len()
    }

    /// Whether the fork is empty. Never true for a fork a report handed out; present so that
    /// [`Self::len`] has its pair.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.claims.is_empty()
    }
}

impl fmt::Display for Fork {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("fork: ")?;
        for (index, id) in self.claims.iter().enumerate() {
            if index > 0 {
                f.write_str(", ")?;
            }
            f.write_str(id)?;
        }
        match self.predecessor() {
            Some(predecessor) => write!(f, " are all current and all supersede {predecessor}"),
            None => f.write_str(" are all current and none supersedes another"),
        }
    }
}

/// The answer for one subject: its current claims, and every fork among them.
///
/// Every claim recorded about the subject is still in the lineage and still resolves as a record; this
/// report is only about which of them speak now. `current` is in identifier order, which is an order
/// for reading and never a ranking.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ForkReport {
    subject: String,
    current: Vec<String>,
    forks: Vec<Fork>,
}

impl ForkReport {
    /// The subject this report is about.
    #[must_use]
    pub fn subject(&self) -> &str {
        &self.subject
    }

    /// The identifiers of every current claim about the subject, in identifier order.
    #[must_use]
    pub fn current(&self) -> &[String] {
        &self.current
    }

    /// Every fork: one entry per group of two or more current claims that share a predecessor.
    #[must_use]
    pub fn forks(&self) -> &[Fork] {
        &self.forks
    }

    /// Whether any two current claims share a predecessor, so the subject is forked.
    #[must_use]
    pub fn is_forked(&self) -> bool {
        !self.forks.is_empty()
    }
}

impl fmt::Display for ForkReport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "subject {}: ", self.subject)?;
        match self.current.len() {
            0 => f.write_str("no current claim, every claim is superseded or revoked"),
            // One current claim and no fork is one answer.
            1 if self.forks.is_empty() => match self.current.first() {
                Some(only) => write!(f, "{only} is the current claim"),
                None => f.write_str("no current claim"),
            },
            // Two or more current claims are all named. A sibling fork and two independent chains
            // both leave several claims speaking at once, and printing only the first reported a
            // resolution the lineage had explicitly refused to make - it was reachable whenever the
            // current claims shared no predecessor, because then there is no fork to name them in.
            _ => {
                write!(f, "{} current claims: ", self.current.len())?;
                for (index, claim) in self.current.iter().enumerate() {
                    if index > 0 {
                        f.write_str(", ")?;
                    }
                    f.write_str(claim)?;
                }
                for fork in &self.forks {
                    write!(f, "; {fork}")?;
                }
                Ok(())
            }
        }
    }
}

/// What the lineage says about a subject now.
///
/// Three answers and no fourth. A fork is one of them, so a caller that wants a single claim has to
/// match on this type and cannot receive a fork as if it were a resolution.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Resolution {
    /// Exactly one claim is current, so it speaks for the subject.
    Current(Claim),
    /// Two or more claims are current. The report names them; nothing here chooses between them.
    Forked(ForkReport),
    /// Claims are recorded for the subject, but none is current: each is superseded or revoked.
    NoCurrent,
}

/// The claims and the revocations, and the rules between them.
///
/// Built by [`Lineage::new`], grown by [`Lineage::append`] and [`Lineage::revoke`], or adopted whole by
/// [`Lineage::assemble`] from records read elsewhere. Both maps are keyed by identifier and ordered, so
/// a listing is deterministic without sorting at the call site.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Lineage {
    claims: BTreeMap<String, Claim>,
    revocations: BTreeMap<String, Revocation>,
}

impl Lineage {
    /// An empty lineage: nothing said, nothing withdrawn.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Adopt a set of records whole, refusing any set that does not hold together.
    ///
    /// This is the door a store implementation puts records read from elsewhere through, and it is
    /// where a longer cycle is caught: [`Lineage::append`] cannot build one, because it requires the
    /// predecessor to be held already, but a set of records that arrived together can contain one.
    ///
    /// # Errors
    ///
    /// [`Refusal::DuplicateClaim`] for one identifier recorded twice; [`Refusal::UnknownPredecessor`]
    /// for a link to a claim the set does not contain; [`Refusal::CrossSubjectLink`] for a successor
    /// whose subject is not exactly its predecessor's; [`Refusal::Cycle`] for a link that closes a
    /// chain back on itself, including a claim naming itself; [`Refusal::UnknownClaim`] for a
    /// revocation of a claim the set does not contain; [`Refusal::DuplicateRevocation`] for a second
    /// revocation of one claim.
    pub fn assemble<I, J>(claims: I, revocations: J) -> Result<Self, Refusal>
    where
        I: IntoIterator<Item = Claim>,
        J: IntoIterator<Item = Revocation>,
    {
        let mut lineage = Self::new();
        for claim in claims {
            let id = claim.id().to_owned();
            if lineage.claims.contains_key(&id) {
                return Err(Refusal::DuplicateClaim(id));
            }
            lineage.claims.insert(id, claim);
        }
        for claim in lineage.claims.values() {
            if let Some(predecessor) = claim.supersedes() {
                let held =
                    lineage
                        .claims
                        .get(predecessor)
                        .ok_or_else(|| Refusal::UnknownPredecessor {
                            successor: claim.id().to_owned(),
                            predecessor: predecessor.to_owned(),
                        })?;
                if held.subject() != claim.subject() {
                    return Err(Refusal::CrossSubjectLink {
                        successor: claim.id().to_owned(),
                        predecessor: predecessor.to_owned(),
                        successor_subject: claim.subject().to_owned(),
                        predecessor_subject: held.subject().to_owned(),
                    });
                }
            }
        }
        if let Some((subject, path)) = lineage.find_cycle() {
            return Err(Refusal::Cycle { subject, path });
        }
        for revocation in revocations {
            lineage.revoke(revocation)?;
        }
        Ok(lineage)
    }

    /// The claim under an identifier, if the lineage holds one.
    #[must_use]
    pub fn claim(&self, id: &str) -> Option<&Claim> {
        self.claims.get(id)
    }

    /// Every claim, in identifier order.
    pub fn claims(&self) -> impl Iterator<Item = &Claim> {
        self.claims.values()
    }

    /// How many claims the lineage holds.
    #[must_use]
    pub fn claim_count(&self) -> usize {
        self.claims.len()
    }

    /// The revocation of a claim, if it was withdrawn.
    #[must_use]
    pub fn revocation(&self, id: &str) -> Option<&Revocation> {
        self.revocations.get(id)
    }

    /// Every revocation, in the identifier order of the claims they name.
    pub fn revocations(&self) -> impl Iterator<Item = &Revocation> {
        self.revocations.values()
    }

    /// Whether the lineage holds nothing at all.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.claims.is_empty() && self.revocations.is_empty()
    }

    /// Append one claim, if its link holds.
    ///
    /// The claim is added and nothing else changes: no claim is rewritten, and no claim is removed.
    /// The checks run in the order a caller can act on them - a duplicate identifier first, because a
    /// second claim under one identifier is the rewrite this type cannot express, then the link.
    ///
    /// # Errors
    ///
    /// [`Refusal::DuplicateClaim`] when the identifier is held; [`Refusal::Cycle`] when the claim
    /// names itself; [`Refusal::UnknownPredecessor`] when the predecessor is not held;
    /// [`Refusal::CrossSubjectLink`] when the predecessor belongs to another subject.
    ///
    /// A longer cycle needs no check here: every link points at a claim already held, and the held
    /// graph was acyclic when it arrived, so no append can close a chain. [`Lineage::assemble`] is the
    /// door that can receive one, and it checks.
    pub fn append(&mut self, claim: Claim) -> Result<(), Refusal> {
        let id = claim.id().to_owned();
        if self.claims.contains_key(&id) {
            return Err(Refusal::DuplicateClaim(id));
        }
        if let Some(predecessor) = claim.supersedes() {
            if predecessor == id {
                return Err(Refusal::Cycle {
                    subject: claim.subject().to_owned(),
                    path: vec![id.clone(), id],
                });
            }
            let held = self
                .claims
                .get(predecessor)
                .ok_or_else(|| Refusal::UnknownPredecessor {
                    successor: id.clone(),
                    predecessor: predecessor.to_owned(),
                })?;
            if held.subject() != claim.subject() {
                return Err(Refusal::CrossSubjectLink {
                    successor: id,
                    predecessor: predecessor.to_owned(),
                    successor_subject: claim.subject().to_owned(),
                    predecessor_subject: held.subject().to_owned(),
                });
            }
        }
        self.claims.insert(id, claim);
        Ok(())
    }

    /// Append the withdrawal of one claim.
    ///
    /// A revocation is a second record about a claim, not a change to it: the claim stays readable and
    /// keeps its bytes, and its [`Status`] gains `revoked` without losing `superseded`.
    ///
    /// # Errors
    ///
    /// [`Refusal::UnknownClaim`] when the lineage holds no such claim - a withdrawal needs a subject -
    /// or [`Refusal::DuplicateRevocation`] when it was already withdrawn, because a second revocation
    /// would make "when was it withdrawn, and why" ambiguous.
    pub fn revoke(&mut self, revocation: Revocation) -> Result<(), Refusal> {
        let claim = revocation.claim().to_owned();
        if !self.claims.contains_key(&claim) {
            return Err(Refusal::UnknownClaim(claim));
        }
        if self.revocations.contains_key(&claim) {
            return Err(Refusal::DuplicateRevocation(claim));
        }
        self.revocations.insert(claim, revocation);
        Ok(())
    }

    /// The standing of one claim, or `None` when the lineage holds no such claim.
    #[must_use]
    pub fn status(&self, id: &str) -> Option<Status> {
        let claim = self.claims.get(id)?;
        let superseded = self
            .claims
            .values()
            .any(|held| held.supersedes() == Some(claim.id()));
        Some(Status::of(
            superseded,
            self.revocations.contains_key(claim.id()),
        ))
    }

    /// Every claim about one subject, in identifier order, superseded and revoked ones included.
    #[must_use]
    pub fn subject_claims(&self, subject: &str) -> Vec<&Claim> {
        self.claims
            .values()
            .filter(|claim| claim.subject() == subject)
            .collect()
    }

    /// The chain from one claim back to the first claim of its subject: the claim, its predecessor,
    /// and so on. `None` when the lineage holds no such claim.
    #[must_use]
    pub fn ancestry(&self, id: &str) -> Option<Vec<&Claim>> {
        let mut chain: Vec<&Claim> = Vec::new();
        let mut at = self.claims.get(id)?;
        loop {
            chain.push(at);
            let Some(predecessor) = at.supersedes().and_then(|id| self.claims.get(id)) else {
                break;
            };
            if chain.iter().any(|held| held.id() == predecessor.id()) {
                break;
            }
            at = predecessor;
        }
        Some(chain)
    }

    /// The report for one subject: its current claims and every fork among them.
    ///
    /// # Errors
    ///
    /// [`Refusal::UnknownSubject`] when the lineage holds no claim about the subject at all. A subject
    /// whose claims are all superseded or revoked is a report with no current claim, which is a
    /// different answer and is not an error.
    pub fn report(&self, subject: &str) -> Result<ForkReport, Refusal> {
        let held = self.subject_claims(subject);
        if held.is_empty() {
            return Err(Refusal::UnknownSubject(subject.to_owned()));
        }
        let mut current: Vec<&Claim> = Vec::new();
        for claim in held {
            if self.status(claim.id()).is_some_and(Status::current) {
                current.push(claim);
            }
        }
        let mut groups: BTreeMap<Option<&str>, Vec<String>> = BTreeMap::new();
        for claim in &current {
            groups
                .entry(claim.supersedes())
                .or_default()
                .push(claim.id().to_owned());
        }
        let forks = groups
            .into_iter()
            .filter(|(_, ids)| ids.len() >= 2)
            .map(|(predecessor, claims)| Fork {
                predecessor: predecessor.map(str::to_owned),
                claims,
            })
            .collect();
        Ok(ForkReport {
            subject: subject.to_owned(),
            current: current.iter().map(|claim| claim.id().to_owned()).collect(),
            forks,
        })
    }

    /// What speaks for one subject now.
    ///
    /// # Errors
    ///
    /// [`Refusal::UnknownSubject`] when the lineage holds no claim about the subject. Anything else is
    /// an answer: one current claim, a fork, or no current claim.
    pub fn resolve(&self, subject: &str) -> Result<Resolution, Refusal> {
        let report = self.report(subject)?;
        match report.current() {
            [] => Ok(Resolution::NoCurrent),
            [only] => match self.claims.get(only) {
                Some(claim) => Ok(Resolution::Current(claim.clone())),
                None => Err(Refusal::UnknownClaim(only.clone())),
            },
            _ => Ok(Resolution::Forked(report)),
        }
    }

    /// The first cycle in the lineage, as the subject it was found under and the path that closes it.
    ///
    /// The path starts and ends at the same identifier, so the report reads as the walk that proves
    /// the cycle rather than as a set of claims the reader has to trace. Each claim names at most one
    /// predecessor, so the walk is bounded by the number of claims.
    fn find_cycle(&self) -> Option<(String, Vec<String>)> {
        for claim in self.claims.values() {
            let mut path: Vec<String> = Vec::new();
            let mut at = Some(claim);
            while let Some(current) = at {
                if let Some(start) = path.iter().position(|id| id == current.id()) {
                    let mut cycle: Vec<String> = path.split_off(start);
                    cycle.push(current.id().to_owned());
                    return Some((current.subject().to_owned(), cycle));
                }
                path.push(current.id().to_owned());
                at = current.supersedes().and_then(|id| self.claims.get(id));
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::Lineage;
    use crate::claim::Claim;

    fn claim(id: &str, subject: &str) -> Claim {
        Claim::new(id, subject, "the gate is open", "2026-12-26T10:00:00Z").expect("a claim")
    }

    #[test]
    fn a_cycle_reports_the_path_that_closes_it() {
        // Not reachable through append, which requires a predecessor to be held: a chain of records
        // that arrived together is what assemble is for, and a detector that has never fired is a
        // detector nobody has checked.
        let first =
            Claim::superseding("c2", "c1", "s-1", "a", "2026-12-26T10:00:00Z").expect("a claim");
        let second =
            Claim::superseding("c3", "c2", "s-1", "b", "2026-12-26T10:01:00Z").expect("a claim");
        let third =
            Claim::superseding("c1", "c3", "s-1", "c", "2026-12-26T10:02:00Z").expect("a claim");
        let refused =
            Lineage::assemble([first, second, third], []).expect_err("a cycle is refused");
        assert_eq!(refused.code(), "cycle");
        assert!(
            matches!(&refused, crate::Refusal::Cycle { path, .. }
                if path.first() == path.last() && path.len() == 4),
            "{refused:?}"
        );
    }

    #[test]
    fn an_empty_lineage_is_empty_and_resolves_nothing() {
        let lineage = Lineage::new();
        assert!(lineage.is_empty());
        assert_eq!(lineage.claim_count(), 0);
        assert_eq!(lineage.status("c1"), None);
        assert_eq!(lineage.ancestry("c1"), None);
        assert_eq!(
            lineage
                .resolve("s-1")
                .expect_err("nothing is recorded")
                .code(),
            "unknown_subject"
        );
        assert_eq!(
            claim("c1", "s-1").supersedes(),
            None,
            "a first claim names no predecessor"
        );
    }
}
