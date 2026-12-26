//! Published revisions, behind a seam, judged at the version a reference names.
//!
//! The library exists so that "judge against `...@v2`" cannot silently become "judge against whatever
//! is current". [`Library::judge`] resolves the exact [`Reference`] the caller named, evaluates it, and
//! issues a receipt that cites that version and that revision's digest. A version the library does not
//! hold is [`Error::UnknownCriterion`] - never a fall-back to a neighbouring version, because a
//! fall-back is a receipt that cites a standard nobody applied.
//!
//! # A version means one thing
//!
//! [`Library::publish`] refuses to write different bytes under an id and version it already holds
//! ([`Error::RevisionConflict`]). Publishing the *same* bytes again is a no-op: a deployment that
//! loads its standards twice at start-up should not have to ask whether it already did. But a second,
//! different revision under one version makes every receipt that cites it ambiguous about which of the
//! two judged, which is the failure this whole crate is arranged around.
//!
//! # The seams
//!
//! [`Criteria`] is where revisions come from and [`crate::Observations`] is where readings come from.
//! Both are traits declared here with in-memory implementations ([`Library`], [`crate::Observed`]),
//! because the crate may not read a file or a ledger to get either. A deployment that keeps its
//! standards in a store implements `Criteria` over that store and gets the same judging rules.

use std::collections::BTreeMap;
use std::fmt;

use crate::check::Observations;
use crate::criterion::{Criterion, Reference, Version};
use crate::evaluate::Evaluation;
use crate::receipt::Receipt;
use crate::{Error, Rules};

/// Where revisions come from.
///
/// The reference is resolved as a **versioned** pair, so an implementation cannot answer "the latest"
/// without saying so: it either holds that version or it does not.
pub trait Criteria {
    /// The criterion a reference names, at exactly the version it names.
    ///
    /// # Errors
    ///
    /// [`Error::UnknownCriterion`] when the implementation does not hold that revision.
    fn resolve(&self, reference: &Reference) -> Result<Criterion, Error>;
}

/// One judgement: the evaluation and the receipt that cites it.
#[derive(Debug, Clone, PartialEq)]
pub struct Judged {
    /// The full result: each check, the reading it saw, and the verdict.
    pub evaluation: Evaluation,
    /// The citation: the criterion id, the exact version, and the two digests.
    pub receipt: Receipt,
}

impl Judged {
    /// The receipt, as the thing a record carries.
    #[must_use]
    pub fn receipt(&self) -> &Receipt {
        &self.receipt
    }

    /// Whether the criterion held.
    #[must_use]
    pub fn satisfied(&self) -> bool {
        self.evaluation.satisfied()
    }
}

impl fmt::Display for Judged {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.receipt.fmt(f)
    }
}

/// The published revisions of a deployment's standards, in memory.
#[derive(Debug)]
pub struct Library {
    rules: Rules,
    entries: BTreeMap<(String, u32), Criterion>,
}

impl Library {
    /// An empty library for a deployment's rules.
    ///
    /// The rules are built first, so a profile that cannot classify criteria is refused at
    /// construction rather than at the first judgement.
    #[must_use]
    pub fn new(rules: Rules) -> Self {
        Self {
            rules,
            entries: BTreeMap::new(),
        }
    }

    /// The rules this library judges with.
    #[must_use]
    pub fn rules(&self) -> &Rules {
        &self.rules
    }

    /// Publish a revision.
    ///
    /// # Errors
    ///
    /// Every refusal [`Criterion::validate`] names, and [`Error::RevisionConflict`] when the id and
    /// version are already held with different bytes.
    pub fn publish(&mut self, criterion: Criterion) -> Result<(), Error> {
        criterion.validate(&self.rules)?;
        let key = (
            criterion.reference.id.clone(),
            criterion.reference.version.value(),
        );
        let offered = criterion.digest()?;
        if let Some(held) = self.entries.get(&key) {
            let held_digest = held.digest()?;
            if held_digest != offered {
                return Err(Error::RevisionConflict {
                    reference: criterion.reference.token(),
                    held: held_digest,
                    offered,
                });
            }
            // The same bytes under the same version are the same revision; publishing them twice is a
            // no-op rather than a conflict.
            return Ok(());
        }
        self.entries.insert(key, criterion);
        Ok(())
    }

    /// Every version this library holds for one criterion id, in order.
    #[must_use]
    pub fn versions_of(&self, id: &str) -> Vec<Version> {
        self.entries
            .keys()
            .filter(|(held, _)| held == id)
            .filter_map(|(_, version)| Version::of(*version).ok())
            .collect()
    }

    /// Whether this library holds a revision.
    #[must_use]
    pub fn holds(&self, reference: &Reference) -> bool {
        self.entries
            .contains_key(&(reference.id.clone(), reference.version.value()))
    }

    /// Judge a reference against readings, and cite the result.
    ///
    /// # Errors
    ///
    /// [`Error::InvalidCriterion`] when the token is not a versioned criterion reference under these
    /// rules, [`Error::UnknownCriterion`] when the library holds no such revision, and whatever
    /// [`Evaluation::evaluate`] and [`Receipt::issue`] refuse.
    pub fn judge(
        &self,
        reference: &str,
        evaluated_at: &str,
        evaluator: &str,
        observations: &dyn Observations,
    ) -> Result<Judged, Error> {
        let reference = self.rules.reference(reference)?;
        let criterion = self.resolve(&reference)?;
        let evaluation = Evaluation::evaluate(&self.rules, &criterion, observations)?;
        let receipt = Receipt::issue(&evaluation, evaluated_at, evaluator)?;
        Ok(Judged {
            evaluation,
            receipt,
        })
    }
}

impl Criteria for Library {
    fn resolve(&self, reference: &Reference) -> Result<Criterion, Error> {
        self.entries
            .get(&(reference.id.clone(), reference.version.value()))
            .cloned()
            .ok_or_else(|| Error::UnknownCriterion(reference.token()))
    }
}
