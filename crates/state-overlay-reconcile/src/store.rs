//! Where the state lives, and the passes that drive it.
//!
//! The reference's three functions take a `*State` and mutate it. That is right for a library and wrong for a
//! deployment: two sweeps would race, and the loser would overwrite the winner's removals. So the store is a
//! seam — [`StateStore`] loads a state and saves one **against the version it was read at** — and
//! [`Reconciler`] is the module that drives the passes through it. [`MemoryStore`] is the default, and it
//! enforces the same compare-and-swap the real ones must.

use std::collections::BTreeMap;
use std::fmt;
use std::sync::Mutex;
use std::time::Duration;

use crate::time::Timestamp;
use crate::{Error, Rejection, State, project, resolve, sweep};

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
/// The save is conditional on the version the caller read. An implementation returns `Ok(false)` when the
/// state has moved — it must not write — and the caller drops its pass rather than overwriting a decision it
/// never saw. This is the shape a lease store uses, for the same reason.
pub trait StateStore {
    /// Read the current state.
    ///
    /// # Errors
    ///
    /// [`StoreError`] when the store cannot be read. "No state yet" is an empty [`State`], not an error.
    fn load(&self) -> Result<State, StoreError>;

    /// Write the state if it is still at `expected_version`, and report whether it was written.
    ///
    /// # Errors
    ///
    /// [`StoreError`] when the write cannot be attempted.
    fn save(&self, state: &State, expected_version: u64) -> Result<bool, StoreError>;
}

/// The in-memory default: a `Mutex` around one state, with the same compare-and-swap a durable store owes.
#[derive(Debug, Default)]
pub struct MemoryStore {
    inner: Mutex<State>,
}

impl MemoryStore {
    /// A store seeded with a state.
    #[must_use]
    pub fn new(state: State) -> Self {
        Self {
            inner: Mutex::new(state),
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
            .clone()
    }
}

impl StateStore for MemoryStore {
    fn load(&self) -> Result<State, StoreError> {
        Ok(self
            .inner
            .lock()
            .map_err(|_| StoreError::new("the in-memory store's lock is poisoned"))?
            .clone())
    }

    fn save(&self, state: &State, expected_version: u64) -> Result<bool, StoreError> {
        let mut held = self
            .inner
            .lock()
            .map_err(|_| StoreError::new("the in-memory store's lock is poisoned"))?;
        if held.version != expected_version {
            return Ok(false);
        }
        *held = state.clone();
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
        Ok(resolve(&self.store.load()?))
    }

    /// Apply a projection and drain what it confirms or overwrote.
    ///
    /// # Errors
    ///
    /// [`Error::StaleProjection`], [`Error::MalformedKey`], [`Error::Conflict`] when another writer moved the
    /// state first, or [`Error::Store`].
    pub fn project(
        &self,
        declared: BTreeMap<String, String>,
        version: u64,
    ) -> Result<Vec<Rejection>, Error> {
        let mut state = self.store.load()?;
        let read_at = state.version;
        let rejections = project(&mut state, declared, version)?;
        if !self.store.save(&state, read_at)? {
            return Err(Error::Conflict);
        }
        Ok(rejections)
    }

    /// Sweep what the projection never resolved.
    ///
    /// # Errors
    ///
    /// [`Error::Conflict`] when another writer moved the state first, or [`Error::Store`].
    pub fn sweep(&self, now: Timestamp) -> Result<Vec<Rejection>, Error> {
        let mut state = self.store.load()?;
        let read_at = state.version;
        let rejections = sweep(&mut state, now, self.max_age);
        if rejections.is_empty() {
            // Nothing to write. Saying so matters: a sweep of a fresh overlay must not advance anything or
            // fail on a version it does not need to touch.
            return Ok(rejections);
        }
        if !self.store.save(&state, read_at)? {
            return Err(Error::Conflict);
        }
        Ok(rejections)
    }

    /// Write one in-flight change.
    ///
    /// # Errors
    ///
    /// [`Error::StaleOverlay`], [`Error::MalformedKey`], [`Error::Conflict`], or [`Error::Store`].
    pub fn overlay(&self, key: &str, entry: crate::Entry) -> Result<(), Error> {
        let mut state = self.store.load()?;
        let read_at = state.version;
        state.overlay(key, entry)?;
        if !self.store.save(&state, read_at)? {
            return Err(Error::Conflict);
        }
        Ok(())
    }

    /// Confirm one key, if it is in flight.
    ///
    /// Idempotent: a key that is not in the overlay is not an error.
    ///
    /// # Errors
    ///
    /// [`Error::MalformedKey`], [`Error::Conflict`], or [`Error::Store`].
    pub fn confirm(&self, key: &str) -> Result<bool, Error> {
        let mut state = self.store.load()?;
        let read_at = state.version;
        if state.confirm(key)?.is_none() {
            return Ok(false);
        }
        if !self.store.save(&state, read_at)? {
            return Err(Error::Conflict);
        }
        Ok(true)
    }

    /// Reject one key, if it is in flight.
    ///
    /// Idempotent: a key that is not in the overlay returns `None`.
    ///
    /// # Errors
    ///
    /// [`Error::MalformedKey`], [`Error::Conflict`], or [`Error::Store`].
    pub fn reject(&self, key: &str, reason: crate::Reason) -> Result<Option<Rejection>, Error> {
        let mut state = self.store.load()?;
        let read_at = state.version;
        let Some(rejection) = state.reject(key, reason)? else {
            return Ok(None);
        };
        if !self.store.save(&state, read_at)? {
            return Err(Error::Conflict);
        }
        Ok(Some(rejection))
    }
}
