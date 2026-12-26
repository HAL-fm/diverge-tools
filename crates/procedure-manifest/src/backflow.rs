//! The backflow queue: a failed step is enqueued, and a drain answers every entry once.
//!
//! # The entry
//!
//! A [`BackflowEntry`] is one failure: the step identity, the coded reason, and the hook that
//! refused when a hook did. It is built from a [`StepOutcome`] and from nothing else, so an entry
//! cannot describe a step that did not run; [`BackflowEntry::from_outcome`] answers `None` for a
//! successful step, which is what keeps a success out of a queue whose whole meaning is failure.
//!
//! # The queue is a set, keyed by the entry's own identity
//!
//! An entry's [`BackflowIdentity`] is derived from its step, its reason and its refusing hook. The
//! queue holds at most one entry per identity, so the same step failing the same way twice is one
//! entry and not two: there is no counter here and no clock, which means the queue cannot tell two
//! occurrences apart and does not pretend to. A second enqueue of a held entry leaves the entry that
//! is there, including the detail the first one recorded.
//!
//! # The drain order, stated
//!
//! A drain answers every entry in **ascending byte order of its identity** and empties the queue. An
//! identity begins with the step identity, so entries come out grouped by step, and within one step
//! by reason code and then by the stage and name of the refusing hook. Because the identity is
//! unique within the queue, the order is total: two queues holding the same entries answer the same
//! order, whatever order they were filled in. A second drain answers nothing, because the first one
//! took the entries - an entry comes back once.
//!
//! # The seam
//!
//! [`BackflowStore`] is the trait this crate needs, declared here and implemented by the caller.
//! [`MemoryBackflow`] is the in-memory implementation the tests use, with the same rules a durable
//! store owes: a set keyed by identity, a drain that empties, and a length that says how much is
//! waiting.

use std::collections::BTreeMap;
use std::fmt;
use std::sync::Mutex;

use crate::Refusal;
use crate::identity::{BackflowIdentity, StepIdentity};
use crate::outcome::{HookRecord, StepOutcome};

/// Why the queue could not be read or written.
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

/// One failed step, waiting to be picked up.
///
/// See the [module docs](self) for what the queue does with it. The fields are read-only: an entry
/// is written once and drained once, and nothing rewrites one in place.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackflowEntry {
    step: StepIdentity,
    code: String,
    detail: Option<String>,
    hook: Option<HookRecord>,
    identity: BackflowIdentity,
}

impl BackflowEntry {
    /// The entry for a failed outcome, or `None` when the step succeeded.
    ///
    /// This is the only constructor, and it reads the failure out of the evidence rather than taking
    /// it from the caller: an entry cannot name a step that did not fail, and a successful step
    /// cannot reach the queue at all.
    #[must_use]
    pub fn from_outcome(outcome: &StepOutcome) -> Option<Self> {
        let evidence = outcome.evidence();
        if !evidence.status().is_failure() {
            return None;
        }
        let refusal = evidence
            .hook()
            .map(|record| (record.stage().as_str(), record.hook().name()));
        Some(Self {
            step: evidence.step().clone(),
            code: evidence.code().to_owned(),
            detail: evidence.detail().map(str::to_owned),
            hook: evidence.hook().cloned(),
            identity: BackflowIdentity::of(evidence.step(), evidence.code(), refusal),
        })
    }

    /// The step that failed.
    #[must_use]
    pub fn step(&self) -> &StepIdentity {
        &self.step
    }

    /// The coded reason the step failed with.
    #[must_use]
    pub fn code(&self) -> &str {
        &self.code
    }

    /// The detail the seam supplied, when it supplied one.
    #[must_use]
    pub fn detail(&self) -> Option<&str> {
        self.detail.as_deref()
    }

    /// The hook that refused, when a hook did.
    #[must_use]
    pub fn hook(&self) -> Option<&HookRecord> {
        self.hook.as_ref()
    }

    /// The entry's identity: the key the queue holds it under and the order it drains in.
    #[must_use]
    pub fn identity(&self) -> &BackflowIdentity {
        &self.identity
    }
}

impl fmt::Display for BackflowEntry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} {}", self.step, self.code)?;
        match &self.hook {
            Some(record) => write!(f, " ({record})"),
            None => Ok(()),
        }
    }
}

/// Where failed steps wait.
///
/// # The contract
///
/// An implementation owes four things, and the surface and the tests are written against them rather
/// than against [`MemoryBackflow`]:
///
/// 1. **One entry per identity.** An enqueue of an entry the queue already holds stores nothing and
///    answers `Ok`: the held entry, including its detail, stays as it was.
/// 2. **A drain empties.** The entries a drain answers are gone from the queue when it returns, so a
///    second drain answers nothing and an entry is answered exactly once.
/// 3. **A drain is ordered.** Entries are answered in ascending byte order of
///    [`BackflowEntry::identity`], never in insertion order, so two queues holding the same entries
///    answer the same order.
/// 4. **A failure is reported.** A store that cannot read or write answers [`StoreError`], and never
///    an empty list, which would read as "nothing is waiting".
pub trait BackflowStore {
    /// Queue one failed step's entry.
    ///
    /// # Errors
    ///
    /// [`StoreError`] when the write cannot be attempted.
    fn enqueue(&self, entry: BackflowEntry) -> Result<(), StoreError>;

    /// Take every waiting entry, in ascending identity order, and empty the queue.
    ///
    /// # Errors
    ///
    /// [`StoreError`] when the read cannot be attempted.
    fn drain(&self) -> Result<Vec<BackflowEntry>, StoreError>;

    /// How many entries are waiting.
    ///
    /// # Errors
    ///
    /// [`StoreError`] when the read cannot be attempted.
    fn queued(&self) -> Result<usize, StoreError>;
}

/// The in-memory default: a `Mutex` around one ordered map, keyed by entry identity.
///
/// A `BTreeMap` and not a `Vec`, because the drain order is the key order and a map that arrives
/// sorted cannot forget to sort. The mutex is what makes a concurrent enqueue and drain safe in the
/// same way a database owes a transaction.
#[derive(Debug, Default)]
pub struct MemoryBackflow {
    held: Mutex<BTreeMap<String, BackflowEntry>>,
}

impl MemoryBackflow {
    /// An empty queue.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// A copy of what is waiting, in identity order, without draining it.
    ///
    /// # Errors
    ///
    /// [`Refusal::Store`] when the lock is poisoned, which means another thread panicked while
    /// holding it and the map may be half-written.
    pub fn snapshot(&self) -> Result<Vec<BackflowEntry>, Refusal> {
        let held = self.lock()?;
        Ok(held.values().cloned().collect())
    }

    /// The lock, or the refusal that says why it could not be taken.
    fn lock(&self) -> Result<std::sync::MutexGuard<'_, BTreeMap<String, BackflowEntry>>, Refusal> {
        self.held
            .lock()
            .map_err(|_| Refusal::Store(StoreError::new("the in-memory queue's lock is poisoned")))
    }
}

impl BackflowStore for MemoryBackflow {
    fn enqueue(&self, entry: BackflowEntry) -> Result<(), StoreError> {
        let mut held = self
            .held
            .lock()
            .map_err(|_| StoreError::new("the in-memory queue's lock is poisoned"))?;
        // One entry per identity: a repeat of a held entry leaves the held one alone.
        held.entry(entry.identity().as_str().to_owned())
            .or_insert(entry);
        Ok(())
    }

    fn drain(&self) -> Result<Vec<BackflowEntry>, StoreError> {
        let mut held = self
            .held
            .lock()
            .map_err(|_| StoreError::new("the in-memory queue's lock is poisoned"))?;
        Ok(std::mem::take(&mut *held).into_values().collect())
    }

    fn queued(&self) -> Result<usize, StoreError> {
        let held = self
            .held
            .lock()
            .map_err(|_| StoreError::new("the in-memory queue's lock is poisoned"))?;
        Ok(held.len())
    }
}
