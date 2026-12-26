//! The seven reference cases, the boundaries they did not reach, and the refusals this crate adds.
//!
//! Each ported test names the reference test it came from.

use std::collections::BTreeMap;
use std::time::Duration;

use state_overlay_reconcile::{
    Entry, Error, Key, Reason, State, Timestamp, project, resolve, sweep,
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

fn state(declared_pairs: &[(&str, &str)], backflow: &[(&str, Entry)]) -> State {
    let mut state = State::new();
    for (key, value) in declared_pairs {
        state.declare(key, *value).expect("a key");
    }
    for (key, entry) in backflow {
        state
            .backflow
            .insert(Key::parse(key).expect("a key"), entry.clone());
    }
    state
}

fn value(text: &str) -> Entry {
    Entry::value(text, now(), 0)
}

fn tombstone() -> Entry {
    Entry::delete(now(), 0)
}

// ported: pkg/reconcile/reconcile_test.go::TestResolveOverlaysBackflowOnDeclared
#[test]
fn resolve_overlays_backflow_on_declared() {
    let state = state(
        &[("a", "base"), ("b", "base")],
        &[("b", value("in-flight"))],
    );
    let got = resolve(&state);
    assert_eq!(got.get("a").map(String::as_str), Some("base"));
    assert_eq!(got.get("b").map(String::as_str), Some("in-flight"));
}

// ported: pkg/reconcile/reconcile_test.go::TestResolveHidesATombstone
#[test]
fn resolve_hides_a_tombstone() {
    let state = state(&[("a", "base"), ("b", "base")], &[("b", tombstone())]);
    let got = resolve(&state);
    assert!(!got.contains_key("b"), "a tombstoned key is still visible");
    assert_eq!(got.get("a").map(String::as_str), Some("base"));
}

// ported: pkg/reconcile/reconcile_test.go::TestProjectConfirmsAMatchingValue
#[test]
fn project_confirms_a_matching_value() {
    let mut state = state(&[], &[("a", value("v"))]);
    let rejected = project(&mut state, declared(&[("a", "v")]), 1).expect("a projection");
    assert!(state.backflow.is_empty(), "{:?}", state.backflow);
    assert!(
        rejected.is_empty(),
        "a confirmation was reported as a rejection"
    );
}

// ported: pkg/reconcile/reconcile_test.go::TestProjectConfirmsATombstoneWhenKeyIsGone
#[test]
fn project_confirms_a_tombstone_when_the_key_is_gone() {
    let mut state = state(&[], &[("a", tombstone())]);
    project(&mut state, declared(&[("b", "kept")]), 1).expect("a projection");
    assert!(
        !state
            .backflow
            .contains_key(&Key::parse("a").expect("a key"))
    );
}

// ported: pkg/reconcile/reconcile_test.go::TestProjectRejectsAValueGitOverwrote
#[test]
fn project_rejects_a_value_the_base_overwrote() {
    let mut state = state(&[], &[("a", value("in-flight"))]);
    let rejected = project(&mut state, declared(&[("a", "different")]), 1).expect("a projection");
    assert_eq!(rejected.len(), 1);
    assert_eq!(rejected[0].reason, Reason::Overwritten);
    assert_eq!(rejected[0].entry.value_of(), Some("in-flight"));
    assert!(state.backflow.is_empty());
}

// ported: pkg/reconcile/reconcile_test.go::TestProjectLeavesUnconfirmedKeysInBackflow
#[test]
fn project_leaves_unconfirmed_keys_in_the_overlay() {
    let mut state = state(&[], &[("a", value("pending"))]);
    let rejected = project(&mut state, declared(&[("b", "unrelated")]), 1).expect("a projection");
    assert!(
        state
            .backflow
            .contains_key(&Key::parse("a").expect("a key"))
    );
    assert!(rejected.is_empty());
}

// ported: pkg/reconcile/reconcile_test.go::TestSweepDropsEntriesOlderThanMaxAge
#[test]
fn sweep_drops_entries_past_max_age() {
    let mut state = state(
        &[],
        &[
            ("old", Entry::value("v", now().shifted_secs(-7200), 0)),
            ("new", Entry::value("v", now().shifted_secs(-600), 0)),
        ],
    );
    let rejected = sweep(&mut state, now(), HOUR);
    assert_eq!(rejected.len(), 1);
    assert_eq!(rejected[0].key.as_str(), "old");
    assert_eq!(rejected[0].reason, Reason::Unconfirmed);
    assert!(
        state
            .backflow
            .contains_key(&Key::parse("new").expect("a key"))
    );
    assert!(
        !state
            .backflow
            .contains_key(&Key::parse("old").expect("a key"))
    );
}

// --- boundaries the reference's tests did not reach -----------------------

#[test]
fn the_sweep_boundary_is_inclusive() {
    // `>=` in the reference, and the opposite of a strictly-greater test: an entry exactly at the bound is
    // swept. An operator who reads "one hour" as "it survives to the hour" is wrong, so this is pinned.
    let exactly = state(
        &[],
        &[("edge", Entry::value("v", now().shifted_secs(-3600), 0))],
    );
    let mut state_at = exactly.clone();
    assert_eq!(sweep(&mut state_at, now(), HOUR).len(), 1);

    let just_under = state(
        &[],
        &[(
            "edge",
            Entry::value("v", now().shifted_secs(-3600).shifted_nanos(1), 0),
        )],
    );
    let mut state_under = just_under;
    assert!(sweep(&mut state_under, now(), HOUR).is_empty());
    assert_eq!(state_under.pending(), 1);
}

#[test]
fn a_timestamp_ahead_of_the_clock_never_expires() {
    // Clock skew: a negative age is not an expiry. The cost is that an entry written by a machine ahead of
    // the sweeper outlives its TTL, which the docs state.
    let mut state = state(
        &[],
        &[("ahead", Entry::value("v", now().shifted_secs(3600), 0))],
    );
    assert!(sweep(&mut state, now(), HOUR).is_empty());
}

#[test]
fn confirm_and_reject_are_idempotent() {
    let mut confirming = state(&[], &[("a", value("v"))]);
    assert!(confirming.confirm("a").expect("a confirm").is_some());
    assert!(
        confirming.confirm("a").expect("a confirm").is_none(),
        "confirming twice must be a no-op"
    );

    let mut rejecting = state(&[], &[("b", value("v"))]);
    let rejection = rejecting
        .reject("b", Reason::Unconfirmed)
        .expect("a reject");
    assert_eq!(
        rejection.map(|r| r.reason),
        Some(Reason::Unconfirmed),
        "a rejection carries its reason"
    );
    assert!(
        rejecting
            .reject("b", Reason::Unconfirmed)
            .expect("a reject")
            .is_none(),
        "rejecting twice must be a no-op"
    );

    // And a key that was never in flight is neither.
    let mut empty = State::new();
    assert!(empty.confirm("nothing").expect("a confirm").is_none());
    assert!(
        empty
            .reject("nothing", Reason::Overwritten)
            .expect("a reject")
            .is_none()
    );
}

#[test]
fn a_partial_overlay_touches_only_the_keys_it_names() {
    let state = state(
        &[
            ("a", "base-a"),
            ("b", "base-b"),
            ("c", "base-c"),
            ("d", "base-d"),
        ],
        &[("b", value("in-flight-b")), ("d", tombstone())],
    );
    let got = resolve(&state);
    assert_eq!(got.len(), 3, "{got:?}");
    assert_eq!(got.get("a").map(String::as_str), Some("base-a"));
    assert_eq!(got.get("b").map(String::as_str), Some("in-flight-b"));
    assert_eq!(got.get("c").map(String::as_str), Some("base-c"));
    assert!(!got.contains_key("d"));
    assert_eq!(state.pending(), 2, "the overlay is the delta, not a copy");
}

#[test]
fn a_projection_that_does_not_advance_the_version_is_refused() {
    // A replayed or rewound projection would resurrect a base that has since moved, and the overlay would then
    // be confirmed against state nobody wrote.
    let mut state = state(&[], &[]);
    assert_eq!(
        project(&mut state, declared(&[("a", "v")]), 0),
        Err(Error::StaleProjection {
            offered: 0,
            current: 0
        })
    );
    project(&mut state, declared(&[("a", "v")]), 1).expect("a first projection");
    assert_eq!(
        project(&mut state, declared(&[("a", "other")]), 1),
        Err(Error::StaleProjection {
            offered: 1,
            current: 1
        })
    );
    assert_eq!(
        project(&mut state, declared(&[("a", "other")]), 0)
            .expect_err("a rewind")
            .code(),
        "stale_projection"
    );
    // The refused projection left the base alone.
    assert_eq!(
        state.declared.get(&Key::parse("a").expect("a key")),
        Some(&"v".to_owned())
    );
    assert_eq!(state.version, 1);
}

#[test]
fn an_overlay_authored_against_another_version_is_refused() {
    let mut state = state(&[], &[]);
    project(&mut state, declared(&[("a", "v")]), 4).expect("a projection");
    // Authored against version 3, written when the state is at 4: the entry's author saw a base that has been
    // replaced, so confirming it later would confirm the wrong thing.
    let stale = Entry::value("in-flight", now(), 3);
    assert_eq!(
        state.overlay("b", stale),
        Err(Error::StaleOverlay {
            key: Key::parse("b").expect("a key"),
            offered: 3,
            current: 4
        })
    );
    state
        .overlay("b", Entry::value("in-flight", now(), 4))
        .expect("an entry authored now");
    assert_eq!(state.pending(), 1);
}

#[test]
fn a_malformed_key_is_refused_where_it_arrives() {
    for text in [
        "",
        "with space",
        "with\ttab",
        "with\u{7f}control",
        "with/trail/",
        "/with/lead",
        "caf\u{e9}",
    ] {
        assert!(
            matches!(Key::parse(text), Err(Error::MalformedKey { .. })),
            "{text:?} was accepted"
        );
    }
    // An interior '/' is a legitimate separator in a state key; only the ends are refused, because a key
    // that begins or ends with one is a prefix or a suffix and not a name.
    assert!(Key::parse("with/interior/slash").is_ok());
    let long = "k".repeat(256);
    assert!(matches!(Key::parse(&long), Err(Error::MalformedKey { .. })));
    assert!(Key::parse(&"k".repeat(255)).is_ok());
    assert!(Key::parse("org.example.key:1").is_ok());

    // A projection with one bad key is refused whole: nothing is written.
    let mut state = state(&[], &[]);
    let mut bad = declared(&[("good", "v")]);
    bad.insert("bad key".to_owned(), "v".to_owned());
    assert_eq!(
        project(&mut state, bad, 1).map_err(|error| error.code()),
        Err("malformed_key")
    );
    assert!(
        state.declared.is_empty(),
        "a refused projection wrote a base"
    );
    assert_eq!(state.version, 0);
}

#[test]
fn every_refusal_carries_a_stable_code() {
    let codes = [
        (
            Error::MalformedKey {
                found: String::new(),
                problem: "empty",
            },
            "malformed_key",
        ),
        (
            Error::StaleProjection {
                offered: 1,
                current: 2,
            },
            "stale_projection",
        ),
        (
            Error::StaleOverlay {
                key: Key::parse("a").expect("a key"),
                offered: 1,
                current: 2,
            },
            "stale_overlay",
        ),
        (Error::Conflict, "conflict"),
    ];
    for (error, expected) in codes {
        assert_eq!(error.code(), expected);
        assert!(!error.to_string().is_empty(), "{expected} has no message");
    }
}

#[test]
fn a_swept_tombstone_is_reported_as_a_deletion() {
    // A subscriber has to know whether the entry it is hearing about was a value or a delete.
    let mut state = state(
        &[],
        &[("gone", Entry::delete(now().shifted_secs(-7200), 0))],
    );
    let rejected = sweep(&mut state, now(), HOUR);
    assert_eq!(rejected.len(), 1);
    assert!(rejected[0].entry.is_delete());
    assert_eq!(rejected[0].entry.value_of(), None);
}

#[test]
fn a_projection_replaces_the_base_wholesale() {
    // The projection is the new base, not a merge: a key it does not mention is gone, and the overlay entry
    // that named it has nothing left to confirm.
    let mut state = state(&[("old", "base")], &[("old", value("in-flight"))]);
    let rejected = project(&mut state, declared(&[("fresh", "base")]), 1).expect("a projection");
    assert!(rejected.is_empty(), "an absent key is not an overwrite");
    assert_eq!(state.declared.len(), 1);
    assert!(
        state
            .declared
            .contains_key(&Key::parse("fresh").expect("a key"))
    );
    assert!(
        state.is_pending(),
        "the entry stays until the sweep or a later projection"
    );
    // And the overlay still wins on the read, which is the point of a pending entry: the client sees the
    // in-flight value until the sweep snaps it back to a base that no longer has the key at all.
    assert_eq!(
        resolve(&state).get("old").map(String::as_str),
        Some("in-flight")
    );
}
