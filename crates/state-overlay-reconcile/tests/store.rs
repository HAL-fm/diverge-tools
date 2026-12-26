//! The store seam: the in-memory default, the compare-and-swap it owes, and the races it exists to catch.
//!
//! The compare-and-swap token is the store's [`StoreRevision`], not the state's projection version. These
//! tests exist to keep the two apart: every pass here writes, and only one of them moves the version.

use std::collections::BTreeMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use state_overlay_reconcile::{
    Entry, Error, Key, MemoryStore, Reason, Reconciler, State, StateStore, StoreError,
    StoreRevision, Timestamp,
};

const NOW: i64 = 1_767_225_600;
const HOUR: Duration = Duration::from_secs(3600);

fn now() -> Timestamp {
    Timestamp::from_secs(NOW)
}

fn key(text: &str) -> Key {
    Key::parse(text).expect("a key")
}

fn declared(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    pairs
        .iter()
        .map(|(pair, value)| ((*pair).to_owned(), (*value).to_owned()))
        .collect()
}

fn seeded() -> MemoryStore {
    let mut state = State::new();
    state.declare("a", "base").expect("a key");
    MemoryStore::new(state)
}

fn with_expired(expired: &str) -> MemoryStore {
    let mut state = State::new();
    state.backflow.insert(
        key(expired),
        Entry::value("v", now().shifted_secs(-7200), 0),
    );
    MemoryStore::new(state)
}

/// A store that lands a competing write **between** the read and the save of the pass under test.
///
/// This is the race the compare-and-swap exists for: the pass loads, another writer commits, and the pass
/// then tries to save against a revision the store no longer answers. It returns the state it read, not the
/// state after the race, because that is exactly what a real window does.
/// The competing write a [`RaceStore`] lands on its next load.
type Injected = Box<dyn FnOnce(&MemoryStore) + Send>;

struct RaceStore {
    inner: MemoryStore,
    inject: Mutex<Option<Injected>>,
}

impl RaceStore {
    fn new(inner: MemoryStore) -> Self {
        Self {
            inner,
            inject: Mutex::new(None),
        }
    }

    /// Land this write on the next load, after the read has already happened.
    fn race_once(&self, action: impl FnOnce(&MemoryStore) + Send + 'static) {
        *self.inject.lock().expect("the injection lock") = Some(Box::new(action));
    }

    fn inner(&self) -> &MemoryStore {
        &self.inner
    }
}

impl StateStore for RaceStore {
    fn load(&self) -> Result<(State, StoreRevision), StoreError> {
        let read = self.inner.load()?;
        if let Some(action) = self.inject.lock().expect("the injection lock").take() {
            action(&self.inner);
        }
        Ok(read)
    }

    fn save(&self, state: &State, expected: StoreRevision) -> Result<bool, StoreError> {
        self.inner.save(state, expected)
    }
}

/// A competing writer: load, change, save.
fn competing_write(inner: &MemoryStore, change: impl FnOnce(&mut State)) -> Result<(), StoreError> {
    let (mut state, at) = inner.load()?;
    change(&mut state);
    assert!(
        inner.save(&state, at)?,
        "the competing write should land: nothing else moved the store"
    );
    Ok(())
}

#[test]
fn the_reconciler_reads_through_the_store() {
    let store = seeded();
    let reconciler = Reconciler::new(store, HOUR);
    assert_eq!(
        reconciler
            .resolve()
            .expect("a view")
            .get("a")
            .map(String::as_str),
        Some("base")
    );
    assert_eq!(reconciler.max_age(), HOUR);
}

#[test]
fn the_reconciler_writes_a_projection_and_a_sweep_through_the_store() {
    let store = seeded();
    let reconciler = Reconciler::new(store, HOUR);

    reconciler
        .overlay("b", Entry::value("in-flight", now(), 0))
        .expect("an overlay");
    assert_eq!(
        reconciler
            .resolve()
            .expect("a view")
            .get("b")
            .map(String::as_str),
        Some("in-flight")
    );

    let rejections = reconciler
        .project(declared(&[("a", "base"), ("b", "in-flight")]), 1)
        .expect("a projection");
    assert!(
        rejections.is_empty(),
        "the projection confirmed the overlay"
    );
    assert_eq!(reconciler.store().snapshot().pending(), 0);

    reconciler
        .overlay("c", Entry::value("v", now().shifted_secs(-7200), 1))
        .expect("an overlay");
    let swept = reconciler.sweep(now()).expect("a sweep");
    assert_eq!(swept.len(), 1);
    assert_eq!(swept[0].key.as_str(), "c");
    assert_eq!(swept[0].reason, Reason::Unconfirmed);
    assert_eq!(reconciler.store().snapshot().pending(), 0);
}

#[test]
fn the_store_revision_and_the_projection_version_are_different_tokens() {
    // The blocker this test was written for: `overlay`, `confirm`, `reject` and `sweep` all write, and none of
    // them moves the projection version. A compare-and-swap keyed on the version would let two of them succeed.
    let reconciler = Reconciler::new(seeded(), HOUR);

    reconciler
        .project(declared(&[("a", "base")]), 1)
        .expect("a projection");
    let after_projection = reconciler.store().revision();
    assert_eq!(reconciler.store().snapshot().version, 1);

    reconciler
        .overlay("b", Entry::value("in-flight", now(), 1))
        .expect("an overlay");
    assert!(reconciler.confirm("b").expect("a confirm"));
    assert!(
        reconciler
            .reject("never-there", Reason::Overwritten)
            .expect("a no-op reject")
            .is_none()
    );

    assert!(
        reconciler.store().revision() > after_projection,
        "the revision did not advance on a write that is not a projection"
    );
    assert_eq!(
        reconciler.store().snapshot().version,
        1,
        "a non-projection write must not move the projection version"
    );
}

#[test]
fn every_successful_save_advances_the_revision() {
    let reconciler = Reconciler::new(seeded(), HOUR);
    assert_eq!(reconciler.store().revision(), StoreRevision::initial());

    reconciler
        .project(declared(&[("a", "base")]), 1)
        .expect("a projection");
    assert_eq!(reconciler.store().revision().value(), 1);

    reconciler
        .overlay("b", Entry::value("v", now(), 1))
        .expect("an overlay");
    assert_eq!(reconciler.store().revision().value(), 2);

    assert!(reconciler.confirm("b").expect("a confirm"));
    assert_eq!(reconciler.store().revision().value(), 3);

    reconciler
        .overlay("c", Entry::value("v", now().shifted_secs(-7200), 1))
        .expect("an overlay");
    assert_eq!(reconciler.store().revision().value(), 4);

    assert_eq!(reconciler.sweep(now()).expect("a sweep").len(), 1);
    assert_eq!(reconciler.store().revision().value(), 5);

    reconciler
        .overlay("d", Entry::value("v", now(), 1))
        .expect("an overlay");
    assert!(
        reconciler
            .reject("d", Reason::Unconfirmed)
            .expect("a reject")
            .is_some()
    );
    assert_eq!(reconciler.store().revision().value(), 7);
}

#[test]
fn a_pass_that_changes_nothing_claims_no_revision() {
    // An idle sweep, a confirm of a key that is not in flight, and a reject of one are all no-ops. Writing for
    // them would invalidate every concurrent pass every thirty minutes for nothing.
    let store = CountingStore::default();
    let reconciler = Reconciler::new(store, HOUR);
    reconciler.sweep(now()).expect("a sweep");
    assert!(!reconciler.confirm("nothing").expect("a confirm"));
    assert!(
        reconciler
            .reject("nothing", Reason::Overwritten)
            .expect("a reject")
            .is_none()
    );
    assert_eq!(reconciler.store().saves.load(Ordering::Relaxed), 0);
}

// --- the four races the blocker names -------------------------------------

#[test]
fn a_sweep_racing_an_overlay_of_a_fresh_key_is_a_conflict() {
    let store = RaceStore::new(with_expired("old"));
    store.race_once(|inner| {
        competing_write(inner, |state| {
            state
                .overlay("new", Entry::value("fresh", now(), 0))
                .expect("an overlay");
        })
        .expect("the competing write");
    });

    let reconciler = Reconciler::new(store, HOUR);
    let error = reconciler.sweep(now()).expect_err("a conflict");
    assert_eq!(error, Error::Conflict);
    assert_eq!(error.code(), "conflict");

    // The competing write stands, and the sweep's removal was not applied.
    let held = reconciler.store().inner().snapshot();
    assert!(
        held.backflow.contains_key(&key("new")),
        "the competitor's entry is gone"
    );
    assert!(
        held.backflow.contains_key(&key("old")),
        "the losing sweep removed an entry it no longer had the right to remove"
    );
}

#[test]
fn one_overlay_racing_another_is_a_conflict() {
    let store = RaceStore::new(seeded());
    store.race_once(|inner| {
        competing_write(inner, |state| {
            state
                .overlay("b", Entry::value("from-b", now(), 0))
                .expect("an overlay");
        })
        .expect("the competing write");
    });

    let reconciler = Reconciler::new(store, HOUR);
    let error = reconciler
        .overlay("a", Entry::value("from-a", now(), 0))
        .expect_err("a conflict");
    assert_eq!(error.code(), "conflict");

    let held = reconciler.store().inner().snapshot();
    assert_eq!(
        held.pending(),
        1,
        "only the winner's entry is in flight: {held:?}"
    );
    assert!(held.backflow.contains_key(&key("b")));
}

#[test]
fn a_confirm_racing_an_overlay_of_another_key_is_a_conflict() {
    let mut state = State::new();
    state.backflow.insert(key("k"), Entry::value("v", now(), 0));
    let store = RaceStore::new(MemoryStore::new(state));
    store.race_once(|inner| {
        competing_write(inner, |state| {
            state
                .overlay("other", Entry::value("v", now(), 0))
                .expect("an overlay");
        })
        .expect("the competing write");
    });

    let reconciler = Reconciler::new(store, HOUR);
    let error = reconciler.confirm("k").expect_err("a conflict");
    assert_eq!(error.code(), "conflict");

    let held = reconciler.store().inner().snapshot();
    assert!(
        held.backflow.contains_key(&key("k")),
        "the losing confirm removed an entry it no longer had the right to remove"
    );
    assert_eq!(held.pending(), 2, "the competitor's entry landed as well");
}

#[test]
fn a_sweep_racing_a_confirm_of_the_same_expired_key_is_a_conflict() {
    let store = RaceStore::new(with_expired("old"));
    store.race_once(|inner| {
        competing_write(inner, |state| {
            state.confirm("old").expect("a confirm");
        })
        .expect("the competing write");
    });

    let reconciler = Reconciler::new(store, HOUR);
    let error = reconciler.sweep(now()).expect_err("a conflict");
    assert_eq!(error.code(), "conflict");

    // The confirm won. The sweep must not resurrect the entry it still had in its own copy.
    let held = reconciler.store().inner().snapshot();
    assert_eq!(
        held.pending(),
        0,
        "the confirm's removal survives: {held:?}"
    );
    assert!(
        !held.backflow.contains_key(&key("old")),
        "the losing sweep wrote the entry back"
    );
}

// --- the seam's own paths --------------------------------------------------

#[test]
fn a_store_that_cannot_be_read_is_a_store_error() {
    struct Broken;
    impl StateStore for Broken {
        fn load(&self) -> Result<(State, StoreRevision), StoreError> {
            Err(StoreError::new("connection refused"))
        }
        fn save(&self, _state: &State, _expected: StoreRevision) -> Result<bool, StoreError> {
            Err(StoreError::new("connection refused"))
        }
    }
    let reconciler = Reconciler::new(Broken, HOUR);
    let error = reconciler.resolve().expect_err("a refusal");
    assert_eq!(error.code(), "store");
    assert!(error.to_string().contains("connection refused"), "{error}");
}

#[test]
fn confirm_and_reject_through_the_store_are_idempotent() {
    let reconciler = Reconciler::new(seeded(), HOUR);
    reconciler
        .overlay("k", Entry::value("v", now(), 0))
        .expect("an overlay");

    assert!(reconciler.confirm("k").expect("a confirm"));
    let after_first = reconciler.store().revision();
    assert!(
        !reconciler.confirm("k").expect("a confirm"),
        "confirming twice writes nothing"
    );
    assert_eq!(
        reconciler.store().revision(),
        after_first,
        "a no-op confirm claimed a revision"
    );

    reconciler
        .overlay("k", Entry::value("v", now(), 0))
        .expect("an overlay");
    let rejection = reconciler
        .reject("k", Reason::Overwritten)
        .expect("a reject");
    assert_eq!(
        rejection.map(|rejection| rejection.reason),
        Some(Reason::Overwritten)
    );
    let after_reject = reconciler.store().revision();
    assert!(
        reconciler
            .reject("k", Reason::Overwritten)
            .expect("a reject")
            .is_none(),
        "rejecting twice is a no-op"
    );
    assert_eq!(reconciler.store().revision(), after_reject);
}

#[test]
fn a_stale_overlay_is_refused_through_the_store() {
    let mut state = State::new();
    state.version = 3;
    let reconciler = Reconciler::new(MemoryStore::new(state), HOUR);
    let error = reconciler
        .overlay("a", Entry::value("v", now(), 2))
        .expect_err("a stale overlay");
    assert_eq!(error.code(), "stale_overlay");
    assert_eq!(reconciler.store().snapshot().pending(), 0);
}

#[test]
fn a_stale_projection_is_refused_through_the_store() {
    let mut state = State::new();
    state.version = 7;
    let reconciler = Reconciler::new(MemoryStore::new(state), HOUR);
    let error = reconciler
        .project(declared(&[("a", "v")]), 7)
        .expect_err("a replayed projection");
    assert_eq!(error.code(), "stale_projection");
    assert_eq!(reconciler.store().snapshot().version, 7);
}

/// A store that holds a state and counts its saves. Its revision never moves, so every save it is asked for
/// would succeed — which is what makes it a useful counter.
#[derive(Default)]
struct CountingStore {
    state: Mutex<State>,
    saves: AtomicU64,
}

impl StateStore for CountingStore {
    fn load(&self) -> Result<(State, StoreRevision), StoreError> {
        let held = self.state.lock().expect("a lock");
        Ok((held.clone(), StoreRevision::initial()))
    }

    fn save(&self, state: &State, expected: StoreRevision) -> Result<bool, StoreError> {
        assert_eq!(expected, StoreRevision::initial(), "this store never moves");
        let mut held = self.state.lock().expect("a lock");
        *held = state.clone();
        self.saves.fetch_add(1, Ordering::Relaxed);
        Ok(true)
    }
}
