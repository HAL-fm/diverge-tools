//! Where records live, the rules the queue keeps, and the token that makes a lost write detectable.
//!
//! [`DlqStore`] is the seam: load the queue at a revision, save it conditionally on that revision.
//! [`Queue`] holds the records and the dispositions and is the only place the two properties this
//! crate exists for are enforced - one record per identifier with no rewrite, one disposition per
//! outcome - and [`MemoryStore`] is the in-memory implementation the tests use, with the same
//! compare-and-swap a durable store owes.
//!
//! Keeping the rules in the state rather than in the surface is deliberate: a second implementation
//! of the surface, or a caller reading a queue it loaded itself, gets the same answers, because the
//! invariant is a property of the queue and not a step somebody remembered to run.
//!
//! # Append-only, and why there is no update
//!
//! A record's identifier is never written twice. A retry is a new record whose
//! [`linked_id`](crate::DeadLetter::linked_id) names the original, so an attempt that happened stays
//! exactly as it was written and the chain is the history. There is no `replace`, no `delete`, and
//! no method that takes a record and a new value: a store that cannot express the rewrite cannot
//! perform it by accident.
//!
//! # The revision
//!
//! The token is the store's own [`QueueRevision`] and not the content of what it holds. It advances
//! on every successful save, whatever caused it; a caller carries the revision it loaded and a save
//! that finds another one refuses to write. [`MemoryStore`] enforces that with a mutex, which is what
//! a database owes as a unique constraint or a transaction, so a test here is a statement about the
//! contract rather than about a simplified version of it.

use std::collections::BTreeMap;
use std::fmt;
use std::sync::Mutex;

use crate::disposition::{Disposition, DispositionView};
use crate::notice::{AllowList, NoticeBody};
use crate::record::DeadLetter;
use crate::{Refusal, check_token};

/// The store's write token.
///
/// Opaque on purpose: a caller carries it from [`DlqStore::load`] to [`DlqStore::save`] and never
/// computes one. What a store counts with it is the store's business - a row version, a sequence, a
/// transaction id - as long as every successful save advances it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct QueueRevision(u64);

impl QueueRevision {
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

impl fmt::Display for QueueRevision {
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

/// Where records and dispositions are kept.
///
/// # The contract
///
/// An implementation owes three things, and the surface and the tests are written against them
/// rather than against [`MemoryStore`]:
///
/// 1. **A load answers a revision.** A save is conditional on it, and a save that finds another
///    revision returns `Ok(false)` **without writing**. A store that cannot compare and write
///    atomically cannot implement this trait honestly.
/// 2. **A save stores what it was given.** The queue that a load answers next is the queue that was
///    saved, byte for byte, with no field dropped and no order re-derived.
/// 3. **Every successful save advances the revision**, whatever the write was - including a save that
///    writes the same queue it read, because the revision counts writes and not changes.
///
/// The store holds no rules of its own: what may be appended is decided by [`Queue`], so a store that
/// faithfully persists a queue cannot introduce a second disposition or rewrite a record.
pub trait DlqStore {
    /// Read the whole queue and the revision it is at.
    ///
    /// # Errors
    ///
    /// [`StoreError`] when the store cannot be read. "Nothing recorded yet" is an empty [`Queue`] at
    /// [`QueueRevision::initial`], not an error.
    fn load(&self) -> Result<(Queue, QueueRevision), StoreError>;

    /// Write the queue if the store is still at `expected`, and report whether it was written.
    ///
    /// # Errors
    ///
    /// [`StoreError`] when the write cannot be attempted.
    fn save(&self, queue: &Queue, expected: QueueRevision) -> Result<bool, StoreError>;
}

/// The queue: every record, every disposition, and the invariants between them.
///
/// Both maps are keyed by a string the caller chose, and both are ordered maps so that a listing is
/// deterministic without sorting at every call site.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Queue {
    records: BTreeMap<String, DeadLetter>,
    dispositions: BTreeMap<String, Disposition>,
}

impl Queue {
    /// An empty queue.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// The record under an identifier, if the queue holds one.
    #[must_use]
    pub fn record(&self, id: &str) -> Option<&DeadLetter> {
        self.records.get(id)
    }

    /// Every record, in identifier order.
    pub fn records(&self) -> impl Iterator<Item = &DeadLetter> {
        self.records.values()
    }

    /// How many records the queue holds.
    #[must_use]
    pub fn record_count(&self) -> usize {
        self.records.len()
    }

    /// The disposition stored under an outcome, if there is one.
    #[must_use]
    pub fn disposition(&self, outcome: &str) -> Option<&Disposition> {
        self.dispositions.get(outcome)
    }

    /// Every disposition, in outcome order.
    pub fn dispositions(&self) -> impl Iterator<Item = &Disposition> {
        self.dispositions.values()
    }

    /// How many dispositions the queue holds.
    #[must_use]
    pub fn disposition_count(&self) -> usize {
        self.dispositions.len()
    }

    /// Whether the queue holds nothing at all.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.records.is_empty() && self.dispositions.is_empty()
    }

    /// Every record of one chain, in attempt order: the original first, then its retries.
    ///
    /// The identifier may name any member of the chain, not only the original: it is resolved to the
    /// original and the whole chain is answered. That is the point of linking every retry to the
    /// original rather than to its parent - reading a chain never depends on finding the root first.
    #[must_use]
    pub fn chain(&self, id: &str) -> Vec<&DeadLetter> {
        let Some(record) = self.records.get(id) else {
            return Vec::new();
        };
        let root = record.root_id();
        let mut chain: Vec<&DeadLetter> = self
            .records
            .values()
            .filter(|other| other.root_id() == root)
            .collect();
        chain.sort_by(|left, right| {
            left.attempt()
                .cmp(&right.attempt())
                .then_with(|| left.id().cmp(right.id()))
        });
        chain
    }

    /// The view of one outcome, if the queue holds a record of it.
    #[must_use]
    pub fn view(&self, outcome: &str) -> Option<DispositionView> {
        let mut records: Vec<DeadLetter> = self
            .records
            .values()
            .filter(|record| record.outcome() == outcome)
            .cloned()
            .collect();
        if records.is_empty() {
            return None;
        }
        records.sort_by(|left, right| {
            left.attempt()
                .cmp(&right.attempt())
                .then_with(|| left.id().cmp(right.id()))
        });
        Some(DispositionView::new(
            outcome.to_owned(),
            records,
            self.dispositions.get(outcome).cloned(),
        ))
    }

    /// Append the original record of an outcome.
    ///
    /// # Errors
    ///
    /// [`Refusal::RetryAsRoot`] when the record is a retry - it carries a `linked_id`, or is numbered
    /// past the first attempt - because a retry is created by [`Self::requeue`] and never landed
    /// directly, [`Refusal::DuplicateRecord`] when the identifier is already held - a record is
    /// append-only and is never rewritten - or [`Refusal::OutcomeAlreadyLanded`] when the outcome
    /// already has a record, because a second attempt on an outcome is a requeue and not a second
    /// original.
    pub fn land(&mut self, record: DeadLetter) -> Result<(), Refusal> {
        // The root check runs first: a retry offered as an original is the specific fault, and
        // reporting it as a duplicate or a second original would name the wrong thing.
        if record.linked_id().is_some() || record.attempt() != 1 {
            return Err(Refusal::RetryAsRoot(record.id().to_owned()));
        }
        if self.records.contains_key(record.id()) {
            return Err(Refusal::DuplicateRecord(record.id().to_owned()));
        }
        if self
            .records
            .values()
            .any(|held| held.outcome() == record.outcome())
        {
            return Err(Refusal::OutcomeAlreadyLanded(record.outcome().to_owned()));
        }
        self.records.insert(record.id().to_owned(), record);
        Ok(())
    }

    /// Append a retry of a chain and answer it.
    ///
    /// The new record links to the **original**, carries the next attempt number, inherits the
    /// outcome, the reason and the fields, and is identified by `<original id>#<attempt>`. Nothing is
    /// written to any record the queue already holds: the original keeps the bytes it landed with,
    /// and the chain grows beside it.
    ///
    /// # Errors
    ///
    /// [`Refusal::UnknownRecord`] when the identifier is not held, [`Refusal::OutcomeAbandoned`] when
    /// the outcome was decided as abandoned, [`Refusal::AttemptExhausted`] when the attempt number
    /// cannot advance, [`Refusal::InvalidTimestamp`] when the instant is malformed, or
    /// [`Refusal::DuplicateRecord`] when the derived identifier is already held.
    pub fn requeue(&mut self, id: &str, at: &str) -> Result<DeadLetter, Refusal> {
        check_token("id", id)?;
        let record = self
            .records
            .get(id)
            .ok_or_else(|| Refusal::UnknownRecord(id.to_owned()))?;
        let root_id = record.root_id().to_owned();
        let outcome = record.outcome().to_owned();
        if let Some(disposition) = self.dispositions.get(&outcome)
            && disposition.decision().is_abandonment()
        {
            return Err(Refusal::OutcomeAbandoned(outcome));
        }
        let attempt = self
            .chain(&root_id)
            .iter()
            .map(|held| held.attempt())
            .max()
            .unwrap_or(1)
            .checked_add(1)
            .ok_or(Refusal::AttemptExhausted)?;
        let root = self
            .records
            .get(&root_id)
            .ok_or_else(|| Refusal::UnknownRecord(root_id.clone()))?;
        let retry = DeadLetter::retry(root, attempt, at)?;
        if self.records.contains_key(retry.id()) {
            return Err(Refusal::DuplicateRecord(retry.id().to_owned()));
        }
        self.records.insert(retry.id().to_owned(), retry.clone());
        Ok(retry)
    }

    /// Store the one decision about an outcome.
    ///
    /// # Errors
    ///
    /// [`Refusal::UnknownOutcome`] when the queue holds no record of the outcome - a decision needs a
    /// subject - or [`Refusal::DuplicateDisposition`] when one is already stored, which is the whole
    /// of the exactly-one rule: the first decision stands and the second is refused rather than
    /// replacing it.
    pub fn decide(&mut self, disposition: Disposition) -> Result<(), Refusal> {
        let outcome = disposition.outcome().to_owned();
        if !self
            .records
            .values()
            .any(|record| record.outcome() == outcome)
        {
            return Err(Refusal::UnknownOutcome(outcome));
        }
        if self.dispositions.contains_key(&outcome) {
            return Err(Refusal::DuplicateDisposition(outcome));
        }
        self.dispositions.insert(outcome, disposition);
        Ok(())
    }
}

/// The in-memory default: a `Mutex` around one queue and its revision, with the same
/// compare-and-swap a durable store owes.
#[derive(Debug, Default)]
pub struct MemoryStore {
    inner: Mutex<Held>,
}

#[derive(Debug, Default, Clone)]
struct Held {
    queue: Queue,
    revision: u64,
}

impl MemoryStore {
    /// An empty store, at [`QueueRevision::initial`].
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// A copy of what the store holds now, for an assertion.
    ///
    /// # Panics
    ///
    /// Panics when the lock is poisoned, which means another thread panicked while holding it: the
    /// queue may be half-written and continuing would be worse than stopping.
    #[must_use]
    pub fn snapshot(&self) -> Queue {
        self.inner
            .lock()
            .expect("the in-memory store's lock is not poisoned")
            .queue
            .clone()
    }

    /// The revision the store is at, for an assertion.
    ///
    /// # Panics
    ///
    /// As [`MemoryStore::snapshot`].
    #[must_use]
    pub fn revision(&self) -> QueueRevision {
        QueueRevision(
            self.inner
                .lock()
                .expect("the in-memory store's lock is not poisoned")
                .revision,
        )
    }
}

impl DlqStore for MemoryStore {
    fn load(&self) -> Result<(Queue, QueueRevision), StoreError> {
        let held = self
            .inner
            .lock()
            .map_err(|_| StoreError::new("the in-memory store's lock is poisoned"))?;
        Ok((held.queue.clone(), QueueRevision(held.revision)))
    }

    fn save(&self, queue: &Queue, expected: QueueRevision) -> Result<bool, StoreError> {
        let mut held = self
            .inner
            .lock()
            .map_err(|_| StoreError::new("the in-memory store's lock is poisoned"))?;
        if held.revision != expected.value() {
            return Ok(false);
        }
        held.queue = queue.clone();
        // Every successful save moves the token, whatever the write was.
        held.revision = held.revision.saturating_add(1);
        Ok(true)
    }
}

/// The surface a caller uses: load, apply, save conditionally, refuse on a lost write.
///
/// Every writing method does the same three things - load the queue and its revision, apply the
/// change to that copy, save conditionally - and a save that finds the store moved is
/// [`Refusal::Conflict`], never a silent retry: a retry would apply a decision to a queue it was not
/// made against.
#[derive(Debug)]
pub struct DeadLetters<S: DlqStore> {
    store: S,
}

impl<S: DlqStore> DeadLetters<S> {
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

    /// Append the original record of an outcome.
    ///
    /// # Errors
    ///
    /// Whatever [`Queue::land`] refuses, [`Refusal::Store`] or [`Refusal::Conflict`].
    pub fn land(&self, record: DeadLetter) -> Result<(), Refusal> {
        let (mut queue, at) = self.store.load()?;
        queue.land(record)?;
        self.commit(&queue, at)
    }

    /// Ask for another attempt, and answer the retry that was appended.
    ///
    /// # Errors
    ///
    /// Whatever [`Queue::requeue`] refuses, [`Refusal::Store`] or [`Refusal::Conflict`].
    pub fn requeue(&self, id: &str, at: &str) -> Result<DeadLetter, Refusal> {
        let (mut queue, revision) = self.store.load()?;
        let retry = queue.requeue(id, at)?;
        self.commit(&queue, revision)?;
        Ok(retry)
    }

    /// Store the one decision about an outcome.
    ///
    /// # Errors
    ///
    /// Whatever [`Queue::decide`] refuses, [`Refusal::Store`] or [`Refusal::Conflict`].
    pub fn decide(&self, disposition: Disposition) -> Result<(), Refusal> {
        let (mut queue, at) = self.store.load()?;
        queue.decide(disposition)?;
        self.commit(&queue, at)
    }

    /// The record under an identifier.
    ///
    /// # Errors
    ///
    /// [`Refusal::UnknownRecord`] when the queue holds none, or [`Refusal::Store`].
    pub fn record(&self, id: &str) -> Result<DeadLetter, Refusal> {
        let (queue, _) = self.store.load()?;
        queue
            .record(id)
            .cloned()
            .ok_or_else(|| Refusal::UnknownRecord(id.to_owned()))
    }

    /// The chain a record belongs to, in attempt order.
    ///
    /// # Errors
    ///
    /// [`Refusal::UnknownRecord`] when the queue holds none - an empty chain and a mistyped
    /// identifier are not the same answer - or [`Refusal::Store`].
    pub fn chain(&self, id: &str) -> Result<Vec<DeadLetter>, Refusal> {
        let (queue, _) = self.store.load()?;
        let chain: Vec<DeadLetter> = queue.chain(id).into_iter().cloned().collect();
        if chain.is_empty() {
            return Err(Refusal::UnknownRecord(id.to_owned()));
        }
        Ok(chain)
    }

    /// The view of one outcome: what it was, why it landed, what was decided.
    ///
    /// # Errors
    ///
    /// [`Refusal::UnknownOutcome`] when the queue holds no record of it, or [`Refusal::Store`].
    pub fn view(&self, outcome: &str) -> Result<DispositionView, Refusal> {
        let (queue, _) = self.store.load()?;
        queue
            .view(outcome)
            .ok_or_else(|| Refusal::UnknownOutcome(outcome.to_owned()))
    }

    /// The decision about an outcome, when one has been taken.
    ///
    /// `Ok(None)` is a normal answer: an outcome nobody has decided about is the reason a queue
    /// exists. It is not the same as an unknown outcome, which is refused.
    ///
    /// # Errors
    ///
    /// [`Refusal::UnknownOutcome`] when the queue holds no record of it, or [`Refusal::Store`].
    pub fn disposition(&self, outcome: &str) -> Result<Option<Disposition>, Refusal> {
        let (queue, _) = self.store.load()?;
        if queue.view(outcome).is_none() {
            return Err(Refusal::UnknownOutcome(outcome.to_owned()));
        }
        Ok(queue.disposition(outcome).cloned())
    }

    /// The notice for one record, built only from the allow-listed fields.
    ///
    /// # Errors
    ///
    /// [`Refusal::UnknownRecord`], [`Refusal::EmptyNotice`], or [`Refusal::Store`].
    pub fn notice(&self, id: &str, allow: &AllowList) -> Result<NoticeBody, Refusal> {
        let (queue, _) = self.store.load()?;
        let record = queue
            .record(id)
            .ok_or_else(|| Refusal::UnknownRecord(id.to_owned()))?;
        record.notice(allow)
    }

    fn commit(&self, queue: &Queue, at: QueueRevision) -> Result<(), Refusal> {
        if self.store.save(queue, at)? {
            Ok(())
        } else {
            Err(Refusal::Conflict)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Queue, QueueRevision};
    use crate::record::{DeadLetter, Reason};
    use crate::{DlqStore, MemoryStore, Refusal};

    fn record(id: &str) -> DeadLetter {
        DeadLetter::landed(
            id,
            "out-1",
            Reason::new("upstream_timeout").expect("a coded reason"),
            "2026-12-26T10:00:00Z",
            [("target", "payments")],
        )
        .expect("a record")
    }

    #[test]
    fn an_attempt_number_that_cannot_advance_is_refused() {
        // Not reachable through the public surface: the chain would have to reach 2^32 attempts
        // first, which is a number no queue will hold. The path exists so that the counter refuses
        // rather than wrapping to attempt 1 and colliding with an identifier already held, and a
        // refusal that has never been run is a refusal nobody has checked.
        let mut queue = Queue::new();
        queue.land(record("out-1")).expect("the original lands");
        let root = queue.record("out-1").expect("it is held").clone();
        let last = DeadLetter::retry(&root, u32::MAX, "2026-12-26T10:30:00Z")
            .expect("a retry at the last attempt");
        assert!(
            queue
                .records
                .insert(last.id().to_owned(), last.clone())
                .is_none()
        );
        let refused: Result<_, Refusal> = queue.requeue("out-1", "2026-12-26T11:00:00Z");
        assert_eq!(refused.expect_err("exhausted").code(), "attempt_exhausted");
        // Nothing was appended by a requeue that could not be numbered.
        assert_eq!(queue.record_count(), 2);
    }

    #[test]
    fn an_empty_store_is_empty_at_the_initial_revision() {
        let store = MemoryStore::new();
        let (queue, at) = store.load().expect("it loads");
        assert!(queue.is_empty());
        assert_eq!(queue.record_count(), 0);
        assert_eq!(queue.disposition_count(), 0);
        assert_eq!(at, QueueRevision::initial());
    }
}
