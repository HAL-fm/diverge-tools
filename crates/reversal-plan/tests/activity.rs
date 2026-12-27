//! The activity log, rebuilt: how a run's steps are read, and what the log says about order and
//! supersession.
//!
//! The reference is `activity.py` at ece0c58. Each test names the lines it covers. A record
//! here is what the caller's parser produced, so nothing in this file reads a file.

mod support;

use reversal_plan::{Finding, Instant, Mark, MarkBy, Record, Stamp, StepOutcome};

/// ported: activity.py runs_for L222-263, and tests/test_operational_reversal.py
/// ::test_a_provision_run_is_recorded_with_a_run_id (L98).
///
/// A run is rebuilt from its start, its actions and its end, and carries the steps in recorded order.
#[test]
fn a_run_is_rebuilt_with_its_steps() {
    let runs = support::runs();
    assert_eq!(runs.len(), 1);
    let run = runs.run(support::RUN).expect("the fixture's run");
    assert_eq!(run.run_id(), support::RUN);
    assert_eq!(run.tenant(), support::TENANT);
    assert_eq!(run.started_at(), support::instant(100.0));
    assert_eq!(run.finished_at(), Some(support::instant(150.0)));
    assert_eq!(support::line(run.steps()), support::RECORDED.join(","));
    assert!(!run.is_reversed());
}

/// ported: tests/test_operational_reversal.py ::test_every_provisioned_step_is_in_the_run (L108).
///
/// A run with no recorded steps cannot be reversed, so the fixture has to record all of them.
#[test]
fn every_recorded_step_is_in_the_run() {
    let runs = support::runs();
    let run = runs.run(support::RUN).expect("the fixture's run");
    for step in support::RECORDED {
        assert!(
            run.steps().iter().any(|recorded| recorded == step),
            "the run does not record {step}"
        );
    }
}

/// ported: tests/test_operational_reversal.py ::test_the_log_survives_a_process_restart (L123).
///
/// The rebuild keeps no state between calls, so a second process reading the same records sees the
/// same runs.
#[test]
fn a_rebuild_keeps_no_state_between_calls() {
    let records = support::run_records(support::TENANT, support::RUN, 100.0);
    let first = support::runs_of(&records);
    let second = support::runs_of(&records);
    assert_eq!(first, second);
    assert_eq!(
        support::line(second.run(support::RUN).expect("the run").steps()),
        support::RECORDED.join(",")
    );
}

/// ported: tests/test_operational_reversal.py ::test_a_corrupt_line_does_not_destroy_the_log (L138).
///
/// The truncated tail is the caller's to count (activity.py, line 218: `corrupt_lines`); what this
/// crate must not do is lose the records that did parse. The file below is cut short mid-run, which
/// is what a crash looks like: the run and the steps before the cut survive.
#[test]
fn a_truncated_tail_costs_one_record_not_the_log() {
    let records = vec![
        Record::run_start(support::TENANT, support::RUN, support::stamp(100.0)),
        Record::action(
            support::TENANT,
            support::RUN,
            "provision.identity",
            support::stamp(101.0),
        ),
        // The next line was truncated by the crash, so the caller produced no record for it.
        Record::action(
            support::TENANT,
            support::RUN,
            "provision.secrets",
            support::stamp(103.0),
        ),
    ];

    let runs = support::runs_of(&records);
    let run = runs.run(support::RUN).expect("the run survived the cut");
    assert_eq!(support::line(run.steps()), "identity,secrets");
}

/// ported: activity.py L244-248, the comment's own example: `provision.database` and
/// `reconcile.host.healed` both record the step as the second token, not the third.
#[test]
fn the_step_is_the_token_after_the_verb() {
    let records = vec![
        Record::run_start(support::TENANT, support::RUN, support::stamp(100.0)),
        Record::action(
            support::TENANT,
            support::RUN,
            "provision.forge",
            support::stamp(101.0),
        ),
        Record::action(
            support::TENANT,
            support::RUN,
            "reconcile.forge.healed",
            support::stamp(102.0),
        ),
    ];
    let runs = support::runs_of(&records);
    assert_eq!(
        support::line(runs.run(support::RUN).expect("the run").steps()),
        "forge,forge",
        "the second token is the step, not the third"
    );
}

/// ported: activity.py L248 (`append(parts[1])`): duplicates are kept, in order, and case is kept.
#[test]
fn duplicates_and_case_are_kept_as_recorded() {
    let records = vec![
        Record::run_start(support::TENANT, support::RUN, support::stamp(100.0)),
        Record::action(
            support::TENANT,
            support::RUN,
            "provision.Forge",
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
            "provision.Forge",
            support::stamp(103.0),
        ),
    ];
    let runs = support::runs_of(&records);
    assert_eq!(
        support::line(runs.run(support::RUN).expect("the run").steps()),
        "Forge,forge,Forge"
    );
}

/// ported: activity.py L242 (`elif rec.get("type") == "action" and rid in starts`).
///
/// An action recorded before its run's start is not part of the run, and neither is one naming a run
/// the log does not hold.
#[test]
fn an_action_the_log_cannot_place_is_ignored() {
    let records = vec![
        Record::action(
            support::TENANT,
            support::RUN,
            "provision.identity",
            support::stamp(99.0),
        ),
        Record::run_start(support::TENANT, support::RUN, support::stamp(100.0)),
        Record::action(
            support::OTHER,
            support::RUN,
            "provision.database",
            support::stamp(101.0),
        ),
        Record::action(
            support::TENANT,
            "run-nobody-recorded",
            "provision.host",
            support::stamp(102.0),
        ),
    ];
    let runs = support::runs_of(&records);
    let run = runs.run(support::RUN).expect("the run");
    assert!(run.steps().is_empty());
    assert!(runs.run("run-nobody-recorded").is_none());
}

/// ported: activity.py L234 (`"started_at": rec.get("at", 0.0)`).
///
/// A start record with no instant reads as zero, which is the reference's own default.
#[test]
fn a_start_without_an_instant_reads_as_zero() {
    let records = vec![Record::run_start(
        support::TENANT,
        support::RUN,
        Stamp::absent(),
    )];
    let runs = support::runs_of(&records);
    assert_eq!(
        runs.run(support::RUN).expect("the run").started_at(),
        Instant::ZERO
    );
}

/// ported: activity.py L249-250 (`finished_at = rec.get("at")`).
#[test]
fn a_run_end_without_an_instant_leaves_the_run_unfinished() {
    let records = vec![
        Record::run_start(support::TENANT, support::RUN, support::stamp(100.0)),
        Record::run_end(support::TENANT, support::RUN, Stamp::absent()),
    ];
    let runs = support::runs_of(&records);
    assert_eq!(runs.run(support::RUN).expect("the run").finished_at(), None);
}

/// ported: activity.py L257-262, the explicit marker, which is the only record written for the
/// purpose of saying a run was reversed.
#[test]
fn a_rolled_back_record_marks_the_run() {
    let mut records = support::run_records(support::TENANT, support::RUN, 100.0);
    records.push(Record::rolled_back(support::RUN, support::stamp(400.0)));
    let runs = support::runs_of(&records);
    let run = runs.run(support::RUN).expect("the run");
    assert!(run.is_reversed());
    assert_eq!(run.mark().map(Mark::by), Some(MarkBy::RolledBackRecord));
    assert_eq!(run.mark().and_then(Mark::at), Some(support::instant(400.0)));
}

/// ported: activity.py superseded L292-306. A later run for the same tenant supersedes.
#[test]
fn a_later_run_for_the_same_tenant_supersedes() {
    let mut records = support::run_records(support::TENANT, support::RUN, 100.0);
    records.extend(support::run_records(support::TENANT, "run-2", 200.0));
    let runs = support::runs_of(&records);
    assert_eq!(
        runs.superseded_by(support::RUN).map(|run| run.run_id()),
        Some("run-2")
    );
    assert!(runs.superseded_by("run-2").is_none());
}

/// ported: activity.py L304. The comparison is `>`, so equal start instants do not supersede.
#[test]
fn a_run_started_at_the_same_instant_does_not_supersede() {
    let mut records = support::run_records(support::TENANT, support::RUN, 100.0);
    records.extend(support::run_records(support::TENANT, "run-2", 100.0));
    let runs = support::runs_of(&records);
    assert!(runs.superseded_by(support::RUN).is_none());
}

/// ported: activity.py L301 (`runs_for(run.slug)`). Another tenant's later run supersedes nothing.
#[test]
fn a_later_run_for_another_tenant_does_not_supersede() {
    let mut records = support::run_records(support::TENANT, support::RUN, 100.0);
    records.extend(support::run_records(support::OTHER, "run-2", 200.0));
    let runs = support::runs_of(&records);
    assert!(runs.superseded_by(support::RUN).is_none());
}

/// ported: activity.py L301-305. The scan returns the first strictly later run in file order, not the
/// latest one, which is what makes the refusal name a stable supersessor.
#[test]
fn the_first_strictly_later_run_in_file_order_is_named() {
    let mut records = support::run_records(support::TENANT, support::RUN, 100.0);
    records.extend(support::run_records(support::TENANT, "run-2", 300.0));
    records.extend(support::run_records(support::TENANT, "run-3", 200.0));
    let runs = support::runs_of(&records);
    assert_eq!(
        runs.superseded_by(support::RUN).map(|run| run.run_id()),
        Some("run-2"),
        "the first later run in file order wins, even though run-3 carries the later instant"
    );
}

/// A run with no recorded actions is a run: it exists, it has no steps, and nothing about it is
/// invented.
#[test]
fn a_run_with_no_actions_has_no_steps() {
    let records = vec![Record::run_start(
        support::TENANT,
        support::RUN,
        support::stamp(100.0),
    )];
    let runs = support::runs_of(&records);
    let run = runs.run(support::RUN).expect("the run");
    assert!(run.steps().is_empty());
    assert!(!run.is_reversed());
}

/// A finding is about the run it names, and it never stops the rebuild.
#[test]
fn a_finding_names_the_run_it_is_about() {
    let records = vec![
        Record::run_start(support::TENANT, support::RUN, support::stamp(100.0)),
        Record::action(
            support::TENANT,
            support::RUN,
            "provision",
            support::stamp(101.0),
        ),
    ];
    let runs = support::runs_of(&records);
    let findings = runs.findings();
    assert_eq!(findings.len(), 1);
    assert_eq!(
        findings.first().map(Finding::code),
        Some("unparseable_action")
    );
    assert_eq!(
        findings.first().and_then(Finding::run_id),
        Some(support::RUN)
    );
    assert!(runs.run(support::RUN).is_some());
}

/// The step a finding is about is not in the run's steps, so the plan cannot name it.
#[test]
fn an_unparseable_action_is_not_a_step() {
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
            "provision",
            support::stamp(102.0),
        ),
    ];
    let runs = support::runs_of(&records);
    assert_eq!(
        support::line(runs.run(support::RUN).expect("the run").steps()),
        "identity"
    );
}

/// A reversal's outcomes arrive positionally, so the plan's own step count is the contract. This is
/// the arithmetic the caller's list has to match; nothing here sorts or deduplicates it.
#[test]
fn the_plan_and_the_outcomes_have_one_length() {
    let runs = support::runs();
    let plan = runs
        .plan_reversal(support::RUN)
        .expect("the run is reversible");
    let outcomes = support::done(plan.would_reverse().len());
    assert_eq!(outcomes.len(), support::RECORDED.len());
    assert!(
        plan.reverse(&outcomes, "tars", support::instant(1_700_000_000.0), None)
            .is_ok()
    );
}

/// `StepOutcome` is the whole adapter seam: a done step and a failed one are values, so a test can
/// supply them without an adapter anywhere.
#[test]
fn a_step_outcome_is_a_value() {
    let done = StepOutcome::Done;
    let failed = StepOutcome::failed("the adapter refused");
    assert!(done.is_done());
    assert!(!failed.is_done());
    assert_eq!(
        failed,
        StepOutcome::Failed {
            reason: "the adapter refused".to_owned()
        }
    );
}
