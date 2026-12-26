//! The ledger: one finding, one entry, carried forward.

use declared_vs_actual::{
    Declaration, Declarations, Kind, Ledger, LedgerRecord, ListenerDeclaration, Observation,
    Severity, State, StoredRecord, Timestamp, UnitDeclaration, UnitMeasurement, Window, compare,
    merge,
};

const NOW: Timestamp = Timestamp::from_secs(1_793_840_400);
const OBSERVED: &str = "2026-11-05T00:00:00Z";
const WINDOW: Window = Window::from_secs(3_600);

fn declared() -> Declarations {
    Declarations::new(vec![
        Declaration::new(
            "h1",
            vec![
                UnitDeclaration::required("a.service").expect("a unit"),
                UnitDeclaration::optional("opt.service").expect("a unit"),
            ],
            vec![ListenerDeclaration::new(8080, Some("app")).expect("a listener")],
        )
        .expect("a declaration"),
    ])
    .expect("a declaration set")
}

/// An observation at a chosen instant, so a run can be stale without moving the clock.
fn observed_at(stamp: Option<&str>, a_active: bool, measure_a: bool) -> Observation {
    let mut units =
        vec![UnitMeasurement::new("opt.service", Some("active"), true).expect("a measurement")];
    if measure_a {
        units.push(
            UnitMeasurement::new(
                "a.service",
                Some(if a_active { "active" } else { "inactive" }),
                a_active,
            )
            .expect("a measurement"),
        );
    }
    Observation::new("h1", stamp, Some("collector run"), units, vec![8080]).expect("an observation")
}

/// An observation in the window, with the required unit running.
fn fresh_active() -> Observation {
    observed_at(Some(OBSERVED), true, true)
}

/// An observation whose timestamp is far outside the window, with the required unit running.
fn stale_active() -> Observation {
    observed_at(Some("2025-01-01T00:00:00Z"), true, true)
}

/// A ledger holding one run's entries.
fn ledger_of(findings: &declared_vs_actual::Findings) -> Ledger {
    Ledger::new(merge(&Ledger::empty(), findings, NOW).rows().to_vec())
        .expect("no duplicate fingerprints")
}

fn measured(a_active: bool) -> Observation {
    Observation::new(
        "h1",
        Some(OBSERVED),
        Some("collector run"),
        vec![
            UnitMeasurement::new(
                "a.service",
                Some(if a_active { "active" } else { "inactive" }),
                a_active,
            )
            .expect("a measurement"),
            UnitMeasurement::new("opt.service", Some("active"), true).expect("a measurement"),
        ],
        vec![8080],
    )
    .expect("an observation")
}

fn broken() -> declared_vs_actual::Findings {
    compare(&declared(), &measured(false), WINDOW, NOW).expect("a declared subject")
}

fn healthy() -> declared_vs_actual::Findings {
    compare(&declared(), &measured(true), WINDOW, NOW).expect("a declared subject")
}

// ported: tests/test_inside_declared_vs_actual.py::check_6 ("6. One finding, one story - a repeat updates")
#[test]
fn a_repeat_updates_one_entry_instead_of_creating_a_second() {
    let first = merge(&Ledger::empty(), &broken(), NOW);
    assert_eq!(first.rows().len(), 1);
    assert_eq!(first.rows()[0].state(), State::New);
    assert_eq!(first.rows()[0].count(), 1);
    assert_eq!(first.rows()[0].first_observed(), Some(OBSERVED));

    let ledger = Ledger::new(first.rows().to_vec()).expect("no duplicate fingerprints");
    let second = merge(&ledger, &broken(), NOW);
    assert_eq!(second.rows().len(), 1, "one record, not two");
    assert_eq!(second.merged().len(), 1, "and one thing outstanding");
    assert_eq!(second.rows()[0].state(), State::Recurring);
    assert_eq!(second.rows()[0].count(), 2);
    assert_eq!(
        second.rows()[0].first_observed(),
        second.rows()[0].observed(),
        "the first sighting survived the repeat"
    );
    assert_eq!(
        second.merged()[0],
        second.rows()[0],
        "the report is the stored entry"
    );
}

// ported: tests/test_inside_declared_vs_actual.py::check_7 ("7. A resolved finding stays in the record")
#[test]
fn a_resolved_finding_stays_in_the_record() {
    let first = merge(&Ledger::empty(), &broken(), NOW);
    let ledger = Ledger::new(first.rows().to_vec()).expect("no duplicate fingerprints");

    let resolved = merge(&ledger, &healthy(), NOW);
    assert!(resolved.merged().is_empty(), "nothing is outstanding");
    assert_eq!(resolved.rows().len(), 1, "the record is retained");
    assert_eq!(resolved.rows()[0].state(), State::Resolved);
    assert_eq!(
        resolved.rows()[0].resolved_at(),
        Some(NOW.to_string().as_str())
    );
    assert_eq!(
        resolved.resolved().len(),
        1,
        "and it is named as what ended"
    );

    // A second clean run does not re-stamp the instant it ended.
    let ledger = Ledger::new(resolved.rows().to_vec()).expect("no duplicate fingerprints");
    let later = Timestamp::from_secs(NOW.secs() + 86_400);
    let again = merge(&ledger, &healthy(), later);
    assert_eq!(again.rows().len(), 1);
    assert_eq!(again.rows()[0].state(), State::Resolved);
    assert_eq!(
        again.rows()[0].resolved_at(),
        Some(NOW.to_string().as_str())
    );
    assert!(
        again.resolved().is_empty(),
        "already resolved is not resolved twice"
    );
}

/// A condition that comes back is recurring again, and it keeps its first sighting.
#[test]
fn a_resolved_finding_that_returns_is_recurring_with_its_history() {
    let first = merge(&Ledger::empty(), &broken(), NOW);
    let ledger = Ledger::new(first.rows().to_vec()).expect("no duplicate fingerprints");
    let resolved = merge(&ledger, &healthy(), NOW);
    let ledger = Ledger::new(resolved.rows().to_vec()).expect("no duplicate fingerprints");

    let back = merge(&ledger, &broken(), Timestamp::from_secs(NOW.secs() + 60));
    assert_eq!(back.rows().len(), 1);
    assert_eq!(back.rows()[0].state(), State::Recurring);
    assert_eq!(
        back.rows()[0].count(),
        2,
        "the count continues, it does not restart"
    );
    assert_eq!(back.rows()[0].first_observed(), Some(OBSERVED));
    assert_eq!(
        back.rows()[0].resolved_at(),
        None,
        "it is not resolved any more"
    );
}

/// The merge is a function of its arguments: the same ledger in any order merges to the same rows.
#[test]
fn the_merge_is_independent_of_ledger_order() {
    let findings = compare(
        &declared(),
        &Observation::new(
            "h1",
            Some(OBSERVED),
            Some("collector run"),
            vec![
                UnitMeasurement::new("a.service", Some("inactive"), false).expect("a measurement"),
                UnitMeasurement::new("opt.service", Some("inactive"), false)
                    .expect("a measurement"),
            ],
            vec![],
        )
        .expect("an observation"),
        WINDOW,
        NOW,
    )
    .expect("a declared subject");
    assert_eq!(findings.len(), 3);

    let first = merge(&Ledger::empty(), &findings, NOW);
    let rows = first.rows().to_vec();
    assert_eq!(rows.len(), 3);
    let baseline = merge(
        &Ledger::new(rows.clone()).expect("no duplicates"),
        &findings,
        NOW,
    );
    assert_eq!(baseline.rows().len(), 3, "no entry was duplicated");
    assert!(
        baseline
            .rows()
            .iter()
            .all(|row| row.state() == State::Recurring)
    );

    // Every rotation of the stored ledger must merge to the same rows, byte for byte.
    for shift in 0..rows.len() {
        let mut rotated = rows.clone();
        rotated.rotate_left(shift);
        let ledger = Ledger::new(rotated).expect("no duplicate fingerprints");
        let merged = merge(&ledger, &findings, NOW);
        assert_eq!(merged.rows(), baseline.rows(), "rotation {shift}");
        assert_eq!(
            merged.to_string(),
            baseline.to_string(),
            "rotation {shift}: the report too"
        );
        assert_eq!(merged.rows().len(), 3, "no entry was duplicated");
    }
}

/// A ledger holding findings that have since gone resolves each one, in a stable order.
#[test]
fn resolutions_are_ordered_by_fingerprint_not_by_arrival() {
    let stale = compare(
        &declared(),
        &Observation::new(
            "h1",
            Some(OBSERVED),
            Some("collector run"),
            vec![
                UnitMeasurement::new("a.service", Some("inactive"), false).expect("a measurement"),
                UnitMeasurement::new("opt.service", Some("inactive"), false)
                    .expect("a measurement"),
            ],
            vec![],
        )
        .expect("an observation"),
        WINDOW,
        NOW,
    )
    .expect("a declared subject");
    let rows = merge(&Ledger::empty(), &stale, NOW).rows().to_vec();

    let mut reversed = rows.clone();
    reversed.reverse();
    let forward = merge(&Ledger::new(rows).expect("no duplicates"), &healthy(), NOW);
    let backward = merge(
        &Ledger::new(reversed).expect("no duplicates"),
        &healthy(),
        NOW,
    );

    assert_eq!(forward.rows(), backward.rows());
    assert_eq!(forward.resolved().len(), 3);
    let mut sorted: Vec<_> = forward.rows().iter().map(|row| row.fingerprint()).collect();
    let unsorted = sorted.clone();
    sorted.sort();
    assert_eq!(sorted, unsorted, "resolved entries in fingerprint order");
}

/// The stored ledger holds one row per fingerprint, and refuses two.
#[test]
fn a_ledger_holding_one_fingerprint_twice_is_refused() {
    let merged = merge(&Ledger::empty(), &broken(), NOW);
    let row = merged.rows()[0].clone();
    let digest = row.fingerprint().as_str().to_owned();
    let refusal = Ledger::new(vec![row.clone(), row]).expect_err("two entries, one identity");
    assert_eq!(refusal.code(), "duplicate_ledger_entry");
    assert!(refusal.to_string().contains(&digest));
}

/// A stored record this version cannot read is refused, not guessed at.
#[test]
fn a_stored_record_with_an_unknown_code_is_refused() {
    let merged = merge(&Ledger::empty(), &broken(), NOW);
    let good = merged.rows()[0].stored();

    for (field, value) in [
        ("severity", "critical"),
        ("kind", "required_absent"),
        ("state", "open"),
    ] {
        let mut broken = good.clone();
        match field {
            "severity" => broken.severity = value.to_owned(),
            "kind" => broken.kind = value.to_owned(),
            _ => broken.state = value.to_owned(),
        }
        let refusal = LedgerRecord::restore(broken).expect_err("an unknown code");
        assert_eq!(refusal.code(), "malformed_record", "{field}");
        assert!(refusal.to_string().contains(value), "{field}");
    }

    let mut bad_digest = good.clone();
    bad_digest.fingerprint = "ABC".to_owned();
    let refusal = LedgerRecord::restore(bad_digest).expect_err("not a fingerprint");
    assert_eq!(refusal.code(), "malformed_fingerprint");

    let mut uppercase = good;
    uppercase.fingerprint = uppercase.fingerprint.to_uppercase();
    let refusal = LedgerRecord::restore(uppercase).expect_err("not lowercase hex");
    assert_eq!(refusal.code(), "malformed_fingerprint");
}

/// A stored record round-trips, so what a caller writes is what this crate reads.
#[test]
fn a_stored_record_round_trips_including_a_resolution() {
    let merged = merge(&Ledger::empty(), &broken(), NOW);
    let ledger = Ledger::new(merged.rows().to_vec()).expect("no duplicate fingerprints");
    let resolved = merge(&ledger, &healthy(), NOW);

    let stored: StoredRecord = resolved.rows()[0].stored();
    assert_eq!(stored.state, "resolved");
    assert_eq!(stored.severity, "high");
    assert_eq!(stored.kind, "required-absent");
    assert_eq!(
        stored.resolved_at.as_deref(),
        Some(NOW.to_string().as_str())
    );
    let restored = LedgerRecord::restore(stored).expect("a record this crate wrote");
    assert_eq!(restored, resolved.rows()[0]);
    assert_eq!(restored.severity(), Severity::High);
    assert_eq!(restored.kind(), Kind::RequiredAbsent);
}

/// The merge never reads a clock: the instant it stamps is the one it was handed.
#[test]
fn resolution_is_stamped_with_the_callers_instant() {
    let merged = merge(&Ledger::empty(), &broken(), NOW);
    let ledger = Ledger::new(merged.rows().to_vec()).expect("no duplicate fingerprints");
    let later = Timestamp::parse("2027-01-01T00:00:00Z").expect("a UTC instant");
    let resolved = merge(&ledger, &healthy(), later);

    assert_eq!(
        resolved.rows()[0].resolved_at(),
        Some("2027-01-01T00:00:00Z")
    );
    assert_eq!(
        resolved.to_string(),
        "0 outstanding, 1 resolved by this merge, 1 stored"
    );
}

// Not ported: the reference resolved every entry it did not see, because it never asked whether the
// run could see it. These three are the rule the crate adds.

/// A stale run cannot resolve an entry it never had evidence about.
///
/// The run measured the unit running, but its evidence is outside the window, so it reports that it
/// is not evidence - and a condition nobody measured is not a condition that ended.
#[test]
fn a_stale_run_does_not_resolve_an_open_entry() {
    let ledger = ledger_of(&broken());
    assert_eq!(ledger.len(), 1, "one entry from the failing run");

    let stale = compare(&declared(), &stale_active(), WINDOW, NOW).expect("a declared subject");
    assert!(
        stale.rows().iter().any(|row| row.kind() == Kind::NotFresh),
        "the stale run reports itself as not evidence"
    );

    let outcome = merge(&ledger, &stale, NOW);
    assert!(
        outcome.resolved().is_empty(),
        "nothing is resolved without evidence"
    );
    assert_eq!(outcome.held(), 1, "the open entry is carried forward");
    let carried = outcome
        .rows()
        .iter()
        .find(|row| row.kind() == Kind::RequiredAbsent)
        .expect("the entry is still stored");
    assert_ne!(
        carried.state(),
        State::Resolved,
        "a stale run leaves an open entry open"
    );
    assert_eq!(carried.count(), 1, "the count is unchanged");
    assert_eq!(carried.resolved_at(), None, "it has not ended");
    assert_eq!(
        outcome.to_string(),
        "2 outstanding, 0 resolved by this merge, 2 stored",
        "the stale run's own finding is outstanding too, beside the entry it could not clear"
    );
}

/// A fresh run that does not measure the unit cannot resolve it either.
///
/// The declaration still names the unit and the run is evidence, but the collector never covered it,
/// which is a fault in the measurement rather than a statement that the unit came back.
#[test]
fn a_run_that_does_not_measure_the_unit_cannot_resolve_it() {
    let ledger = ledger_of(&broken());
    let partial = compare(
        &declared(),
        &observed_at(Some(OBSERVED), true, false),
        WINDOW,
        NOW,
    )
    .expect("a declared subject");
    assert!(
        partial
            .rows()
            .iter()
            .any(|row| row.kind() == Kind::Unmeasured),
        "the run reports the unit as never measured"
    );

    let outcome = merge(&ledger, &partial, NOW);
    assert!(
        outcome.resolved().is_empty(),
        "an unmeasured unit is not a resolved one"
    );
    assert_eq!(outcome.held(), 1);
    let carried = outcome
        .rows()
        .iter()
        .find(|row| row.kind() == Kind::RequiredAbsent)
        .expect("the entry is still stored");
    assert_ne!(carried.state(), State::Resolved);
    assert_eq!(carried.resolved_at(), None);
}

/// The control: a fresh run that measures the unit running does resolve it.
///
/// Without this the rule above would be satisfied by a ledger that never resolves anything.
#[test]
fn a_fresh_run_that_measures_the_unit_active_resolves_it() {
    let ledger = ledger_of(&broken());
    let healthy = compare(&declared(), &fresh_active(), WINDOW, NOW).expect("a declared subject");
    assert!(
        healthy.rows().is_empty(),
        "a fresh run with the unit running reports nothing"
    );

    let outcome = merge(&ledger, &healthy, NOW);
    assert_eq!(outcome.held(), 0, "there is nothing to hold back");
    assert_eq!(outcome.resolved().len(), 1, "the entry is resolved");
    assert_eq!(outcome.resolved()[0].state(), State::Resolved);
    assert!(
        outcome.resolved()[0].resolved_at().is_some(),
        "resolved at the instant supplied"
    );
}
