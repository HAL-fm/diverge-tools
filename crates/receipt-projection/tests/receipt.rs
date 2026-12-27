//! The receipt: the action derived from an outcome, the summary line, and the reference that
//! carries it to the bus.
//!
//! Ported from the reference's receipt tests, cited per test, plus the summary vectors measured
//! against the reference.

mod support;

use receipt_projection::{Action, Code, Counts, Failure, Outcome, Profile, SubjectSpec};

/// ported: `test_receipt_projection_from_reconciliation_result`
///
/// Covers `receipts.py` lines 114-143 and the attach at 145-148: the action is `applied`, the
/// reference is the one supplied, and the subject carries the receipt afterwards.
#[test]
fn receipt_projection_from_an_outcome() {
    let projector = support::projector();
    let receipt = projector
        .receipt(
            &support::applied(),
            support::AT,
            "reconciler-a",
            "https://bus.invalid/a/1",
        )
        .expect("a receipt");
    assert_eq!(receipt.action, Action::Applied);
    assert_eq!(receipt.activity_ref, "https://bus.invalid/a/1");

    let subject = projector
        .config_subject(&SubjectSpec::new("mesh-node", "mesh-a", support::empty()))
        .expect("a subject");
    let attached = projector
        .attach(&subject, &receipt)
        .expect("a valid attach");

    assert_eq!(attached.receipts.len(), 1);
    assert_eq!(attached.receipts.first(), Some(&receipt));
    attached
        .check(projector.profile())
        .expect("the subject is still valid with its receipt");
}

/// ported: `test_dry_run_receipt_action_is_planned`
///
/// Covers `receipts.py` lines 121-124: a successful dry run is `planned`.
#[test]
fn a_dry_run_receipt_action_is_planned() {
    let receipt = support::projector()
        .receipt(
            &support::planned(),
            support::AT,
            "reconciler-a",
            "https://bus.invalid/a/2",
        )
        .expect("a receipt");

    assert_eq!(receipt.action, Action::Planned);
}

/// ported: `test_failed_receipt_action_is_failed`
///
/// Covers `receipts.py` lines 121-126: a failure is `failed`, whether or not it was a dry run.
#[test]
fn a_failed_receipt_action_is_failed() {
    let projector = support::projector();
    let applied_failure = projector
        .receipt(
            &support::failed(),
            support::AT,
            "reconciler-a",
            "https://bus.invalid/a/3",
        )
        .expect("a receipt");
    assert_eq!(applied_failure.action, Action::Failed);

    // The reference checks failure first, so a failed dry run is `failed` too.
    let mut dry_failure = Outcome::failed(support::TENANT, Failure::new("boom"));
    dry_failure.dry_run = true;
    let receipt = projector
        .receipt(
            &dry_failure,
            support::AT,
            "reconciler-a",
            "https://bus.invalid/a/4",
        )
        .expect("a receipt");
    assert_eq!(receipt.action, Action::Failed);
}

/// The whole receipt document, as the reference renders it (`receipts.py` lines 136-142).
#[test]
fn the_receipt_renders_the_reference_document() {
    assert_eq!(
        support::receipt().to_json(),
        concat!(
            r#"{"action":"applied","activityRef":"https://bus.invalid/a/1","#,
            r#""actor":"reconciler-a","at":"2026-01-02T03:04:05.678Z","#,
            r#""result":"tenant=tenant-a success=True dry_run=False provisioned=2 updated=0 "#,
            r#"peered=0 deprovisioned=0 diff=3"}"#
        )
    );
}

/// The summary line is the reference's, field for field (`receipts.py` lines 127-133), with the
/// booleans spelled as Python spells them.
#[test]
fn the_summary_is_the_reference_line() {
    assert_eq!(
        support::applied().summary(),
        "tenant=tenant-a success=True dry_run=False provisioned=2 updated=0 peered=0 deprovisioned=0 diff=3"
    );
    assert_eq!(
        support::planned().summary(),
        "tenant=tenant-a success=True dry_run=True provisioned=0 updated=0 peered=0 deprovisioned=0 diff=0"
    );
    assert_eq!(
        support::failed().summary(),
        "tenant=tenant-a success=False dry_run=False provisioned=0 updated=0 peered=0 deprovisioned=0 diff=0 error_phase=PROVISIONING error=boom"
    );
}

/// A failure with no phase prints the error and nothing else, where the reference prints
/// `error_phase=None` (gotcha 8).
#[test]
fn an_absent_phase_is_absent_rather_than_none() {
    let summary = Outcome::failed(support::TENANT, Failure::new("boom")).summary();

    assert_eq!(
        summary,
        "tenant=tenant-a success=False dry_run=False provisioned=0 updated=0 peered=0 deprovisioned=0 diff=0 error=boom"
    );
    assert!(!summary.contains("None"), "{summary}");
    assert!(!summary.contains("error_phase"), "{summary}");
}

/// A successful dry run that carries an error keeps the success's action and prints the error
/// without inventing a phase (gotcha 8).
#[test]
fn a_success_carrying_an_error_is_still_a_plan() {
    let outcome = support::planned().with_failure(Failure::new("odd"));
    let receipt = support::projector()
        .receipt(
            &outcome,
            support::AT,
            "reconciler-a",
            "https://bus.invalid/a/6",
        )
        .expect("a receipt");

    assert_eq!(receipt.action, Action::Planned);
    assert_eq!(
        receipt.result.as_deref(),
        Some(
            "tenant=tenant-a success=True dry_run=True provisioned=0 updated=0 peered=0 deprovisioned=0 diff=0 error=odd"
        )
    );
}

/// The reference mints a reference with `uuid4` when none is supplied (`receipts.py` line 140).
/// This crate mints nothing: the caller's reference is the receipt's, and
/// [`Profile::receipt_ref`] renders the reference's shape from a token the caller produced
/// (gotcha 4).
#[test]
fn the_activity_reference_is_the_callers() {
    let projector = support::projector();
    let receipt = projector
        .receipt(
            &support::applied(),
            support::AT,
            "reconciler-a",
            "urn:x:y:z",
        )
        .expect("a receipt");

    assert_eq!(receipt.activity_ref, "urn:x:y:z");
    assert_eq!(
        Profile::neutral().receipt_ref("0f8fad5b"),
        "urn:diverge:fleet:activity:0f8fad5b"
    );
    assert_eq!(
        receipt.at,
        support::AT,
        "the instant is the caller's, not a clock's"
    );
}

/// The instant is checked for shape, where the reference's validator has no `date-time` assertion
/// to make (gotcha 7).
#[test]
fn an_instant_that_is_not_an_instant_is_refused() {
    let refusal = support::projector()
        .receipt(
            &support::applied(),
            "yesterday",
            "reconciler-a",
            "https://bus.invalid/a/1",
        )
        .expect_err("not an instant");

    assert_eq!(refusal.code(), Code::ContractViolation);
    assert_eq!(refusal.violations().len(), 1);
    assert_eq!(
        refusal
            .violations()
            .first()
            .expect("one")
            .path()
            .to_string(),
        "at"
    );
}

/// A reference that is not a URI is refused, where the reference's validator accepts one
/// (gotcha 7).
#[test]
fn a_reference_that_is_not_a_uri_is_refused() {
    let refusal = support::projector()
        .receipt(
            &support::applied(),
            support::AT,
            "reconciler-a",
            "not a uri",
        )
        .expect_err("not a uri");

    assert_eq!(refusal.code(), Code::ContractViolation);
    assert_eq!(
        refusal
            .violations()
            .first()
            .expect("one")
            .path()
            .to_string(),
        "activityRef"
    );
}

/// An action outside the contract's six is refused where the reference refuses it: measured, the
/// reference's `attach_receipt` raises on `action: "bogus"`.
#[test]
fn an_action_outside_the_vocabulary_is_refused() {
    let receipt = receipt_projection::Receipt {
        at: support::AT.to_owned(),
        actor: "reconciler-a".to_owned(),
        action: Action::parse("bogus"),
        activity_ref: "https://bus.invalid/a/1".to_owned(),
        result: None,
    };

    let refusal = receipt.check().expect_err("bogus is not an action");
    assert_eq!(refusal.code(), Code::ContractViolation);
    assert_eq!(
        refusal
            .violations()
            .first()
            .expect("one")
            .path()
            .to_string(),
        "action"
    );
    assert_eq!(Action::parse("rolled_back"), Action::RolledBack);
    assert!(Action::parse("rolled_back").is_known());
}

/// Counts are added with checked arithmetic: an overflowing total is `None`, never a wrapped
/// number, and no count is narrowed with a cast.
#[test]
fn counts_add_with_checked_arithmetic() {
    let sum = Counts {
        provisioned: 1,
        updated: 2,
        peered: 3,
        deprovisioned: 4,
        diff: 9,
    };
    assert_eq!(sum.parts_total(), Some(10));

    let overflow = Counts {
        provisioned: u64::MAX,
        updated: 1,
        ..Counts::default()
    };
    assert_eq!(overflow.parts_total(), None);

    // A count that does not fit an i64 is carried as its exact decimal text, not narrowed.
    assert_eq!(
        receipt_projection::Value::from(u64::MAX).to_json(),
        "\"18446744073709551615\""
    );
    assert_eq!(
        receipt_projection::Value::from(u64::from(u32::MAX)).to_json(),
        "4294967295"
    );
}
