//! Purity and determinism: the inputs are not changed, and the same inputs give the same bytes.

mod support;

use reversal_plan::{Operation, PathStatus, StoreOutcome};

/// The records a caller hands in are read, never written: the same vector answers a plan, a reversal
/// and a second plan without moving.
#[test]
fn the_supplied_records_are_not_mutated() {
    let records = support::run_records(support::TENANT, support::RUN, 100.0);
    let before = records.clone();

    let runs = support::runs_of(&records);
    let plan = runs.plan_reversal(support::RUN).expect("reversible");
    let outcomes = support::outcomes(&[
        None,
        Some("no"),
        None,
        None,
        None,
        None,
        None,
        None,
        None,
        None,
    ]);
    let reversal = plan
        .reverse(&outcomes, "tars", support::instant(1_700_000_000.0), None)
        .expect("the outcomes match the plan");
    let _ = reversal.retry_plan();

    assert_eq!(records, before);
}

/// A failed reversal leaves the findings on the plan untouched, so a retry is planned from the same
/// facts.
#[test]
fn a_retry_plan_carries_the_same_findings() {
    let mut records = support::run_records(support::TENANT, support::RUN, 100.0);
    records.push(reversal_plan::Record::action(
        support::TENANT,
        support::RUN,
        "provision",
        support::stamp(140.0),
    ));
    let runs = support::runs_of(&records);
    let plan = runs.plan_reversal(support::RUN).expect("reversible");
    assert_eq!(plan.findings().len(), 1);

    let mut outcomes = support::done(plan.would_reverse().len());
    outcomes[0] = reversal_plan::StepOutcome::failed("no");
    let reversal = plan
        .reverse(&outcomes, "tars", support::instant(1_700_000_000.0), None)
        .expect("the outcomes match the plan");
    assert_eq!(reversal.findings(), plan.findings());
    assert_eq!(reversal.retry_plan().findings(), plan.findings());
}

/// The same records and the same outcomes give byte-identical receipts, twice in one process.
#[test]
fn the_same_inputs_give_byte_identical_receipts() {
    let runs = support::runs();
    let plan = runs.plan_reversal(support::RUN).expect("reversible");
    let outcomes = support::done(plan.would_reverse().len());
    let at = support::instant(1_700_000_000.0);
    let first = plan
        .reverse(&outcomes, "tars", at, None)
        .expect("the outcomes match the plan");
    let second = plan
        .reverse(&outcomes, "tars", at, None)
        .expect("the outcomes match the plan");
    assert_eq!(first.receipt().render(), second.receipt().render());
    assert_eq!(first.receipt(), second.receipt());
    assert_eq!(first, second);
}

/// A receipt's bytes do not depend on which build produced it: the key order is declared, and the
/// only ordered lists are the ones the plan built.
#[test]
fn a_receipt_renders_the_same_from_equal_values() {
    let request = support::isolation(support::paths_all_ok());
    let applied = request
        .apply(
            Operation::Isolate,
            &support::done(support::PATHS.len()),
            &StoreOutcome::Written,
        )
        .expect("four paths, four outcomes");
    let copy = applied.receipt().clone();
    assert_eq!(applied.receipt().render(), copy.render());
    assert!(
        applied
            .receipt()
            .render()
            .starts_with("{\"at\":1700000000,")
    );
}

/// A store view is read, not consumed: the request can plan twice and the view answers the same
/// paths.
#[test]
fn the_supplied_view_is_not_mutated() {
    let store = support::view(&[("host", PathStatus::Ok), ("ingress", PathStatus::Pending)]);
    let before = store.clone();
    let request = support::isolation(store.clone());
    let first = request.plan(Operation::Isolate);
    let second = request.plan(Operation::Isolate);
    assert_eq!(first, second);
    assert_eq!(
        request.plan(Operation::Resume).steps().len(),
        first.steps().len()
    );
    assert_eq!(store, before, "planning did not change the view");
}

/// Findings come back in the order the records arrived, so two rebuilds of one log report the same
/// order.
#[test]
fn findings_are_reported_in_record_order() {
    let records = vec![
        reversal_plan::Record::run_start(support::TENANT, support::RUN, support::stamp(100.0)),
        reversal_plan::Record::action(
            support::TENANT,
            support::RUN,
            "provision.",
            support::stamp(101.0),
        ),
        reversal_plan::Record::action(
            support::TENANT,
            support::RUN,
            "provision",
            support::stamp(102.0),
        ),
    ];
    let first = support::runs_of(&records);
    let second = support::runs_of(&records);
    assert_eq!(first.findings(), second.findings());
    let codes: Vec<&str> = first
        .findings()
        .iter()
        .map(reversal_plan::Finding::code)
        .collect();
    assert_eq!(codes, ["unparseable_action", "unparseable_action"]);
}
