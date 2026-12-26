//! Where the state lives, and the passes that drive it.
//!
//! The reference's three functions take a `*State` and mutate it. That is right for a library and wrong for a
//! deployment: two sweeps would race, and the loser would overwrite the winner's removals. So the store is a
//! seam — and the token that makes a race detectable is the store's own **revision**, not the state's
//! version.
//!
//! The two numbers are different things, and conflating them hides exactly the races this exists to catch:
//!
//! - [`crate::State::version`] is the **declared projection** version. It advances only when a projection
//!   lands, and it is what an overlay's authorship is checked against.
//! - [`StoreRevision`] is the store's token for **every write**: a projection, an overlay, a confirmation, a
//!   rejection, a sweep. It advances on every successful save, whatever caused it.
//!
//! Using the projection version as the compare-and-swap token lets two sweeps load the same state at version
//! 3, both compute, and both save — the second silently clobbering the first — because neither changed the
//! projection version. The revision cannot be fooled that way: every save moves it.

use std::collections::BTreeMap;
use std::fmt;
use std::sync::Mutex;
use std::time::Duration;

use crate::time::Timestamp;
use crate::{Error, Rejection, State, project, resolve, sweep};

/// The store's write token.
///
/// Opaque on purpose: a caller carries it from [`StateStore::load`] to [`StateStore::save`] and never
/// computes one. What a store counts with it is the store's business — a row version, a sequence, a
/// transaction id — as long as every successful save advances it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct StoreRevision(u64);

impl StoreRevision {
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

impl fmt::Display for StoreRevision {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "revision {}", self.0)
    }
}

/// Why a store could not be read or written.
///
/// A newtype: the store is implemented outside this crate, and a file and a database have nothing in common
/// to enumerate. [`StoreError::new`] is public so an implementation can build one.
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

/// Where a reconciled state is kept.
///
/// A load answers the state **and the revision it was read at**. A save is conditional on that revision: an
/// implementation returns `Ok(false)` when the store has moved — and must not write — so the caller drops its
/// pass rather than overwriting a decision it never saw. Every successful save advances the revision,
/// whatever the pass was: a sweep that removed one entry and a projection that replaced the base both count.
pub trait StateStore {
    /// Read the current state and the revision it is at.
    ///
    /// # Errors
    ///
    /// [`StoreError`] when the store cannot be read. "No state yet" is an empty [`State`] at
    /// [`StoreRevision::initial`], not an error.
    fn load(&self) -> Result<(State, StoreRevision), StoreError>;

    /// Write the state if the store is still at `expected`, and report whether it was written.
    ///
    /// # Errors
    ///
    /// [`StoreError`] when the write cannot be attempted.
    fn save(&self, state: &State, expected: StoreRevision) -> Result<bool, StoreError>;
}

/// The in-memory default: a `Mutex` around one state and its revision, with the same compare-and-swap a
/// durable store owes.
#[derive(Debug, Default)]
pub struct MemoryStore {
    inner: Mutex<Held>,
}

#[derive(Debug, Default, Clone)]
struct Held {
    state: State,
    revision: u64,
}

impl MemoryStore {
    /// A store seeded with a state, at [`StoreRevision::initial`].
    #[must_use]
    pub fn new(state: State) -> Self {
        Self {
            inner: Mutex::new(Held {
                state,
                revision: StoreRevision::initial().value(),
            }),
        }
    }

    /// A copy of what the store holds now, for an assertion.
    ///
    /// # Panics
    ///
    /// Panics when the lock is poisoned, which means another thread panicked while holding it: the state may
    /// be half-written and continuing would be worse than stopping.
    #[must_use]
    pub fn snapshot(&self) -> State {
        self.inner
            .lock()
            .expect("the store lock is not poisoned")
            .state
            .clone()
    }

    /// The revision the store is at, for an assertion.
    ///
    /// # Panics
    ///
    /// As [`MemoryStore::snapshot`].
    #[must_use]
    pub fn revision(&self) -> StoreRevision {
        StoreRevision(
            self.inner
                .lock()
                .expect("the store lock is not poisoned")
                .revision,
        )
    }
}

impl StateStore for MemoryStore {
    fn load(&self) -> Result<(State, StoreRevision), StoreError> {
        let held = self
            .inner
            .lock()
            .map_err(|_| StoreError::new("the in-memory store's lock is poisoned"))?;
        Ok((held.state.clone(), StoreRevision(held.revision)))
    }

    fn save(&self, state: &State, expected: StoreRevision) -> Result<bool, StoreError> {
        let mut held = self
            .inner
            .lock()
            .map_err(|_| StoreError::new("the in-memory store's lock is poisoned"))?;
        if held.revision != expected.value() {
            return Ok(false);
        }
        held.state = state.clone();
        // Every successful save moves the token, whatever the pass was.
        held.revision = held.revision.saturating_add(1);
        Ok(true)
    }
}

/// Drives the two passes over a store, with the staleness bound the deployment configured.
#[derive(Debug)]
pub struct Reconciler<S: StateStore> {
    store: S,
    max_age: Duration,
}

impl<S: StateStore> Reconciler<S> {
    /// A reconciler over a store.
    #[must_use]
    pub fn new(store: S, max_age: Duration) -> Self {
        Self { store, max_age }
    }

    /// The bound the sweep applies.
    #[must_use]
    pub fn max_age(&self) -> Duration {
        self.max_age
    }

    /// The store, for an assertion or a caller that needs to read it directly.
    #[must_use]
    pub fn store(&self) -> &S {
        &self.store
    }

    /// The view a client reads.
    ///
    /// # Errors
    ///
    /// [`Error::Store`] when the state cannot be read.
    pub fn resolve(&self) -> Result<BTreeMap<String, String>, Error> {
        Ok(resolve(&self.store.load()?.0))
    }

    /// Apply a projection and drain what it confirms or overwrote.
    ///
    /// # Errors
    ///
    /// [`Error::StaleProjection`], [`Error::MalformedKey`], [`Error::Conflict`] when another write landed
    /// first, or [`Error::Store`].
    pub fn project(
        &self,
        declared: BTreeMap<String, String>,
        version: u64,
    ) -> Result<Vec<Rejection>, Error> {
        let (mut state, at) = self.store.load()?;
        let rejections = project(&mut state, declared, version)?;
        self.commit(&state, at)?;
        Ok(rejections)
    }

    /// Sweep what the projection never resolved.
    ///
    /// A sweep that removed nothing does not save, so it does not claim a revision: a store that counts
    /// writes would otherwise see one every thirty minutes forever.
    ///
    /// # Errors
    ///
    /// [`Error::Conflict`] when another write landed first, or [`Error::Store`].
    pub fn sweep(&self, now: Timestamp) -> Result<Vec<Rejection>, Error> {
        let (mut state, at) = self.store.load()?;
        let rejections = sweep(&mut state, now, self.max_age);
        if rejections.is_empty() {
            return Ok(rejections);
        }
        self.commit(&state, at)?;
        Ok(rejections)
    }

    /// Write one in-flight change.
    ///
    /// # Errors
    ///
    /// [`Error::StaleOverlay`], [`Error::MalformedKey`], [`Error::Conflict`], or [`Error::Store`].
    pub fn overlay(&self, key: &str, entry: crate::Entry) -> Result<(), Error> {
        let (mut state, at) = self.store.load()?;
        state.overlay(key, entry)?;
        self.commit(&state, at)
    }

    /// Confirm one key, if it is in flight.
    ///
    /// Idempotent: a key that is not in the overlay is not an error, and confirms nothing — so it claims no
    /// revision either.
    ///
    /// # Errors
    ///
    /// [`Error::MalformedKey`], [`Error::Conflict`], or [`Error::Store`].
    pub fn confirm(&self, key: &str) -> Result<bool, Error> {
        let (mut state, at) = self.store.load()?;
        if state.confirm(key)?.is_none() {
            return Ok(false);
        }
        self.commit(&state, at)?;
        Ok(true)
    }

    /// Reject one key, if it is in flight.
    ///
    /// Idempotent: a key that is not in the overlay returns `None` and claims no revision.
    ///
    /// # Errors
    ///
    /// [`Error::MalformedKey`], [`Error::Conflict`], or [`Error::Store`].
    pub fn reject(&self, key: &str, reason: crate::Reason) -> Result<Option<Rejection>, Error> {
        let (mut state, at) = self.store.load()?;
        let Some(rejection) = state.reject(key, reason)? else {
            return Ok(None);
        };
        self.commit(&state, at)?;
        Ok(Some(rejection))
    }

    fn commit(&self, state: &State, at: StoreRevision) -> Result<(), Error> {
        if self.store.save(state, at)? {
            Ok(())
        } else {
            Err(Error::Conflict)
        }
    }
}
