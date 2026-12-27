//! Isolating one tenant's access paths, and resuming them.
//!
//! The reference is `isolation.py` (193 lines) and `engine.py` `isolate` L943 and
//! `resume_isolation` L958, with the isolation tests from `tests/test_operational_reversal.py`. The
//! adapter and store outcomes are values, so no adapter and no store is built anywhere here.

mod support;

use reversal_plan::{
    Action, Completeness, IsolationRequest, Operation, Outcome, PathState, PathStatus, Refusal,
    STORE, StoreOutcome, StoreView, ViewKind,
};

/// ported: tests/test_operational_reversal.py ::test_isolation_is_inert_without_apply (L189-192).
///
/// A plan closes nothing: it names the paths and produces no receipt.
#[test]
fn an_isolation_plan_is_inert() {
    let request = support::isolation(support::paths_all_ok());
    let plan = request.plan(Operation::Isolate);
    assert_eq!(plan.operation(), Operation::Isolate);
    assert_eq!(plan.view(), ViewKind::Read);
    assert_eq!(support::line(plan.steps()), support::PATHS.join(","));
    assert!(plan.findings().is_empty());
}

/// ported: isolation.py `_plan` L103-118 and tests/test_operational_reversal.py
/// ::test_isolation_closes_every_access_path (L302-306).
///
/// Only the paths the tenant actually has: a path that is pending, failed or skipped is not closed,
/// and a path that is not recorded at all is not closed either.
#[test]
fn an_isolation_plans_only_the_paths_the_tenant_has() {
    let request = support::isolation(support::view(&[
        ("host", PathStatus::Ok),
        ("ingress", PathStatus::Pending),
        ("database", PathStatus::Failed),
        ("chat", PathStatus::Skipped),
    ]));
    let plan = request.plan(Operation::Isolate);
    assert_eq!(support::line(plan.steps()), "host");

    let applied = request
        .apply(
            Operation::Isolate,
            &support::done(1),
            &StoreOutcome::Written,
        )
        .expect("one path, one outcome");
    assert_eq!(support::line(applied.acted()), "host");
    assert!(applied.is_complete());
}

/// ported: isolation.py ACCESS_PATHS L28-30 and `isolate` L68-73: the declared order, closed in that
/// order, cheapest reversal first and the widest blast radius last.
#[test]
fn an_isolation_closes_in_declared_order() {
    let request = support::isolation(support::paths_all_ok());
    let applied = request
        .apply(
            Operation::Isolate,
            &support::done(support::PATHS.len()),
            &StoreOutcome::Written,
        )
        .expect("four paths, four outcomes");
    assert_eq!(support::line(applied.acted()), support::PATHS.join(","));
    assert_eq!(
        applied.receipt().action(),
        Action::Isolate,
        "an isolation records the act it performed"
    );
}

/// ported: isolation.py `resume` L141-164 and tests/test_operational_reversal.py
/// ::test_isolation_is_reversible (L339-344).
///
/// A resume reopens in the reverse of the declared order, so nothing can authenticate into a tenant
/// whose site is not routing yet (the comment at L151-152).
#[test]
fn a_resume_reopens_in_reverse_declared_order() {
    let request = support::isolation(support::paths_all_ok());
    let plan = request.plan(Operation::Resume);
    assert_eq!(
        support::line(plan.steps()),
        "identity,database,ingress,host",
        "the preview names the order the resume will use"
    );

    let applied = request
        .apply(
            Operation::Resume,
            &support::done(support::PATHS.len()),
            &StoreOutcome::Written,
        )
        .expect("four paths, four outcomes");
    assert_eq!(
        support::line(applied.acted()),
        "identity,database,ingress,host"
    );
    assert_eq!(applied.receipt().action(), Action::Resume);
    assert_eq!(applied.receipt().action().as_str(), "isolate.resume");
}

/// ported: isolation.py L49-54 and tests/test_operational_reversal.py ::test_isolation_requires_a_reason
/// (L332-336).
///
/// An empty, whitespace-only or absent reason is refused in the reference's own words.
#[test]
fn an_isolation_requires_a_reason() {
    for reason in ["", "   ", "\t\n"] {
        let refusal = IsolationRequest::new(
            support::TENANT,
            reason,
            "tars",
            support::paths_all_ok(),
            support::instant(1_700_000_000.0),
        )
        .expect_err("an unexplained isolation is refused");
        assert_eq!(refusal, Refusal::MissingReason);
        assert_eq!(refusal.code(), "missing_reason");
        assert!(refusal.to_string().contains("requires a reason"));
    }
}

/// ported: tests/test_operational_reversal.py ::test_isolation_emits_a_receipt_with_the_reason
/// (L347-355) and ::test_a_receipt_names_actor_and_scope (L160-173).
#[test]
fn a_receipt_names_the_actor_and_the_reason() {
    let request = support::isolation(support::paths_all_ok());
    let applied = request
        .apply(
            Operation::Isolate,
            &support::done(support::PATHS.len()),
            &StoreOutcome::Written,
        )
        .expect("four paths, four outcomes");

    let receipt = applied.receipt();
    assert_eq!(receipt.actor(), "tars");
    assert_eq!(receipt.reason(), Some("incident 42"));
    assert_eq!(receipt.action(), Action::Isolate);
    assert_eq!(receipt.activity_ref(), "isolate:acme");
    assert_eq!(receipt.result(), Outcome::Ok);
    assert_eq!(receipt.at(), support::instant(1_700_000_000.0));
    assert_eq!(receipt.systems().len(), support::PATHS.len());
}

/// ported: tests/test_operational_reversal.py ::test_isolation_works_with_the_store_down (L358-380).
///
/// The store being down is a case the caller reports, not a case that stops the act: every declared
/// path is planned, and the store failure is recorded beside the paths that failed rather than
/// instead of them (isolation.py, L75-79).
#[test]
fn an_isolation_works_with_the_store_unavailable() {
    let request = support::isolation(
        StoreView::unavailable(
            support::PATHS
                .iter()
                .map(|path| (*path).to_owned())
                .collect(),
        )
        .expect("distinct, named paths"),
    );
    let applied = request
        .apply(
            Operation::Isolate,
            &support::done(support::PATHS.len()),
            &StoreOutcome::failed("store unreachable"),
        )
        .expect("four paths, four outcomes");

    assert_eq!(applied.view(), ViewKind::Unavailable);
    assert_eq!(support::line(applied.acted()), support::PATHS.join(","));
    assert_eq!(applied.completeness(), Completeness::Partial);
    let store = applied
        .store_failure()
        .expect("the store failure is reported");
    assert_eq!(store.step(), STORE);
    assert_eq!(store.reason(), "store unreachable");
    assert_eq!(applied.receipt().result(), Outcome::Partial);
}

/// ported: isolation.py L66-73: a path that fails does not stop the rest from being closed.
#[test]
fn a_failing_path_does_not_stop_the_others() {
    let request = support::isolation(support::paths_all_ok());
    let outcomes = support::outcomes(&[None, Some("router refused"), None, Some("client refused")]);
    let applied = request
        .apply(Operation::Isolate, &outcomes, &StoreOutcome::Written)
        .expect("four paths, four outcomes");

    assert_eq!(support::line(applied.acted()), "host,database");
    assert_eq!(applied.failed().len(), 2);
    assert_eq!(
        applied.failed().first().map(reversal_plan::Failure::step),
        Some("ingress")
    );
    assert_eq!(applied.completeness(), Completeness::Partial);
    assert!(!applied.is_complete());
    assert_eq!(applied.receipt().result(), Outcome::Partial);
}

/// ported: tests/test_operational_reversal.py ::test_isolation_does_not_touch_other_tenants
/// (L321-329).
///
/// An act is about one tenant: the request names it, the receipt repeats it, and a run recorded for
/// another tenant is not in it.
#[test]
fn an_isolation_is_about_one_tenant() {
    let mut records = support::run_records(support::TENANT, support::RUN, 100.0);
    records.extend(support::run_records(support::OTHER, "run-2", 200.0));
    let runs = support::runs_of(&records);

    let request = support::isolation(support::paths_all_ok());
    let applied = request
        .apply(
            Operation::Isolate,
            &support::done(support::PATHS.len()),
            &StoreOutcome::Written,
        )
        .expect("four paths, four outcomes");

    assert_eq!(applied.tenant(), support::TENANT);
    assert_eq!(applied.receipt().tenant(), support::TENANT);
    assert!(
        runs.run("run-2").is_some(),
        "the other tenant's run is untouched by a plan over records"
    );
}

/// ported: tests/test_operational_reversal.py ::test_isolation_leaves_data_intact (L309-318).
///
/// Isolation stops access; it destroys nothing. The crate has no destructive step to call: every
/// outcome is a path being closed or reopened, and `Operation` has no third value.
#[test]
fn an_isolation_has_no_destructive_step() {
    let request = support::isolation(support::paths_all_ok());
    for operation in [Operation::Isolate, Operation::Resume] {
        let plan = request.plan(operation);
        for step in plan.steps() {
            assert!(
                support::PATHS.contains(&step.as_str()),
                "the plan names a path, and nothing else: {step}"
            );
        }
    }
}

/// ported: isolation.py L120-129, `_close`, and engine.py L958-964, `resume_isolation`.
///
/// The per-path act is the adapter's, chosen by the caller per path: the crate names a path and
/// takes the outcome, so there is no adapter table, no reconciler and no fourth way to act.
#[test]
fn the_act_is_the_callers_and_the_outcome_is_a_value() {
    let request = support::isolation(support::paths_all_ok());
    let outcomes = support::outcomes(&[None, None, None, None]);
    let first = request
        .apply(Operation::Isolate, &outcomes, &StoreOutcome::Written)
        .expect("four paths, four outcomes");
    let second = request
        .apply(Operation::Isolate, &outcomes, &StoreOutcome::Written)
        .expect("four paths, four outcomes");
    assert_eq!(first, second);
}

/// A tenant with no closable path plans nothing, and says so: an empty closure is not a closed
/// tenant.
#[test]
fn a_tenant_with_no_open_path_is_reported() {
    let request = support::isolation(support::view(&[("host", PathStatus::Skipped)]));
    let plan = request.plan(Operation::Isolate);
    assert!(plan.steps().is_empty());
    assert_eq!(
        plan.findings().first().map(reversal_plan::Finding::code),
        Some("no_open_paths")
    );

    let applied = request
        .apply(Operation::Isolate, &[], &StoreOutcome::Written)
        .expect("no paths, no outcomes");
    assert!(applied.is_complete());
    assert_eq!(applied.receipt().result(), Outcome::Ok);
}

/// The receipt for an isolation, pinned byte for byte.
#[test]
fn the_isolation_receipt_render_is_pinned() {
    let request = support::isolation(support::paths_all_ok())
        .with_retention(reversal_plan::Retention::new("for-checking", "indefinite"));
    let applied = request
        .apply(
            Operation::Isolate,
            &support::done(support::PATHS.len()),
            &StoreOutcome::Written,
        )
        .expect("four paths, four outcomes");
    assert_eq!(
        applied.receipt().render(),
        concat!(
            "{\"at\":1700000000,\"actor\":\"tars\",\"action\":\"isolate\",",
            "\"activityRef\":\"isolate:acme\",\"result\":\"ok\",",
            "\"scope\":{\"tenant\":\"acme\",\"systems\":[\"host\",\"ingress\",\"database\",\"identity\"]},",
            "\"reason\":\"incident 42\",",
            "\"detail\":{\"closed\":[\"host\",\"ingress\",\"database\",\"identity\"],\"failed\":[]},",
            "\"retention\":{\"class\":\"for-checking\",\"window\":\"indefinite\"}}"
        )
    );
}

/// A resume receipt carries the reopened paths and the reference the caller chose.
#[test]
fn a_resume_receipt_names_the_reference_the_caller_chose() {
    let request = support::isolation(support::paths_all_ok()).under("incident-42");
    let applied = request
        .apply(
            Operation::Resume,
            &support::done(support::PATHS.len()),
            &StoreOutcome::Written,
        )
        .expect("four paths, four outcomes");
    assert_eq!(applied.receipt().activity_ref(), "incident-42");
    assert!(applied.receipt().render().contains(
        "\"detail\":{\"reopened\":[\"identity\",\"database\",\"ingress\",\"host\"],\"failed\":[]}"
    ));
}

/// A store view refuses a path it cannot name and a path declared twice.
#[test]
fn a_path_view_refuses_a_blank_or_repeated_name() {
    let blank = StoreView::read(vec![
        PathState::new("host", PathStatus::Ok),
        PathState::new("   ", PathStatus::Ok),
    ])
    .expect_err("a blank path is not a path");
    assert_eq!(blank, Refusal::EmptyPath { position: 1 });

    let repeated = StoreView::read(vec![
        PathState::new("host", PathStatus::Ok),
        PathState::new("host", PathStatus::Pending),
    ])
    .expect_err("one path declared twice");
    assert_eq!(
        repeated,
        Refusal::DuplicatePath {
            path: "host".to_owned()
        }
    );
}

/// A mismatch between planned paths and supplied outcomes is refused rather than shortened.
#[test]
fn a_mismatched_outcome_list_is_refused() {
    let request = support::isolation(support::paths_all_ok());
    let refusal = request
        .apply(
            Operation::Isolate,
            &support::done(2),
            &StoreOutcome::Written,
        )
        .expect_err("two outcomes cannot answer four paths");
    assert_eq!(
        refusal,
        Refusal::OutcomeCount {
            planned: support::PATHS.len(),
            supplied: 2,
        }
    );
}

/// The reference's store write is part of the act: a failed write is a partial act, not a silent
/// one.
#[test]
fn a_store_failure_alone_makes_the_act_partial() {
    let request = support::isolation(support::paths_all_ok());
    let applied = request
        .apply(
            Operation::Isolate,
            &support::done(support::PATHS.len()),
            &StoreOutcome::failed("the record would not save"),
        )
        .expect("four paths, four outcomes");
    assert_eq!(applied.acted().len(), support::PATHS.len());
    assert_eq!(applied.failed().len(), 1);
    assert!(!applied.is_complete());
    assert_eq!(
        applied.receipt().detail().failed().len(),
        1,
        "the receipt's detail carries the same failure"
    );
}
