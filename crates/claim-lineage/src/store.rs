//! Where the lineage lives, the token that makes a lost write detectable, and the surface a caller
//! uses.
//!
//! [`ClaimStore`] is the seam: load the lineage at a revision, save it conditionally on that revision.
//! [`Lineage`] holds the rules and [`MemoryStore`] is the in-memory implementation the tests use, with
//! the same compare-and-swap a durable store owes. [`Claims`] is the surface: load, apply, commit.
//!
//! Keeping the rules in the state rather than in the surface is deliberate. A second implementation of
//! the seam, or a caller reading a lineage it loaded itself, gets the same answers, because
//! append-only and fork-is-reported are properties of the lineage and not steps somebody remembered to
//! run.
//!
//! # The revision
//!
//! The token is the store's own [`LineageRevision`] and not the content of what it holds. It advances
//! on every successful save, whatever caused it; a caller carries the revision it loaded and a save
//! that finds another one refuses to write. [`MemoryStore`] enforces that with a mutex, which is what
//! a database owes as a transaction or a unique constraint, so a test here is a statement about the
//! contract rather than about a simplified version of it.

use std::fmt;
use std::sync::Mutex;

use crate::Refusal;
use crate::claim::{Claim, Revocation};
use crate::lineage::{ForkReport, Lineage, Resolution, Status};

/// The store's write token.
///
/// Opaque on purpose: a caller carries it from [`ClaimStore::load`] to [`ClaimStore::save`] and never
/// computes one. What a store counts with it is the store's business - a row version, a sequence, a
/// transaction id - as long as every successful save advances it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct LineageRevision(u64);

impl LineageRevision {
    /// The revision a store answers before its first save.
    #[must_use]
    pub const fn initial() -> Self {
        Self(0)
    }

    /// The revision as a number, for a store that persists it.
    #[must_use]
    pub const fn value(self) -> u64 {
        self.0
    }
}

impl fmt::Display for LineageRevision {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "revision {}", self.0)
    }
}

/// Why a store could not be read or written.
///
/// A newtype: the store is implemented outside this crate, and a file and a database have nothing in
/// common to enumerate. [`StoreError::new`] is public so an implementation can build one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoreError(String);

impl StoreError {
    /// Wrap a description.
    pub fn new(message: impl Into<String>) -> Self {
        Self(message.into())
    }

    /// The description.
    #[must_use]
    pub fn message(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for StoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for StoreError {}

/// Where a lineage is kept.
///
/// # The contract
///
/// An implementation owes three things, and the surface and the tests are written against them rather
/// than against [`MemoryStore`]:
///
/// 1. **A load answers a revision.** A save is conditional on it, and a save that finds another
///    revision returns `Ok(false)` **without writing**. A store that cannot compare and write
///    atomically cannot implement this trait honestly.
/// 2. **A save stores what it was given.** The lineage a load answers next is the lineage that was
///    saved, claim for claim, with no field dropped and no order re-derived.
/// 3. **Every successful save advances the revision**, whatever the write was - including a save that
///    writes the same lineage it read, because the revision counts writes and not changes.
///
/// The store holds no rules of its own: what may be appended is decided by [`Lineage`], so a store
/// that faithfully persists a lineage cannot rewrite a claim, revive a revoked one or resolve a fork.
pub trait ClaimStore {
    /// Read the whole lineage and the revision it is at.
    ///
    /// # Errors
    ///
    /// [`StoreError`] when the store cannot be read. "Nothing recorded yet" is an empty [`Lineage`] at
    /// [`LineageRevision::initial`], not an error.
    fn load(&self) -> Result<(Lineage, LineageRevision), StoreError>;

    /// Write the lineage if the store is still at `expected`, and report whether it was written.
    ///
    /// # Errors
    ///
    /// [`StoreError`] when the write cannot be attempted.
    fn save(&self, lineage: &Lineage, expected: LineageRevision) -> Result<bool, StoreError>;
}

/// The in-memory default: a `Mutex` around one lineage and its revision, with the same
/// compare-and-swap a durable store owes.
#[derive(Debug, Default)]
pub struct MemoryStore {
    inner: Mutex<Held>,
}

#[derive(Debug, Default, Clone)]
struct Held {
    lineage: Lineage,
    revision: u64,
}

impl MemoryStore {
    /// An empty store, at [`LineageRevision::initial`].
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// A copy of what the store holds now, for an assertion.
    #[must_use]
    pub fn snapshot(&self) -> Lineage {
        self.state().lineage.clone()
    }

    /// The revision the store is at, for an assertion.
    #[must_use]
    pub fn revision(&self) -> LineageRevision {
        LineageRevision(self.state().revision)
    }

    /// The lock, recovering from a poison rather than panicking on it.
    ///
    /// A poisoned lock means another thread panicked while holding it. This store performs no fallible
    /// work under the lock - a save compares two numbers and assigns two fields, and the clone it
    /// assigns is built before the lock is held - so the value behind a poisoned lock is a whole
    /// lineage at a whole revision, and answering it is better than turning one panic into two. The
    /// crate still contains no `expect`: recovery is a branch, not a promise that cannot fail.
    fn state(&self) -> std::sync::MutexGuard<'_, Held> {
        match self.inner.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        }
    }
}

impl ClaimStore for MemoryStore {
    fn load(&self) -> Result<(Lineage, LineageRevision), StoreError> {
        let state = self.state();
        Ok((state.lineage.clone(), LineageRevision(state.revision)))
    }

    fn save(&self, lineage: &Lineage, expected: LineageRevision) -> Result<bool, StoreError> {
        let mut state = self.state();
        if state.revision != expected.value() {
            return Ok(false);
        }
        state.lineage = lineage.clone();
        // Every successful save moves the token, whatever the write was.
        state.revision = state.revision.saturating_add(1);
        Ok(true)
    }
}

/// The surface a caller uses: load, apply, save conditionally, refuse on a lost write.
///
/// Every writing method does the same three things - load the lineage and its revision, apply the
/// change to that copy, save conditionally - and a save that finds the store moved is
/// [`Refusal::Conflict`], never a silent retry: a retry would apply a claim to a lineage it was not
/// checked against, and the link it was checked against may be the one that changed.
#[derive(Debug)]
pub struct Claims<S: ClaimStore> {
    store: S,
}

impl<S: ClaimStore> Claims<S> {
    /// The surface over a store.
    #[must_use]
    pub fn new(store: S) -> Self {
        Self { store }
    }

    /// The store, for a caller that needs to read it directly.
    #[must_use]
    pub fn store(&self) -> &S {
        &self.store
    }

    /// Record a claim.
    ///
    /// # Errors
    ///
    /// Whatever [`Lineage::append`] refuses, [`Refusal::Store`] or [`Refusal::Conflict`].
    pub fn record(&self, claim: Claim) -> Result<(), Refusal> {
        let (mut lineage, at) = self.store.load()?;
        lineage.append(claim)?;
        self.commit(&lineage, at)
    }

    /// Append the withdrawal of one claim.
    ///
    /// # Errors
    ///
    /// Whatever [`Lineage::revoke`] refuses, [`Refusal::Store`] or [`Refusal::Conflict`].
    pub fn revoke(&self, revocation: Revocation) -> Result<(), Refusal> {
        let (mut lineage, at) = self.store.load()?;
        lineage.revoke(revocation)?;
        self.commit(&lineage, at)
    }

    /// One claim by identifier: the record as it was written, superseded or revoked or neither.
    ///
    /// # Errors
    ///
    /// [`Refusal::UnknownClaim`] when the lineage holds none, or [`Refusal::Store`].
    pub fn recorded(&self, id: &str) -> Result<Claim, Refusal> {
        let (lineage, _) = self.store.load()?;
        lineage
            .claim(id)
            .cloned()
            .ok_or_else(|| Refusal::UnknownClaim(id.to_owned()))
    }

    /// The standing of one claim.
    ///
    /// # Errors
    ///
    /// [`Refusal::UnknownClaim`] when the lineage holds none, or [`Refusal::Store`].
    pub fn standing(&self, id: &str) -> Result<Status, Refusal> {
        let (lineage, _) = self.store.load()?;
        lineage
            .status(id)
            .ok_or_else(|| Refusal::UnknownClaim(id.to_owned()))
    }

    /// Every claim about a subject, in identifier order, superseded and revoked ones included.
    ///
    /// # Errors
    ///
    /// [`Refusal::UnknownSubject`] when the lineage holds no claim about the subject - an empty
    /// history and a mistyped subject are not the same answer - or [`Refusal::Store`].
    pub fn history(&self, subject: &str) -> Result<Vec<Claim>, Refusal> {
        let (lineage, _) = self.store.load()?;
        let history: Vec<Claim> = lineage
            .subject_claims(subject)
            .into_iter()
            .cloned()
            .collect();
        if history.is_empty() {
            return Err(Refusal::UnknownSubject(subject.to_owned()));
        }
        Ok(history)
    }

    /// The chain from one claim back to the first claim of its subject.
    ///
    /// # Errors
    ///
    /// [`Refusal::UnknownClaim`] when the lineage holds none, or [`Refusal::Store`].
    pub fn ancestry(&self, id: &str) -> Result<Vec<Claim>, Refusal> {
        let (lineage, _) = self.store.load()?;
        lineage
            .ancestry(id)
            .map(|chain| chain.into_iter().cloned().collect())
            .ok_or_else(|| Refusal::UnknownClaim(id.to_owned()))
    }

    /// The report for one subject: its current claims and every fork among them.
    ///
    /// # Errors
    ///
    /// [`Refusal::UnknownSubject`] when the lineage holds no claim about the subject, or
    /// [`Refusal::Store`].
    pub fn report(&self, subject: &str) -> Result<ForkReport, Refusal> {
        let (lineage, _) = self.store.load()?;
        lineage.report(subject)
    }

    /// What speaks for one subject now: one claim, a fork, or nothing.
    ///
    /// # Errors
    ///
    /// [`Refusal::UnknownSubject`] when the lineage holds no claim about the subject, or
    /// [`Refusal::Store`].
    pub fn resolve(&self, subject: &str) -> Result<Resolution, Refusal> {
        let (lineage, _) = self.store.load()?;
        lineage.resolve(subject)
    }

    fn commit(&self, lineage: &Lineage, at: LineageRevision) -> Result<(), Refusal> {
        if self.store.save(lineage, at)? {
            Ok(())
        } else {
            Err(Refusal::Conflict)
        }
    }
}
