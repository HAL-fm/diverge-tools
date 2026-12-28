//! The outcome ladder: what the caller reports, and what it structurally cannot report.
//!
//! The reference answers the sender before it knows whether the message was written: the success
//! path and the failure path both carry `{"action": "accept"}` (`shim.py`, lines 73-77), and the
//! only difference is the status and an `error` field. Measured: a delivery that fails still
//! answers `action: accept`.
//!
//! Here the type decides. A [`Plan`] is not an outcome; [`Staged`] is the state where the file
//! exists and nobody can see it; [`Outcome::Accepted`] is reachable only through
//! [`Staged::renamed`]. A caller cannot skip a step because there is no method that returns an
//! acceptance from anywhere else.

mod support;

use ingress_spool::{Failure, Outcome, plan};
use support::{LIMIT, parts, payload};

/// The happy path, in the two steps the caller takes.
#[test]
fn an_accepted_outcome_names_the_destination() {
    let message = payload(&[("Subject", "Hello")], "Body line\n");
    let planned = plan(
        &message,
        parts(1_800_000_000, 123_456, 4242, "mail.example"),
        LIMIT,
        &[],
    )
    .expect("a free name");
    let destination = planned.destination_name();
    let bytes = planned.byte_len();
    let staged = planned.staged();
    assert_eq!(staged.destination_name(), destination);
    let outcome = staged.renamed();
    assert!(outcome.is_accepted());
    assert_eq!(outcome.code(), "accepted");
    assert_eq!(
        outcome,
        Outcome::Accepted {
            name: destination,
            bytes,
        }
    );
    assert!(outcome.failure().is_none());
}

/// The staging step is not an outcome: it says the file exists under a name no watcher reads.
#[test]
fn a_staged_message_is_not_accepted_yet() {
    let message = payload(&[("Subject", "Hello")], "B");
    let planned = plan(
        &message,
        parts(1_800_000_000, 123_456, 4242, "mail.example"),
        LIMIT,
        &[],
    )
    .expect("a free name");
    let staging = planned.staging_name();
    let staged = planned.staged();
    assert_eq!(staged.staging_name(), staging);
    assert_eq!(staged.byte_len(), message.byte_len());
}

/// A write that fails is a failure, and it never becomes an acceptance.
#[test]
fn a_write_failure_is_a_failure() {
    let message = payload(&[("Subject", "Hello")], "B");
    let planned = plan(
        &message,
        parts(1_800_000_000, 123_456, 4242, "mail.example"),
        LIMIT,
        &[],
    )
    .expect("a free name");
    let outcome = planned.write_failed("no space left on device");
    assert!(!outcome.is_accepted());
    assert_eq!(outcome.code(), "write_failed");
    match outcome.failure() {
        Some(Failure::Write { detail }) => assert_eq!(detail, "no space left on device"),
        other => panic!("expected a write failure, got {other:?}"),
    }
}

/// A rename that fails leaves the staging file behind, so the failure carries its name: the caller
/// owns the cleanup, and the name is what it will collide with next time.
#[test]
fn a_rename_failure_carries_the_staging_name() {
    let message = payload(&[("Subject", "Hello")], "B");
    let planned = plan(
        &message,
        parts(1_800_000_000, 123_456, 4242, "mail.example"),
        LIMIT,
        &[],
    )
    .expect("a free name");
    let staging = planned.staging_name();
    let outcome = planned.staged().rename_failed("cross-device link");
    assert!(!outcome.is_accepted());
    assert_eq!(outcome.code(), "rename_failed");
    match outcome.failure() {
        Some(Failure::Rename {
            detail,
            staging: named,
        }) => {
            assert_eq!(detail, "cross-device link");
            assert_eq!(named, &staging);
        }
        other => panic!("expected a rename failure, got {other:?}"),
    }
}

/// A refusal is reported through the crate, with the refusal's own code, and it is never an
/// acceptance.
#[test]
fn a_refusal_is_reported_with_its_code() {
    let message = payload(&[("Subject", "Hello")], "Body");
    match plan(
        &message,
        parts(1_800_000_000, 123_456, 4242, "mail.example"),
        1,
        &[],
    ) {
        Ok(_) => panic!("a one-byte limit accepted a message"),
        Err(refusal) => {
            let code = refusal.code();
            let outcome = Outcome::refused(refusal);
            assert!(!outcome.is_accepted());
            assert_eq!(outcome.code(), code);
            assert_eq!(outcome.code(), "payload_too_large");
        }
    }
}

/// The failure codes are stable strings a caller can map onto its own protocol; the status code
/// itself is the caller's business and never appears here.
#[test]
fn the_codes_are_stable_and_the_protocol_is_not_here() {
    let message = payload(&[("Subject", "Hello")], "B");
    for expected in ["write_failed", "rename_failed"] {
        let planned = plan(
            &message,
            parts(1_800_000_000, 123_456, 4242, "mail.example"),
            LIMIT,
            &[],
        )
        .expect("a free name");
        let outcome = if expected == "write_failed" {
            planned.write_failed("x")
        } else {
            planned.staged().rename_failed("x")
        };
        assert_eq!(outcome.code(), expected);
    }
}

/// An outcome reads as a sentence, so a caller can log it without matching on it.
#[test]
fn an_outcome_reads_as_a_sentence() {
    let message = payload(&[("Subject", "Hello")], "B");
    let planned = plan(
        &message,
        parts(1_800_000_000, 123_456, 4242, "mail.example"),
        LIMIT,
        &[],
    )
    .expect("a free name");
    let accepted = planned.staged().renamed();
    let sentence = accepted.to_string();
    assert!(sentence.starts_with("accepted as 1800000000.M4242P123456.mail.example"));
    let failed = Outcome::refused(ingress_spool::Refusal::InstantOutOfRange);
    assert!(failed.to_string().starts_with("refused: "));
}
