//! Planning and reversing one recorded run.
//!
//! The reference is `engine.py` `rollback` L814-909 and `_tenant_or_stub` L911-941, with the
//! tests from `tests/test_operational_reversal.py`. Each test names what it covers. The adapter
//! outcomes are values, so no adapter is built anywhere in this file.

mod support;

use reversal_plan::{Completeness, Outcome, Record, Refusal, Reversal, StepOutcome, Verdict};

/// ported: tests/test_operational_reversal.py ::test_rollback_is_inert_without_apply (L179).
///
/// The plan changes nothing: it has no receipt, no record and no effect. Acting is a second call,
/// and that call is what needs the outcomes.
#[test]
fn a_plan_is_inert_until_outcomes_arrive() {
    let runs = support::runs();
    let plan = runs
        .plan_reversal(support::RUN)
        .expect("the fixture's run is reversible");
    assert_eq!(plan.verdict(), Verdict::Reversible);
    assert!(plan.is_reversible());
    assert!(plan.findings().is_empty());
    // Nothing in the log moved, and a second plan answers the same thing.
    let again = runs
        .plan_reversal(support::RUN)
        .expect("the fixture's run is reversible");
    assert_eq!(plan, again);
}

/// ported: tests/test_operational_reversal.py ::test_rollback_is_inert_without_apply (L185-186), on
/// the plan this crate returns instead of a mutable result.
///
/// A plan names what it would reverse and produces no receipt; a receipt exists only after outcomes
/// arrive.
#[test]
fn a_preview_has_no_receipt() {
    let runs = support::runs();
    let plan = runs
        .plan_reversal(support::RUN)
        .expect("the fixture's run is reversible");
    assert_eq!(plan.would_reverse().len(), support::RECORDED.len());
}

/// ported: tests/test_operational_reversal.py ::test_rollback_reverses_a_cycle (L198-209).
///
/// A reversal names every recorded step and reports the ones that were done.
#[test]
fn a_reversal_reverses_the_recorded_cycle() {
    let runs = support::runs();
    let plan = runs
        .plan_reversal(support::RUN)
        .expect("the fixture's run is reversible");
    let outcomes = support::done(plan.would_reverse().len());

    let reversal = plan
        .reverse(&outcomes, "tars", support::instant(1_700_000_000.0), None)
        .expect("the outcomes match the plan");

    assert_eq!(
        support::line(reversal.reversed()),
        support::REVERSAL.join(",")
    );
    assert!(reversal.failed().is_empty());
    assert_eq!(reversal.completeness(), Completeness::Complete);
    assert!(reversal.is_complete());
}

/// ported: tests/test_operational_reversal.py ::test_rollback_runs_in_reverse_provision_order
/// (L212-238).
///
/// Reverse of the recorded order, not reverse alphabetical. Sorting looked right and was not: it
/// agrees with the reverse of a short list by accident and diverges as soon as the list is long,
/// which is the only case that matters.
#[test]
fn a_reversal_follows_the_reverse_of_the_recorded_order() {
    assert_ne!(
        support::REVERSAL.join(","),
        reversed_sorted(&support::RECORDED),
        "the recorded order must not be alphabetical, or this test proves nothing"
    );

    let runs = support::runs();
    let plan = runs
        .plan_reversal(support::RUN)
        .expect("the fixture's run is reversible");
    assert_eq!(
        support::line(plan.would_reverse()),
        support::REVERSAL.join(",")
    );
}

/// ported: tests/test_operational_reversal.py ::test_rollback_refuses_when_a_later_cycle_superseded_it
/// (L241-251).
///
/// The refusal names the supersessor, and nothing is planned.
#[test]
fn a_run_superseded_by_a_later_cycle_is_refused() {
    let mut records = support::run_records(support::TENANT, support::RUN, 100.0);
    records.extend(support::run_records(support::TENANT, "run-2", 200.0));
    let runs = support::runs_of(&records);

    let refusal = runs
        .plan_reversal(support::RUN)
        .expect_err("a superseded run is not reversible");
    assert_eq!(refusal.code(), "superseded");
    assert_eq!(
        refusal,
        Refusal::Superseded {
            run: support::RUN.to_owned(),
            by: "run-2".to_owned(),
            started_at: support::instant(200.0),
        }
    );
    assert!(refusal.to_string().contains("superseded"));
}

/// ported: tests/test_operational_reversal.py ::test_rollback_of_an_unknown_run_is_an_error (L254-256).
#[test]
fn an_unknown_run_is_refused() {
    let runs = support::runs();
    let refusal = runs
        .plan_reversal("run-does-not-exist")
        .expect_err("there is no such run");
    assert_eq!(refusal.code(), "unknown_run");
    assert!(refusal.to_string().contains("run-does-not-exist"));
}

/// ported: tests/test_operational_reversal.py ::test_rollback_is_idempotent (L259-266).
///
/// Running it twice must recognise its own work rather than reverse twice. Here the recognition is
/// the plan's verdict, and a second attempt to act on that plan is refused.
#[test]
fn a_second_reversal_reports_already_reversed() {
    let mut records = support::run_records(support::TENANT, support::RUN, 100.0);
    records.push(Record::rolled_back(support::RUN, support::stamp(400.0)));
    let runs = support::runs_of(&records);

    let plan = runs
        .plan_reversal(support::RUN)
        .expect("an already-reversed run is not an error");
    assert_eq!(
        plan.verdict(),
        Verdict::AlreadyReversed {
            at: Some(support::instant(400.0)),
            by: reversal_plan::MarkBy::RolledBackRecord,
        }
    );
    assert!(plan.would_reverse().is_empty());
    assert!(!plan.is_reversible());

    let refusal = plan
        .reverse(&[], "tars", support::instant(1_700_000_000.0), None)
        .expect_err("an already-reversed plan names nothing");
    assert_eq!(refusal.code(), "plan_not_reversible");
    assert!(refusal.to_string().contains("already_reversed"));
}

/// ported: tests/test_operational_reversal.py ::test_rollback_emits_a_receipt (L273-279) and
/// ::test_a_receipt_names_actor_and_scope (L160-173).
#[test]
fn a_receipt_names_the_actor_and_the_run() {
    let runs = support::runs();
    let plan = runs
        .plan_reversal(support::RUN)
        .expect("the fixture's run is reversible");
    let outcomes = support::done(plan.would_reverse().len());
    let reversal = plan
        .reverse(&outcomes, "tars", support::instant(1_700_000_000.0), None)
        .expect("the outcomes match the plan");

    let receipt = reversal.receipt();
    assert_eq!(receipt.actor(), "tars");
    assert_eq!(receipt.activity_ref(), support::RUN);
    assert_eq!(receipt.action(), reversal_plan::Action::Rollback);
    assert_eq!(receipt.result(), Outcome::Ok);
    assert_eq!(receipt.tenant(), support::TENANT);
    assert_eq!(receipt.systems().len(), support::RECORDED.len());
    assert_eq!(receipt.reason(), None);
    assert!(receipt.render().contains("\"activityRef\":\"run-1\""));
}

/// ported: tests/test_operational_reversal.py ::test_rollback_works_with_the_store_unavailable
/// (L282-296).
///
/// The port cannot fail this way: a reversal is planned from records alone, and the crate has no
/// store to be unavailable. The test is kept because the guarantee is the point, and it is now
/// structural rather than a case a caller has to survive.
#[test]
fn a_reversal_needs_no_tenant_record() {
    let records = support::run_records(support::TENANT, support::RUN, 100.0);
    let runs = support::runs_of(&records);
    let plan = runs
        .plan_reversal(support::RUN)
        .expect("records are enough");
    let outcomes = support::done(plan.would_reverse().len());
    let reversal = plan
        .reverse(&outcomes, "tars", support::instant(1_700_000_000.0), None)
        .expect("the outcomes match the plan");
    assert!(!reversal.reversed().is_empty());
}

/// ported: tests/test_operational_reversal.py ::test_rollback_does_not_drop_the_database (L383-395).
///
/// The reference parks the database instead of dropping it, because dropping is irreversible
/// (engine.py, L876-883). Here no step is special-cased at all: the caller's outcome says what
/// happened, so an irreversible act is the caller's to refuse, and this crate cannot quietly perform
/// one. A step named after a database is reversed like any other, and the receipt says so.
#[test]
fn no_step_is_special_cased() {
    let runs = support::runs();
    let plan = runs
        .plan_reversal(support::RUN)
        .expect("the fixture's run is reversible");
    assert!(plan.would_reverse().iter().any(|step| step == "database"));

    let outcomes = support::done(plan.would_reverse().len());
    let reversal = plan
        .reverse(&outcomes, "tars", support::instant(1_700_000_000.0), None)
        .expect("the outcomes match the plan");
    assert_eq!(
        reversal
            .reversed()
            .iter()
            .filter(|step| step.as_str() == "database")
            .count(),
        1
    );
}

/// A run the log records no actions for is reversible, reverses nothing and is complete, with an
/// `ok` receipt: the reference's empty loop still writes a receipt and a marker (engine.py,
/// L868-899).
#[test]
fn a_run_with_no_steps_reverses_nothing_and_is_complete() {
    let records = vec![Record::run_start(
        support::TENANT,
        support::RUN,
        support::stamp(100.0),
    )];
    let runs = support::runs_of(&records);
    let plan = runs.plan_reversal(support::RUN).expect("nothing to refuse");
    assert!(plan.would_reverse().is_empty());
    assert!(plan.is_reversible());

    let reversal = plan
        .reverse(&[], "tars", support::instant(1_700_000_000.0), None)
        .expect("an empty outcome list matches an empty plan");
    assert!(reversal.is_complete());
    assert_eq!(reversal.receipt().result(), Outcome::Ok);
    assert!(reversal.retry_plan().would_reverse().is_empty());
}

/// The outcome list is the plan's length, and a mismatch is refused rather than shortened: a receipt
/// that dropped a planned step would report an act that did not happen.
#[test]
fn a_mismatched_outcome_list_is_refused() {
    let runs = support::runs();
    let plan = runs
        .plan_reversal(support::RUN)
        .expect("the fixture's run is reversible");
    let refusal = plan
        .reverse(
            &support::done(3),
            "tars",
            support::instant(1_700_000_000.0),
            None,
        )
        .expect_err("three outcomes cannot answer ten steps");
    assert_eq!(
        refusal,
        Refusal::OutcomeCount {
            planned: support::RECORDED.len(),
            supplied: 3,
        }
    );
}

/// A step that fails is reported with the adapter's own words and is not in the reversed list.
#[test]
fn a_failed_step_is_reported_in_the_adapter_s_own_words() {
    let runs = support::runs();
    let plan = runs
        .plan_reversal(support::RUN)
        .expect("the fixture's run is reversible");
    let mut outcomes = support::done(plan.would_reverse().len());
    if let Some(first) = outcomes.first_mut() {
        *first = StepOutcome::failed("the adapter refused: no such router");
    }

    let reversal = plan
        .reverse(&outcomes, "tars", support::instant(1_700_000_000.0), None)
        .expect("the outcomes match the plan");
    assert_eq!(reversal.completeness(), Completeness::Partial);
    assert_eq!(reversal.failed().len(), 1);
    assert_eq!(
        reversal.failed().first().map(reversal_plan::Failure::step),
        Some("dns")
    );
    assert_eq!(
        reversal
            .failed()
            .first()
            .map(reversal_plan::Failure::reason),
        Some("the adapter refused: no such router")
    );
    assert_eq!(reversal.reversed().len(), support::RECORDED.len() - 1);
}

/// The rendered receipt, pinned byte for byte for a two-step run.
#[test]
fn the_receipt_render_is_pinned() {
    let records = vec![
        Record::run_start(support::TENANT, support::RUN, support::stamp(100.0)),
        Record::action(
            support::TENANT,
            support::RUN,
            "provision.identity",
            support::stamp(101.0),
        ),
        Record::action(
            support::TENANT,
            support::RUN,
            "provision.database",
            support::stamp(102.0),
        ),
    ];
    let runs = support::runs_of(&records);
    let plan = runs.plan_reversal(support::RUN).expect("reversible");
    let reversal = plan
        .reverse(
            &support::done(2),
            "tars",
            support::instant(1_700_000_000.0),
            None,
        )
        .expect("the outcomes match the plan");
    assert_eq!(
        reversal.receipt().render(),
        concat!(
            "{\"at\":1700000000,\"actor\":\"tars\",\"action\":\"rollback\",",
            "\"activityRef\":\"run-1\",\"result\":\"ok\",",
            "\"scope\":{\"tenant\":\"acme\",\"systems\":[\"database\",\"identity\"]},",
            "\"reason\":null,",
            "\"detail\":{\"reversed\":[\"database\",\"identity\"],\"failed\":[]}}"
        )
    );
}

/// A retention class arrives as caller data and is written only when it was supplied
/// (gotcha 11).
#[test]
fn a_retention_class_is_written_only_when_supplied() {
    let runs = support::runs();
    let plan = runs.plan_reversal(support::RUN).expect("reversible");
    let outcomes = support::done(plan.would_reverse().len());
    let without = plan
        .reverse(&outcomes, "tars", support::instant(1_700_000_000.0), None)
        .expect("the outcomes match the plan");
    assert!(!without.receipt().render().contains("retention"));

    let with = plan
        .reverse(
            &outcomes,
            "tars",
            support::instant(1_700_000_000.0),
            Some(reversal_plan::Retention::new("for-checking", "indefinite")),
        )
        .expect("the outcomes match the plan");
    assert!(
        with.receipt()
            .render()
            .ends_with("\"retention\":{\"class\":\"for-checking\",\"window\":\"indefinite\"}}")
    );
}

/// The retry plan asks for the same run again without consulting its mark, so a partial reversal can
/// be finished.
#[test]
fn a_retry_plan_is_what_failed() {
    let runs = support::runs();
    let plan = runs.plan_reversal(support::RUN).expect("reversible");
    let outcomes = support::outcomes(&[
        Some("dns is unreachable"),
        None,
        Some("chat refused"),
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

    let retry = reversal.retry_plan();
    assert_eq!(retry.run_id(), support::RUN);
    assert_eq!(retry.tenant(), support::TENANT);
    assert!(retry.is_reversible());
    assert_eq!(
        support::line(retry.would_reverse()),
        "dns,chat",
        "the failed steps, in the order they were attempted"
    );
}

/// A `Reversal` is a value: two runs over the same plan and outcomes are equal, receipts included.
#[test]
fn a_reversal_is_a_value() {
    let runs = support::runs();
    let plan = runs.plan_reversal(support::RUN).expect("reversible");
    let outcomes = support::done(plan.would_reverse().len());
    let at = support::instant(1_700_000_000.0);
    let first: Reversal = plan
        .reverse(&outcomes, "tars", at, None)
        .expect("the outcomes match the plan");
    let second = plan
        .reverse(&outcomes, "tars", at, None)
        .expect("the outcomes match the plan");
    assert_eq!(first, second);
}

/// The recorded order, sorted: `sorted()` in the reference's own test.
fn sorted(steps: &[&str]) -> Vec<String> {
    let mut sorted: Vec<String> = steps.iter().map(|step| (*step).to_owned()).collect();
    sorted.sort();
    sorted
}

/// The reverse of the sorted order, which is not the reverse of the recorded order.
fn reversed_sorted(steps: &[&str]) -> String {
    let mut sorted = sorted(steps);
    sorted.reverse();
    sorted.join(",")
}
