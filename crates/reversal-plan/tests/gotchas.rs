//! The eleven gotchas, each as a test that says what the reference does and what this crate does.
//!
//! Every one of these was measured against a running copy of the reference at ece0c58, or read off
//! the lines the test cites. The resolution is [`lib.rs`](../src/lib.rs) `# Gotchas`.

mod support;

use reversal_plan::{
    Completeness, Finding, Instant, IsolationRequest, Operation, PathStatus, Record, Refusal,
    StepOutcome, StoreOutcome, StoreView, Verdict, ViewKind,
};

/// gotcha 1: `engine.py` L857 computes `steps = list(reversed(run.actions)) if apply else []`, so a
/// dry-run rollback of a ten-step run answers `would_reverse: []`. The dry run is the default and the
/// operator's only preview, and it previewed nothing.
///
/// This crate computes the reversed steps whether or not anyone applies them, and the preview is the
/// same list the act is held to. The reference's rule is restated here beside ours, so the contrast
/// is a test rather than a comment.
#[test]
fn gotcha_1_the_preview_shows_the_steps_the_act_will_use() {
    // The reference's rule, restated exactly: engine.py, line 857.
    fn reference_would_reverse(apply: bool, recorded: &[&str]) -> Vec<String> {
        if apply {
            recorded
                .iter()
                .rev()
                .map(|step| (*step).to_owned())
                .collect()
        } else {
            Vec::new()
        }
    }
    assert_eq!(
        reference_would_reverse(false, &support::RECORDED),
        Vec::<String>::new(),
        "the reference's dry run names no steps"
    );
    assert_eq!(
        reference_would_reverse(true, &support::RECORDED).len(),
        support::RECORDED.len(),
        "the reference's apply names every step"
    );

    // Ours: the preview is the plan, and the plan names what the act will use.
    let runs = support::runs();
    let plan = runs
        .plan_reversal(support::RUN)
        .expect("the fixture's run is reversible");
    assert_eq!(
        support::line(plan.would_reverse()),
        support::REVERSAL.join(",")
    );
    assert_eq!(
        plan.would_reverse(),
        reference_would_reverse(true, &support::RECORDED),
        "the preview is the list an applied reversal would use"
    );

    // And the act is held to it: an outcome list of any other length is refused.
    let short = plan.reverse(
        &support::done(3),
        "tars",
        support::instant(1_700_000_000.0),
        None,
    );
    assert_eq!(
        short.map(|_| ()).map_err(|refusal| refusal.code()),
        Err("outcome_count")
    );
}

/// gotcha 2: `engine.py` L839-846 answers "already reversed" before L848-855 asks whether a later
/// cycle superseded the run. The order is kept: a run reversed and then superseded reports
/// already-reversed, not supersession.
#[test]
fn gotcha_2_already_reversed_wins_over_superseded() {
    let mut records = support::run_records(support::TENANT, support::RUN, 100.0);
    records.extend(support::run_records(support::TENANT, "run-2", 200.0));
    records.push(Record::rolled_back(support::RUN, support::stamp(300.0)));
    let runs = support::runs_of(&records);
    assert!(
        runs.superseded_by(support::RUN).is_some(),
        "the fixture must be superseded, or this test proves nothing"
    );

    let plan = runs
        .plan_reversal(support::RUN)
        .expect("an already-reversed run is not refused");
    assert_eq!(
        plan.verdict(),
        Verdict::AlreadyReversed {
            at: Some(support::instant(300.0)),
            by: reversal_plan::MarkBy::RolledBackRecord,
        }
    );
    assert!(plan.findings().is_empty());
}

/// gotcha 3: `engine.py` L899 marks the run reversed even when steps failed, so a retry reports
/// already-reversed and never retries the failed steps.
///
/// Here a partial reversal is partial, the failed steps come back in the order they were attempted,
/// and the retry is planned from those steps rather than from the run.
#[test]
fn gotcha_3_a_partial_reversal_is_partial_and_plannable_again() {
    let runs = support::runs();
    let plan = runs
        .plan_reversal(support::RUN)
        .expect("the fixture's run is reversible");
    let outcomes = support::outcomes(&[
        None,
        Some("the router refused"),
        None,
        Some("the client refused"),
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

    assert_eq!(reversal.completeness(), Completeness::Partial);
    assert!(!reversal.is_complete());
    assert_eq!(
        reversal.receipt().result(),
        reversal_plan::Outcome::Partial,
        "the receipt says partial, so a reader is not told the run is back to its prior state"
    );
    assert_eq!(
        support::line(reversal.retry_plan().would_reverse()),
        "ingress,forge",
        "the failed steps, in the order they were attempted"
    );
}

/// gotcha 3 and 4 together: a rollback receipt whose result is `partial` is not a reversal mark, so
/// the run stays plannable, and the finding says a partial reversal happened.
#[test]
fn gotcha_3_a_partial_rollback_receipt_does_not_mark_the_run() {
    let mut records = support::run_records(support::TENANT, support::RUN, 100.0);
    records.push(Record::receipt(
        support::RUN,
        "rollback",
        "partial",
        support::stamp(300.0),
    ));
    let runs = support::runs_of(&records);
    let run = runs.run(support::RUN).expect("the run");
    assert!(!run.is_reversed());

    let plan = runs.plan_reversal(support::RUN).expect("still plannable");
    assert!(plan.is_reversible());
    assert_eq!(
        plan.findings().first().map(Finding::code),
        Some("partial_reversal")
    );

    // The reference writes the explicit marker as well, and would then report already-reversed.
    // Given both records, this crate marks the run and keeps the finding, so the contradiction is
    // visible instead of silent.
    records.push(Record::rolled_back(support::RUN, support::stamp(301.0)));
    let with_marker = support::runs_of(&records);
    let plan = with_marker
        .plan_reversal(support::RUN)
        .expect("a marked run is answered, not refused");
    assert!(matches!(plan.verdict(), Verdict::AlreadyReversed { .. }));
    assert_eq!(
        plan.findings().first().map(Finding::code),
        Some("partial_reversal")
    );
}

/// gotcha 4: the rollback-receipt branch in `runs_for` is dead. It looks the run up by `run_id`
/// (activity.py L229) but a rollback receipt carries the run id only as `activityRef` (engine.py
/// L893), so `rolled_back_at` stayed null - measured.
///
/// Here a receipt is recognised by its `activityRef`, which is what the branch intended.
#[test]
fn gotcha_4_a_rollback_receipt_is_recognised_by_its_activity_ref() {
    let mut records = support::run_records(support::TENANT, support::RUN, 100.0);
    records.push(Record::receipt(
        support::RUN,
        "rollback",
        "ok",
        support::stamp(300.0),
    ));
    let runs = support::runs_of(&records);
    let run = runs.run(support::RUN).expect("the run");
    assert!(run.is_reversed(), "the receipt marks the run it names");
    assert_eq!(
        run.mark().map(reversal_plan::Mark::by),
        Some(reversal_plan::MarkBy::RollbackReceipt)
    );

    // A receipt naming another run marks nothing, and one whose result is a failure is not evidence.
    let mut other = support::run_records(support::TENANT, support::RUN, 100.0);
    other.push(Record::receipt(
        "run-elsewhere",
        "rollback",
        "ok",
        support::stamp(300.0),
    ));
    other.push(Record::receipt(
        support::RUN,
        "rollback",
        "failed",
        support::stamp(301.0),
    ));
    let runs = support::runs_of(&other);
    assert!(!runs.run(support::RUN).expect("the run").is_reversed());
}

/// gotcha 5: reversal acts on recorded steps, which can repeat or be absent. A step recorded twice
/// appears twice and is reversed twice, and its two attempts can differ.
#[test]
fn gotcha_5_a_step_recorded_twice_is_reversed_twice() {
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
            "provision.forge",
            support::stamp(102.0),
        ),
        Record::action(
            support::TENANT,
            support::RUN,
            "provision.forge",
            support::stamp(103.0),
        ),
    ];
    let runs = support::runs_of(&records);
    let plan = runs.plan_reversal(support::RUN).expect("reversible");
    assert_eq!(
        support::line(plan.would_reverse()),
        "forge,forge,identity",
        "duplicates are kept in recorded order, reversed"
    );

    let outcomes = support::outcomes(&[None, Some("the second attempt failed"), None]);
    let reversal = plan
        .reverse(&outcomes, "tars", support::instant(1_700_000_000.0), None)
        .expect("the outcomes match the plan");
    assert_eq!(support::line(reversal.reversed()), "forge,identity");
    assert_eq!(reversal.failed().len(), 1);
    assert_eq!(
        reversal.failed().first().map(reversal_plan::Failure::step),
        Some("forge")
    );
    assert_eq!(
        support::line(reversal.retry_plan().would_reverse()),
        "forge",
        "only the attempt that failed is left"
    );
}

/// gotcha 5, the other half: a run with no actions reverses nothing and reports complete, exactly as
/// the reference's empty loop does.
#[test]
fn gotcha_5_a_run_with_no_actions_reverses_nothing_and_is_complete() {
    let runs = support::runs_of(&[Record::run_start(
        support::TENANT,
        support::RUN,
        support::stamp(100.0),
    )]);
    let plan = runs.plan_reversal(support::RUN).expect("reversible");
    let reversal = plan
        .reverse(&[], "tars", support::instant(1_700_000_000.0), None)
        .expect("an empty plan takes an empty outcome list");
    assert!(reversal.is_complete());
    assert_eq!(reversal.receipt().result(), reversal_plan::Outcome::Ok);
}

/// gotcha 6: `engine.py` L911-941 replaces an unreadable tenant with a stub that marks every path
/// `ok`, so an isolation during a store outage attempts everything - and cannot tell the outage from
/// a tenant that does not exist (measured: a dry run for an unknown tenant plans all four paths).
///
/// Here the caller says which world it is in, and the plan and result carry the answer.
#[test]
fn gotcha_6_the_result_says_which_store_case_applied() {
    let read = support::isolation(support::view(&[
        ("host", PathStatus::Ok),
        ("ingress", PathStatus::Failed),
    ]));
    let plan = read.plan(Operation::Isolate);
    assert_eq!(plan.view(), ViewKind::Read);
    assert_eq!(support::line(plan.steps()), "host");
    assert!(plan.findings().is_empty());

    let unavailable = support::isolation(
        StoreView::unavailable(vec!["host".to_owned(), "ingress".to_owned()])
            .expect("distinct names"),
    );
    let plan = unavailable.plan(Operation::Isolate);
    assert_eq!(plan.view(), ViewKind::Unavailable);
    assert_eq!(support::line(plan.steps()), "host,ingress");
    let finding = plan.findings().first().expect("a finding names the case");
    assert_eq!(finding.code(), "store_unavailable");
    assert!(finding.to_string().contains("cannot be told from a tenant"));

    let applied = unavailable
        .apply(
            Operation::Isolate,
            &support::done(2),
            &StoreOutcome::Written,
        )
        .expect("two paths, two outcomes");
    assert_eq!(applied.view(), ViewKind::Unavailable);
}

/// gotcha 6, the fail-closed half: an unavailable store with no declared paths is refused, because an
/// empty closure would read as an isolated tenant.
#[test]
fn gotcha_6_an_unavailable_store_with_no_declared_paths_is_refused() {
    let refusal = StoreView::unavailable(Vec::new()).expect_err("nothing to fall back on");
    assert_eq!(refusal, Refusal::NoDeclaredPaths);
    assert_eq!(refusal.code(), "no_declared_paths");
}

/// gotcha 7: `isolation.py` L132-147 resumes without checking that the tenant was isolated, so a
/// resume of an active tenant reopens its paths and records a receipt.
///
/// Kept. The crate has no store to check against, and a refusal would need one; the receipt is the
/// check, and a mistaken resume is visible in it.
#[test]
fn gotcha_7_a_resume_of_a_tenant_that_was_never_isolated_is_recorded() {
    let request = support::isolation(support::paths_all_ok());
    let applied = request
        .apply(
            Operation::Resume,
            &support::done(support::PATHS.len()),
            &StoreOutcome::Written,
        )
        .expect("a resume is not refused for want of an isolation");
    assert_eq!(applied.acted().len(), support::PATHS.len());
    assert_eq!(applied.receipt().action().as_str(), "isolate.resume");
    assert_eq!(applied.receipt().result(), reversal_plan::Outcome::Ok);
}

/// gotcha 8: `activity.py` L246-248 drops an action with no separator and appends an empty step name
/// for `provision.`. Here both are findings on the plan, and an empty step is never a step.
#[test]
fn gotcha_8_unparseable_actions_are_findings_not_silence() {
    let records = vec![
        Record::run_start(support::TENANT, support::RUN, support::stamp(100.0)),
        Record::action(
            support::TENANT,
            support::RUN,
            "provision",
            support::stamp(101.0),
        ),
        Record::action(
            support::TENANT,
            support::RUN,
            "provision.",
            support::stamp(102.0),
        ),
        Record::action(
            support::TENANT,
            support::RUN,
            "provision.identity",
            support::stamp(103.0),
        ),
    ];
    let runs = support::runs_of(&records);
    let plan = runs.plan_reversal(support::RUN).expect("reversible");
    assert_eq!(
        support::line(plan.would_reverse()),
        "identity",
        "neither unparseable action is a step"
    );

    let codes: Vec<&str> = plan.findings().iter().map(Finding::code).collect();
    assert_eq!(codes, ["unparseable_action", "unparseable_action"]);
    let faults: Vec<&str> = plan
        .findings()
        .iter()
        .filter_map(|finding| match finding {
            Finding::UnparseableAction { fault, .. } => Some(fault.code()),
            _ => None,
        })
        .collect();
    assert_eq!(faults, ["no_separator", "empty_step"]);
    assert!(
        plan.findings()
            .iter()
            .all(|finding| finding.run_id() == Some(support::RUN))
    );
}

/// gotcha 9: a non-object line raises `AttributeError` in `runs_for` and a string `at` raises
/// `TypeError` when two starts are compared (`activity.py` L304). Here the caller owns the parse and
/// its corrupt count, and a record whose `at` is not a number refuses the rebuild with a code.
#[test]
fn gotcha_9_an_unreadable_instant_is_a_typed_refusal() {
    let records = vec![
        Record::run_start(support::TENANT, support::RUN, support::stamp(100.0)),
        Record::action(
            support::TENANT,
            support::RUN,
            "provision.identity",
            reversal_plan::Stamp::unreadable("soon"),
        ),
    ];
    let refusal = reversal_plan::Runs::rebuild(&records, &support::vocabulary())
        .expect_err("a record with no place in time cannot be ordered");
    assert_eq!(
        refusal,
        Refusal::UnreadableInstant {
            position: 1,
            found: "soon".to_owned(),
        }
    );
    assert_eq!(refusal.code(), "unreadable_instant");
    assert!(refusal.to_string().contains("\"soon\""));
}

/// gotcha 9, the arithmetic half: an instant that is not a finite number is refused where it is
/// built, so no comparison in this crate can be decided by a NaN.
#[test]
fn gotcha_9_a_non_finite_instant_is_refused() {
    for value in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        let refusal = Instant::new(value).expect_err("not a finite instant");
        assert_eq!(refusal.code(), "not_finite_instant");
    }
    assert_eq!(Instant::new(0.0).map(Instant::seconds), Ok(0.0));
}

/// gotcha 10: a duplicate `run_start` overwrites the run and appends its id a second time
/// (`activity.py` L230-241; measured: two entries, both carrying the later start time and only the
/// later action).
///
/// Here one run id is one run: the later start wins, the earlier steps are cleared as the reference
/// clears them, and the finding records both instants and what was dropped.
#[test]
fn gotcha_10_a_duplicate_start_is_a_finding_and_one_run() {
    let records = vec![
        Record::run_start(support::TENANT, support::RUN, support::stamp(100.0)),
        Record::action(
            support::TENANT,
            support::RUN,
            "provision.identity",
            support::stamp(101.0),
        ),
        Record::run_start(support::TENANT, support::RUN, support::stamp(200.0)),
        Record::action(
            support::TENANT,
            support::RUN,
            "provision.database",
            support::stamp(201.0),
        ),
    ];
    let runs = support::runs_of(&records);
    assert_eq!(runs.len(), 1, "one run id is one run");
    let run = runs.run(support::RUN).expect("the run");
    assert_eq!(run.started_at(), support::instant(200.0));
    assert_eq!(support::line(run.steps()), "database");

    let finding = runs.findings().first().expect("the duplicate is reported");
    assert_eq!(finding.code(), "duplicate_start");
    assert_eq!(
        finding,
        &Finding::DuplicateStart {
            tenant: support::TENANT.to_owned(),
            run_id: support::RUN.to_owned(),
            previous: support::instant(100.0),
            kept: support::instant(200.0),
            dropped_steps: 1,
        }
    );
}

/// gotcha 11: a receipt's retention class is validated against the reference's own registry
/// (`activity.py` L53-56). Here it is optional caller data and nothing validates it, because the
/// registry is the estate's vocabulary.
#[test]
fn gotcha_11_retention_is_caller_data_and_is_not_validated() {
    let request = support::isolation(support::paths_all_ok());
    let without = request
        .apply(
            Operation::Isolate,
            &support::done(support::PATHS.len()),
            &StoreOutcome::Written,
        )
        .expect("four paths, four outcomes");
    assert!(without.receipt().retention().is_none());
    assert!(!without.receipt().render().contains("retention"));

    let declared = IsolationRequest::new(
        support::TENANT,
        "incident 42",
        "tars",
        support::paths_all_ok(),
        support::instant(1_700_000_000.0),
    )
    .expect("a reason was supplied")
    .with_retention(reversal_plan::Retention::new(
        "anything-the-caller-declares",
        "30d",
    ));
    let with = declared
        .apply(
            Operation::Isolate,
            &support::done(support::PATHS.len()),
            &StoreOutcome::Written,
        )
        .expect("four paths, four outcomes");
    assert_eq!(
        with.receipt()
            .retention()
            .map(reversal_plan::Retention::class),
        Some("anything-the-caller-declares")
    );
    assert!(
        with.receipt().render().contains(
            "\"retention\":{\"class\":\"anything-the-caller-declares\",\"window\":\"30d\"}"
        )
    );
}

/// The finding and refusal codes the crate answers are a closed set, and a new fault gets a new code.
#[test]
fn every_code_is_distinct() {
    let refusals = [
        Refusal::MissingReason,
        Refusal::UnknownRun {
            run: "run".to_owned(),
        },
        Refusal::Superseded {
            run: "run".to_owned(),
            by: "run-2".to_owned(),
            started_at: Instant::ZERO,
        },
        Refusal::PlanNotReversible {
            run: "run".to_owned(),
            verdict: "already_reversed",
        },
        Refusal::OutcomeCount {
            planned: 1,
            supplied: 0,
        },
        Refusal::UnreadableInstant {
            position: 0,
            found: "x".to_owned(),
        },
        Refusal::NotFiniteInstant {
            found: "NaN".to_owned(),
        },
        Refusal::DuplicatePath {
            path: "host".to_owned(),
        },
        Refusal::EmptyPath { position: 0 },
        Refusal::NoDeclaredPaths,
    ];
    let mut codes: Vec<&str> = refusals.iter().map(Refusal::code).collect();
    let count = codes.len();
    codes.sort_unstable();
    codes.dedup();
    assert_eq!(codes.len(), count, "two refusals share a code");
}

/// A step outcome is either done or failed, and a failed one carries the adapter's words unchanged.
#[test]
fn a_failure_carries_the_adapters_words_unchanged() {
    let reason = "the router said: no route to \"acme\", and a backslash \\";
    let outcome = StepOutcome::failed(reason);
    let runs = support::runs();
    let plan = runs.plan_reversal(support::RUN).expect("reversible");
    let mut outcomes = support::done(plan.would_reverse().len());
    outcomes[0] = outcome;
    let reversal = plan
        .reverse(&outcomes, "tars", support::instant(1_700_000_000.0), None)
        .expect("the outcomes match the plan");
    assert_eq!(
        reversal
            .failed()
            .first()
            .map(reversal_plan::Failure::reason),
        Some(reason)
    );
    assert!(
        reversal
            .receipt()
            .render()
            .contains("no route to \\\"acme\\\""),
        "the reason is escaped, not re-worded"
    );
}
