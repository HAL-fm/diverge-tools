//! The write plan: what it names, what it carries, and what it refuses to exist without.

mod support;

use ingress_spool::{Instant, NameParts, plan};
use support::{LIMIT, existing, parts, parts_with, payload};

/// The plan carries the serialised bytes, and they are the rendered text.
#[test]
fn the_plan_carries_the_serialised_bytes() {
    let message = payload(
        &[("Subject", "Hello"), ("From", "a@example")],
        "Body line\n",
    );
    let named = parts(1_800_000_000, 123_456, 4242, "mail.example");
    let planned = plan(&message, named, LIMIT, &[]).expect("a free name");
    assert_eq!(planned.bytes(), message.render().as_bytes());
    assert_eq!(planned.byte_len(), message.render().len());
    assert_eq!(planned.byte_len(), message.byte_len());
}

/// The plan names a staging file and a destination file, and never the same one twice.
#[test]
fn the_plan_names_two_different_files() {
    let message = payload(&[("Subject", "Hello")], "B");
    let named = parts_with(1_800_000_000, 123_456, 4242, "mail.example", Some("0001"));
    let planned = plan(&message, named, LIMIT, &[]).expect("a free name");
    assert_eq!(
        planned.destination_name(),
        "1800000000.M4242P123456S0001.mail.example"
    );
    assert_eq!(
        planned.staging_name(),
        "1800000000.M4242P123456S0001.mail.example.partial"
    );
    assert_ne!(planned.staging_name(), planned.destination_name());
    assert_eq!(planned.parts().host(), "mail.example");
}

/// The same payload and the same name parts give byte-identical output and the same plan twice.
#[test]
fn the_plan_is_deterministic() {
    let message = payload(&[("Subject", "Hello")], "a\nb\r\nc");
    let first = plan(
        &message,
        parts(1_800_000_000, 123_456, 4242, "mail.example"),
        LIMIT,
        &[],
    )
    .expect("a free name");
    let second = plan(
        &message,
        parts(1_800_000_000, 123_456, 4242, "mail.example"),
        LIMIT,
        &[],
    )
    .expect("a free name");
    assert_eq!(first, second);
    assert_eq!(first.bytes(), second.bytes());
    assert_eq!(first.destination_name(), second.destination_name());
    assert_eq!(first.staging_name(), second.staging_name());
}

/// A refusal is a `Result`, so there is no plan to write from: nothing to carry out, nothing to
/// clean up.
#[test]
fn a_refused_payload_yields_no_plan() {
    let message = payload(&[("Subject", "Hello")], "Body");
    let named = parts(1_800_000_000, 123_456, 4242, "mail.example");
    match plan(&message, named, 0, &[]) {
        Ok(planned) => panic!("an empty limit accepted {} bytes", planned.byte_len()),
        Err(refusal) => assert_eq!(refusal.code(), "payload_too_large"),
    }
}

/// A refused name yields no plan at all: the refusal happens while the parts are being built, so
/// there is nothing to pass to `plan` and nothing a caller could write.
#[test]
fn a_refused_name_yields_no_plan() {
    let refused = [
        ("a/b", None, "separator_in_name"),
        ("mail.example", Some("a.b"), "delimiter_in_name"),
        ("", None, "empty_name_part"),
    ];
    for (host, suffix, code) in refused {
        let built = NameParts::new(
            Instant::at(1_800_000_000, 123_456).expect("an instant"),
            4242,
            host,
            suffix,
        );
        match built {
            Ok(parts) => {
                panic!("a name was built from host {host:?} and suffix {suffix:?}: {parts:?}")
            }
            Err(refusal) => assert_eq!(refusal.code(), code, "host {host:?}"),
        }
    }
}

/// The destination name is checked against the names the caller found.
#[test]
fn an_occupied_destination_name_is_refused() {
    let message = payload(&[("Subject", "Hello")], "B");
    let named = parts(1_800_000_000, 123_456, 4242, "mail.example");
    let destination = named.render();
    let present = existing(&[destination.as_str()]);
    let refusal = plan(&message, named, LIMIT, &present).expect_err("the name is taken");
    assert_eq!(refusal.code(), "name_collision");
}

/// So is the staging name, because a leftover staging file is a name that is already there.
#[test]
fn an_occupied_staging_name_is_refused() {
    let message = payload(&[("Subject", "Hello")], "B");
    let named = parts(1_800_000_000, 123_456, 4242, "mail.example");
    let staging = named.staging();
    let present = existing(&[staging.as_str()]);
    let refusal = plan(&message, named, LIMIT, &present).expect_err("the staging name is taken");
    assert_eq!(refusal.code(), "name_collision");
    assert!(refusal.to_string().contains(".partial"));
}

/// A name in the directory that is not the one the plan would use changes nothing.
#[test]
fn an_unrelated_name_does_not_block() {
    let message = payload(&[("Subject", "Hello")], "B");
    let named = parts(1_800_000_000, 123_456, 4242, "mail.example");
    let present = existing(&[
        "1800000000.M1P1.other.example",
        "1799999999.M4242P123456.mail.example",
        "1800000000.M4242P123456.mail.example.partial.bak",
    ]);
    assert!(plan(&message, named, LIMIT, &present).is_ok());
}

/// The limit is bytes, not characters: a body of two-byte characters is measured at its real cost.
#[test]
fn the_limit_counts_bytes_not_characters() {
    let message = payload(&[("Subject", "Hello")], "\u{e9}\u{e9}");
    let characters = message.render().chars().count();
    let bytes = message.byte_len();
    assert!(bytes > characters, "the fixture is not multi-byte");
    let named = parts(1_800_000_000, 123_456, 4242, "mail.example");
    let refusal = plan(&message, named, characters, &[])
        .expect_err("the character count is below the byte count");
    assert_eq!(refusal.code(), "payload_too_large");
}

/// The size check runs before the name check, so an oversized body is refused without a name being
/// consulted: the first failure is the one reported.
#[test]
fn the_size_check_runs_first() {
    let message = payload(&[("Subject", "Hello")], "Body");
    let named = parts(1_800_000_000, 123_456, 4242, "mail.example");
    let present = existing(&[named.render().as_str()]);
    let refusal = plan(&message, named, 1, &present).expect_err("two reasons to refuse");
    assert_eq!(refusal.code(), "payload_too_large");
}
