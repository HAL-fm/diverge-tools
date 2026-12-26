//! The store seam: the in-memory default, the compare-and-swap it owes, and the passes driven through it.

use std::collections::BTreeMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use state_overlay_reconcile::{
    Entry, Error, MemoryStore, Reason, Reconciler, State, StateStore, StoreError, Timestamp,
};

const NOW: i64 = 1_767_225_600;
const HOUR: Duration = Duration::from_secs(3600);

fn now() -> Timestamp {
    Timestamp::from_secs(NOW)
}

fn declared(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    pairs
        .iter()
        .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
        .collect()
}

fn seeded() -> MemoryStore {
    let mut state = State::new();
    state.declare("a", "base").expect("a key");
    MemoryStore::new(state)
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
    assert_eq!(reconciler.store().load().expect("a state").pending(), 0);

    reconciler
        .overlay("c", Entry::value("v", now().shifted_secs(-7200), 1))
        .expect("an overlay");
    let swept = reconciler.sweep(now()).expect("a sweep");
    assert_eq!(swept.len(), 1);
    assert_eq!(swept[0].key.as_str(), "c");
    assert_eq!(swept[0].reason, Reason::Unconfirmed);
    assert_eq!(reconciler.store().load().expect("a state").pending(), 0);
}

#[test]
fn a_sweep_with_nothing_to_do_does_not_write() {
    // A fresh overlay must not be rewritten by a sweep that found nothing: a store that counts writes would
    // otherwise see one every thirty minutes forever.
    let store = CountingStore::default();
    let reconciler = Reconciler::new(store, HOUR);
    reconciler.sweep(now()).expect("a sweep");
    assert_eq!(reconciler.store().saves.load(Ordering::Relaxed), 0);
}

#[test]
fn a_lost_compare_and_swap_drops_the_pass_rather_than_overwriting() {
    // Another writer moved the state between this pass's load and its save. The pass must not write: the
    // decision it computed was made against a state that no longer exists.
    struct RacingStore {
        inner: Mutex<State>,
        version_seen: AtomicU64,
    }
    impl StateStore for RacingStore {
        fn load(&self) -> Result<State, StoreError> {
            let mut state = self.inner.lock().expect("a lock").clone();
            // Someone else lands a projection right after this load.
            state.version = self.version_seen.fetch_add(1, Ordering::Relaxed) + 1;
            Ok(state)
        }
        fn save(&self, _state: &State, expected: u64) -> Result<bool, StoreError> {
            let held = self.inner.lock().expect("a lock");
            Ok(held.version == expected)
        }
    }

    let store = RacingStore {
        inner: Mutex::new(State::new()),
        version_seen: AtomicU64::new(0),
    };
    let reconciler = Reconciler::new(store, HOUR);
    let error = reconciler
        .overlay("a", Entry::value("v", now(), 1))
        .expect_err("a conflict");
    assert_eq!(error, Error::Conflict);
    assert_eq!(error.code(), "conflict");
    assert!(error.to_string().contains("another writer"));
}

#[test]
fn a_store_that_cannot_be_read_is_a_store_error() {
    struct Broken;
    impl StateStore for Broken {
        fn load(&self) -> Result<State, StoreError> {
            Err(StoreError::new("connection refused"))
        }
        fn save(&self, _state: &State, _expected: u64) -> Result<bool, StoreError> {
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
    let store = seeded();
    let reconciler = Reconciler::new(store, HOUR);
    reconciler
        .overlay("k", Entry::value("v", now(), 0))
        .expect("an overlay");

    assert!(reconciler.confirm("k").expect("a confirm"));
    assert!(
        !reconciler.confirm("k").expect("a confirm"),
        "confirming twice writes nothing"
    );
    assert!(!reconciler.confirm("never-there").expect("a confirm"));

    reconciler
        .overlay("k", Entry::value("v", now(), 0))
        .expect("an overlay");
    let rejection = reconciler
        .reject("k", Reason::Overwritten)
        .expect("a reject");
    assert_eq!(rejection.map(|r| r.reason), Some(Reason::Overwritten));
    assert!(
        reconciler
            .reject("k", Reason::Overwritten)
            .expect("a reject")
            .is_none(),
        "rejecting twice is a no-op"
    );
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
    assert_eq!(reconciler.store().load().expect("a state").pending(), 0);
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
    assert_eq!(reconciler.store().load().expect("a state").version, 7);
}

/// A store that holds a state and counts its saves.
#[derive(Default)]
struct CountingStore {
    state: Mutex<State>,
    saves: AtomicU64,
}

impl StateStore for CountingStore {
    fn load(&self) -> Result<State, StoreError> {
        Ok(self.state.lock().expect("a lock").clone())
    }

    fn save(&self, state: &State, expected: u64) -> Result<bool, StoreError> {
        let mut held = self.state.lock().expect("a lock");
        if held.version != expected {
            return Ok(false);
        }
        *held = state.clone();
        self.saves.fetch_add(1, Ordering::Relaxed);
        Ok(true)
    }
}
