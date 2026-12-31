//! A declared state, a sparse overlay of in-flight changes, and the two passes that drain it.
//!
//! The model, as the reference states it:
//!
//! - **declared** is the base. It is written only by a projection, never by a client.
//! - **backflow** is a delta: only the keys something changed that the base has not yet confirmed. Absence
//!   means "fall through to declared", so a deletion has to be an explicit tombstone — otherwise deleting
//!   and not-yet-saying would be the same thing.
//!
//! A read resolves each key from backflow when it is there, otherwise from declared, and hides what a
//! tombstone names. Two passes drain the overlay, and every entry leaves by exactly one of them:
//!
//! - [`project`] — the happy path. When a fresh projection lands, an entry that the projection now agrees
//!   with is confirmed and removed. The resolved view does not change; the value moved from overlay to base.
//!   An entry the projection *overwrote* with a different value never stuck, and leaves as a rejection.
//!   Anything the projection did not speak about stays.
//! - [`sweep`] — the backstop. An entry older than the bound leaves as a rejection whether or not anything
//!   ever looked at it. A removal this way **does** change the resolved view: it snaps back to declared.
//!
//! # Fail closed
//!
//! The reference is three functions over a map and refuses nothing. This crate adds the refusals the
//! contract names, and keeps every one of them out of the reference's behaviour when they are not triggered:
//!
//! - **A malformed key** ([`Error::MalformedKey`]) — an empty key, a key with whitespace or a control
//!   character, a key over 255 bytes, or a key that begins or ends with `/`. Keys arrive from outside the
//!   crate as text, so this is checked where they come in, before any of them can reach a map.
//! - **A projection that does not advance the version** ([`Error::StaleProjection`]) — including a replay of
//!   the version the state already holds. A replayed projection would resurrect a base that has since moved,
//!   and the overlay would then be confirmed against state nobody wrote.
//! - **An overlay written against a version the state is no longer at** ([`Error::StaleOverlay`]) — the
//!   caller's entry was authored against a base that has since been replaced, so confirming it later would
//!   confirm the wrong thing.
//! - **A lost compare-and-swap** ([`Error::Conflict`]) — when the [`store`] seam reports that another write
//!   landed between the load and the save. The pass is dropped rather than overwriting a decision it never
//!   saw. The token is the store's [`StoreRevision`], not [`State::version`]: every pass writes — a sweep, an
//!   overlay, a confirmation, a rejection — while the projection version moves only when a projection lands,
//!   so a version-keyed compare-and-swap would let two sweeps both win.
//!
//! # What the reference did that is kept
//!
//! The sweep's comparison is **`>=`**: an entry exactly at the bound is swept. That is the opposite of a
//! strictly-greater test and it is pinned, because an operator reading "one hour" will assume the entry
//! survives to the hour and it does not. A timestamp in the future has a negative age and never expires. A
//! tombstone swept is reported as a deletion. `project` replaces declared wholesale rather than merging. And
//! confirm and reject are idempotent: acting on a key that is not in the overlay is a no-op, not an error.
//!
//! # Example
//!
//! ```
//! use std::collections::BTreeMap;
//! use std::time::Duration;
//!
//! use state_overlay_reconcile::{Entry, MemoryStore, Reason, Reconciler, State, Timestamp};
//!
//! let mut base = State::new();
//! base.declare("app/theme", "light").expect("a key");
//! let reconciler = Reconciler::new(MemoryStore::new(base), Duration::from_secs(3_600));
//!
//! // An in-flight change is what a read sees, until a projection speaks.
//! reconciler
//!     .overlay("app/theme", Entry::value("dark", Timestamp::from_secs(1_000), 0))
//!     .expect("an entry authored against the current version");
//! assert_eq!(
//!     reconciler
//!         .resolve()
//!         .expect("a read")
//!         .get("app/theme")
//!         .map(String::as_str),
//!     Some("dark")
//! );
//!
//! // A projection that agrees confirms the entry: the value moved from overlay to base.
//! let mut declared = BTreeMap::new();
//! declared.insert("app/theme".to_owned(), "dark".to_owned());
//! assert!(
//!     reconciler
//!         .project(declared, 1)
//!         .expect("a projection that advances")
//!         .is_empty()
//! );
//! assert_eq!(reconciler.store().snapshot().pending(), 0);
//!
//! // An entry nobody confirms leaves by the sweep, and the view snaps back to the base.
//! reconciler
//!     .overlay(
//!         "app/accent",
//!         Entry::value("warm", Timestamp::from_secs(2_000), 1),
//!     )
//!     .expect("an entry authored against the current version");
//! let swept = reconciler
//!     .sweep(Timestamp::from_secs(2_000 + 3_600))
//!     .expect("a sweep");
//! assert_eq!(swept.first().map(|rejection| rejection.reason), Some(Reason::Unconfirmed));
//! assert_eq!(reconciler.resolve().expect("a read").get("app/accent"), None);
//! ```

#![deny(missing_docs)]

use std::collections::BTreeMap;
use std::fmt;
use std::time::Duration;

pub mod store;
pub mod time;

pub use store::{MemoryStore, Reconciler, StateStore, StoreError, StoreRevision};
pub use time::Timestamp;

/// The longest key this crate accepts.
pub const MAX_KEY_LEN: usize = 255;

/// A state key: a name a producer and a consumer both spell the same way.
///
/// Validated once, at the boundary, so that everything inside the crate holds a key that can be stored,
/// compared and logged without a second thought. A key that is malformed is refused where it arrives rather
/// than passed along to become somebody else's problem.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Key(String);

impl Key {
    /// Read a key, refusing anything that is not one.
    ///
    /// # Errors
    ///
    /// [`Error::MalformedKey`] naming the problem: empty, too long, a character that is not printable ASCII,
    /// or a leading or trailing `/`.
    pub fn parse(text: &str) -> Result<Self, Error> {
        let problem = if text.is_empty() {
            Some("the key is empty")
        } else if text.len() > MAX_KEY_LEN {
            Some("the key is longer than 255 bytes")
        } else if !text.bytes().all(|byte| (0x21..=0x7e).contains(&byte)) {
            Some("the key holds whitespace, a control character or a non-ASCII byte")
        } else if text.starts_with('/') || text.ends_with('/') {
            Some("the key begins or ends with '/'")
        } else {
            None
        };
        match problem {
            Some(problem) => Err(Error::MalformedKey {
                found: text.to_owned(),
                problem,
            }),
            None => Ok(Self(text.to_owned())),
        }
    }

    /// The key as it is spelled.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Key {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// What an in-flight change says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Change {
    /// The key should read as this value.
    Value(String),
    /// The key should not be visible: a tombstone.
    Delete,
}

/// One in-flight change, and when it was written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// The change itself.
    pub change: Change,
    /// When it entered the overlay.
    pub added_at: Timestamp,
    /// The declared version this entry was authored against.
    ///
    /// The reference had no such field. It is what makes "written against a base that has since been
    /// replaced" detectable, and a state whose version and entries' versions are all zero behaves exactly as
    /// the reference did.
    pub authored_version: u64,
}

impl Entry {
    /// A value change.
    #[must_use]
    pub fn value(value: impl Into<String>, added_at: Timestamp, authored_version: u64) -> Self {
        Self {
            change: Change::Value(value.into()),
            added_at,
            authored_version,
        }
    }

    /// A tombstone.
    #[must_use]
    pub fn delete(added_at: Timestamp, authored_version: u64) -> Self {
        Self {
            change: Change::Delete,
            added_at,
            authored_version,
        }
    }

    /// Whether this entry hides its key.
    #[must_use]
    pub fn is_delete(&self) -> bool {
        matches!(self.change, Change::Delete)
    }

    /// The value this entry sets, if it sets one.
    #[must_use]
    pub fn value_of(&self) -> Option<&str> {
        match &self.change {
            Change::Value(value) => Some(value),
            Change::Delete => None,
        }
    }
}

/// The overlay: a declared base and a sparse set of in-flight changes.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct State {
    /// The base. Written only by a projection.
    pub declared: BTreeMap<Key, String>,
    /// The delta. Only keys in flight.
    pub backflow: BTreeMap<Key, Entry>,
    /// The version of the base.
    pub version: u64,
}

impl State {
    /// An empty state at version zero.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Declare a base key directly, for a fixture or a store seeding itself.
    ///
    /// # Errors
    ///
    /// [`Error::MalformedKey`].
    pub fn declare(&mut self, key: &str, value: impl Into<String>) -> Result<&mut Self, Error> {
        self.declared.insert(Key::parse(key)?, value.into());
        Ok(self)
    }

    /// Write an in-flight change.
    ///
    /// # Errors
    ///
    /// [`Error::MalformedKey`], or [`Error::StaleOverlay`] when the entry was authored against a version this
    /// state is no longer at.
    pub fn overlay(&mut self, key: &str, entry: Entry) -> Result<Option<Entry>, Error> {
        let key = Key::parse(key)?;
        if entry.authored_version != self.version {
            return Err(Error::StaleOverlay {
                key,
                offered: entry.authored_version,
                current: self.version,
            });
        }
        Ok(self.backflow.insert(key, entry))
    }

    /// Confirm one entry: remove it, because the base now agrees with it.
    ///
    /// Idempotent — confirming a key that is not in the overlay removes nothing and is not an error.
    /// A confirmation is not a rejection, and nothing is reported.
    pub fn confirm(&mut self, key: &str) -> Result<Option<Entry>, Error> {
        Ok(self.backflow.remove(&Key::parse(key)?))
    }

    /// Reject one entry: remove it, and report why.
    ///
    /// Idempotent — rejecting a key that is not in the overlay returns `None`.
    pub fn reject(&mut self, key: &str, reason: Reason) -> Result<Option<Rejection>, Error> {
        let key = Key::parse(key)?;
        Ok(self
            .backflow
            .remove(&key)
            .map(|entry| Rejection { key, entry, reason }))
    }

    /// The view a client reads.
    #[must_use]
    pub fn resolve(&self) -> BTreeMap<String, String> {
        resolve(self)
    }

    /// How many entries are in flight.
    #[must_use]
    pub fn pending(&self) -> usize {
        self.backflow.len()
    }

    /// Whether anything is in flight. A non-empty overlay is the pending marker.
    #[must_use]
    pub fn is_pending(&self) -> bool {
        !self.backflow.is_empty()
    }
}

/// Why an overlay entry left the overlay without being confirmed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reason {
    /// A projection set the key to a different value: the overlay never stuck.
    Overwritten,
    /// The sweep reached it: its confirmation never came.
    Unconfirmed,
}

impl Reason {
    /// The reason's stable name.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Overwritten => "overwritten",
            Self::Unconfirmed => "unconfirmed",
        }
    }
}

impl fmt::Display for Reason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// An entry removed because it did not stick.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rejection {
    /// Which key.
    pub key: Key,
    /// The entry as it was.
    pub entry: Entry,
    /// Why it left.
    pub reason: Reason,
}

/// Why a pass was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// A state key was not a key.
    MalformedKey {
        /// What arrived.
        found: String,
        /// What was wrong with it.
        problem: &'static str,
    },
    /// A projection did not advance the version.
    StaleProjection {
        /// The version offered.
        offered: u64,
        /// The version the state holds.
        current: u64,
    },
    /// An entry was authored against a version the state is no longer at.
    StaleOverlay {
        /// Which key.
        key: Key,
        /// The version the entry was authored against.
        offered: u64,
        /// The version the state holds.
        current: u64,
    },
    /// Another writer moved the state between the load and the save.
    Conflict,
    /// The store could not be read or written.
    Store(StoreError),
}

impl Error {
    /// A stable code for this refusal.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::MalformedKey { .. } => "malformed_key",
            Self::StaleProjection { .. } => "stale_projection",
            Self::StaleOverlay { .. } => "stale_overlay",
            Self::Conflict => "conflict",
            Self::Store(_) => "store",
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MalformedKey { found, problem } => {
                write!(f, "state key {found:?} is not a state key: {problem}")
            }
            Self::StaleProjection { offered, current } => write!(
                f,
                "projection version {offered} does not advance the state's version {current}: a \
                 replayed or rewound projection would resurrect a base that has since moved"
            ),
            Self::StaleOverlay {
                key,
                offered,
                current,
            } => write!(
                f,
                "the overlay for {key:?} was authored against version {offered}, and the state is at \
                 {current}"
            ),
            Self::Conflict => f.write_str(
                "another writer moved the state between the load and the save; the pass was dropped",
            ),
            Self::Store(error) => write!(f, "{error}"),
        }
    }
}

impl std::error::Error for Error {}

impl From<StoreError> for Error {
    fn from(error: StoreError) -> Self {
        Self::Store(error)
    }
}

/// The view a client reads: declared, overlaid by backflow, with tombstones removed.
#[must_use]
pub fn resolve(state: &State) -> BTreeMap<String, String> {
    let mut out: BTreeMap<String, String> = state
        .declared
        .iter()
        .map(|(key, value)| (key.as_str().to_owned(), value.clone()))
        .collect();
    for (key, entry) in &state.backflow {
        match &entry.change {
            Change::Delete => {
                out.remove(key.as_str());
            }
            Change::Value(value) => {
                out.insert(key.as_str().to_owned(), value.clone());
            }
        }
    }
    out
}

/// Apply a fresh projection, then drain every backflow entry it confirms or overwrote.
///
/// The projection replaces declared wholesale — it is the new base, not a merge — and must advance the
/// version. An entry is confirmed when a value now equals declared, or when a tombstone's key is now absent.
/// An entry the projection set to a different value is a rejection. Everything else stays for a later
/// projection or the sweep.
///
/// # Errors
///
/// [`Error::MalformedKey`] for a key in the projection that is not a key, and [`Error::StaleProjection`]
/// when the version does not advance. Nothing is written when either is refused.
pub fn project(
    state: &mut State,
    declared: BTreeMap<String, String>,
    version: u64,
) -> Result<Vec<Rejection>, Error> {
    if version <= state.version {
        return Err(Error::StaleProjection {
            offered: version,
            current: state.version,
        });
    }
    // Validate every key before writing any of them: a projection is applied whole or not at all.
    let mut next: BTreeMap<Key, String> = BTreeMap::new();
    for (key, value) in declared {
        next.insert(Key::parse(&key)?, value);
    }

    state.declared = next;
    state.version = version;

    let mut rejected = Vec::new();
    let mut confirmed: Vec<Key> = Vec::new();
    for (key, entry) in &state.backflow {
        let now_declared = state.declared.get(key);
        let is_confirmed = match (&entry.change, now_declared) {
            (Change::Value(value), Some(declared)) => value == declared,
            (Change::Delete, None) => true,
            _ => false,
        };
        if is_confirmed {
            confirmed.push(key.clone());
            continue;
        }
        // A value entry that the projection set to something else never stuck.
        if let (Change::Value(_), Some(_)) = (&entry.change, now_declared) {
            rejected.push(key.clone());
        }
    }

    let mut rejections = Vec::with_capacity(rejected.len());
    for key in rejected {
        let entry = state
            .backflow
            .remove(&key)
            .expect("the entry was just read");
        rejections.push(Rejection {
            key,
            entry,
            reason: Reason::Overwritten,
        });
    }
    for key in confirmed {
        state.backflow.remove(&key);
    }
    Ok(rejections)
}

/// Drop every entry older than `max_age`, reporting each as a rejection.
///
/// The comparison is `>=`: an entry exactly at the bound is swept. `now` and `max_age` are arguments so the
/// caller owns the clock and the threshold.
#[must_use]
pub fn sweep(state: &mut State, now: Timestamp, max_age: Duration) -> Vec<Rejection> {
    let bound = i128::try_from(max_age.as_nanos()).unwrap_or(i128::MAX);
    let stale: Vec<Key> = state
        .backflow
        .iter()
        .filter(|(_, entry)| now.age_nanos(entry.added_at) >= bound)
        .map(|(key, _)| key.clone())
        .collect();

    let mut rejected = Vec::with_capacity(stale.len());
    for key in stale {
        if let Some(entry) = state.backflow.remove(&key) {
            rejected.push(Rejection {
                key,
                entry,
                reason: Reason::Unconfirmed,
            });
        }
    }
    rejected
}
