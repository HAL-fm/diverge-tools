//! Append-only: a receipt is added, never rewritten or removed -- and a refused receipt is not
//! added at all.
//!
//! This is gotcha 1. The reference appends first and validates afterwards (`receipts.py` lines
//! 147-148), so a receipt the contract refuses stays in the list, leaves the subject invalid, and
//! makes every later attach fail too (measured: `receipts` goes from 2 to 3, the invalid entry is
//! still last, and the next valid attach raises). The RED case for this story is
//! [`a_refused_receipt_is_not_attached`].

mod support;

use receipt_projection::{Action, Code, Receipt, Subject, SubjectSpec};

/// A receipt with a valid shape except for its action, which the contract does not list.
fn refused_receipt() -> Receipt {
    Receipt {
        at: support::AT.to_owned(),
        actor: "reconciler-a".to_owned(),
        action: Action::parse("bogus"),
        activity_ref: "https://bus.invalid/a/1".to_owned(),
        result: None,
    }
}

fn subject() -> Subject {
    support::projector()
        .config_subject(&SubjectSpec::new("mesh-node", "mesh-a", support::empty()))
        .expect("a subject")
}

/// gotcha 1, the RED case: a receipt the contract refuses leaves the subject exactly as it was, and
/// the next valid attach still succeeds.
#[test]
fn a_refused_receipt_is_not_attached() {
    let projector = support::projector();
    let subject = subject();
    let before = subject.receipts.clone();

    let refusal = projector
        .attach(&subject, &refused_receipt())
        .expect_err("an action outside the vocabulary");

    assert_eq!(refusal.code(), Code::ContractViolation);
    assert_eq!(
        subject.receipts, before,
        "the caller's subject is untouched"
    );
    assert!(subject.receipts.is_empty(), "nothing was left behind");
    subject
        .check(projector.profile())
        .expect("the subject is still valid");

    let attached = projector
        .attach(&subject, &support::receipt())
        .expect("the next valid attach still works");
    assert_eq!(attached.receipts.len(), 1);
    assert_eq!(attached.receipts.first(), Some(&support::receipt()));
}

/// Append-only means the order receipts were attached in, with nothing rewritten: the earlier
/// receipts are the same values in the same places after a later attach.
#[test]
fn attaching_keeps_every_earlier_receipt_in_order() {
    let projector = support::projector();
    let first = projector
        .receipt(
            &support::planned(),
            support::AT,
            "reconciler-a",
            "https://bus.invalid/a/1",
        )
        .expect("a receipt");
    let second = projector
        .receipt(
            &support::applied(),
            support::LATER,
            "reconciler-a",
            "https://bus.invalid/a/2",
        )
        .expect("a receipt");
    let third = projector
        .receipt(
            &support::failed(),
            support::LATER,
            "reconciler-a",
            "https://bus.invalid/a/3",
        )
        .expect("a receipt");

    let subject = subject();
    let one = projector.attach(&subject, &first).expect("an attach");
    let two = projector.attach(&one, &second).expect("an attach");
    let three = projector.attach(&two, &third).expect("an attach");

    assert_eq!(three.receipts, vec![first, second, third.clone()]);
    assert_eq!(two.receipts.len(), 2, "an earlier subject is unchanged");
    assert_eq!(one.receipts.len(), 1, "and so is the first one");
    assert!(subject.receipts.is_empty(), "and so is the base");
    three.check(projector.profile()).expect("valid");
    assert!(three.to_json().contains("\"receipts\":["));
}

/// The same receipt attached twice is two entries, and each is a copy: editing the value the caller
/// holds afterwards does not reach into the subject (gotcha 6).
#[test]
fn the_same_receipt_twice_is_two_copies() {
    let projector = support::projector();
    let mut receipt = support::receipt();
    let one = projector.attach(&subject(), &receipt).expect("an attach");
    let two = projector.attach(&one, &receipt).expect("an attach");

    assert_eq!(two.receipts.len(), 2);
    assert_eq!(two.receipts.first(), two.receipts.get(1));

    receipt.result = Some("edited after the attach".to_owned());
    assert_eq!(
        two.receipts.first().and_then(|held| held.result.as_deref()),
        Some(
            "tenant=tenant-a success=True dry_run=False provisioned=2 updated=0 peered=0 deprovisioned=0 diff=3"
        )
    );
}

/// The check covers the whole subject, not only the new receipt: a receipt that would be valid in a
/// valid subject is refused in one that is not, and nothing is added.
#[test]
fn a_receipt_is_not_attached_to_a_subject_that_is_not_valid() {
    let projector = support::projector();
    let broken = Subject {
        id: "host-01".to_owned(),
        ..subject()
    };

    let refusal = projector
        .attach(&broken, &support::receipt())
        .expect_err("the identifier is not one");

    assert_eq!(refusal.code(), Code::ContractViolation);
    assert_eq!(
        refusal
            .violations()
            .first()
            .expect("one")
            .path()
            .to_string(),
        "id"
    );
    assert!(broken.receipts.is_empty());
}

/// Purity: attaching borrows, so the subject a caller passes in is never written to, and two
/// attaches from the same base give two independent subjects.
#[test]
fn attaching_does_not_write_to_the_subject_it_was_given() {
    let projector = support::projector();
    let base = subject();
    let receipt = support::receipt();

    let left = projector.attach(&base, &receipt).expect("an attach");
    let right = projector.attach(&base, &receipt).expect("an attach");

    assert_eq!(
        left, right,
        "the same base and receipt give the same subject"
    );
    assert!(base.receipts.is_empty(), "the base is unchanged");
    assert_eq!(left.receipts.len(), 1);
}

/// A receipt that is valid on its own is still refused when the subject's own platform is empty:
/// the check is of the record that would be returned, not of the arrival alone.
#[test]
fn a_subject_with_an_empty_platform_refuses_the_attach() {
    let projector = support::projector();
    let broken = Subject {
        platform: String::new(),
        ..subject()
    };

    let refusal = projector
        .attach(&broken, &support::receipt())
        .expect_err("an empty platform");

    let paths: Vec<String> = refusal
        .violations()
        .iter()
        .map(|violation| violation.path().to_string())
        .collect();
    assert_eq!(paths, ["platform"]);
}
