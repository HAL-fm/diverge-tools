//! The property this crate exists for: a caller-supplied derived attribute cannot reach the output
//! unless the verified principal backs it.
//!
//! The attack is one line in a claim - `derived: {role: admin}` - written by a caller that would
//! like `role` to say `admin`. The claim is not a lie the crate can check; it is a statement the
//! crate has no reason to believe. So the crate does not believe it: a derived assertion is admitted
//! only against the principal's own answer, and the value admitted is the principal's copy.
//!
//! The two tests that prove the property are
//! [`a_caller_supplied_derived_attribute_the_principal_does_not_back_is_absent`] and
//! [`the_same_attribute_backed_by_the_verified_principal_does_appear`]: the same claim, the same
//! whitelist, the same precedence, and the only difference is whether the principal holds the
//! attribute.
//!
//! These are tests for a new crate, not a port: there is no reference implementation to cite.

mod support;

use claim_projection::{Basis, Refusal, Value};
use support::*;

#[test]
fn a_caller_supplied_derived_attribute_the_principal_does_not_back_is_absent() {
    // The attack, in one claim: the caller derives `role: admin`. The principal verifies, and holds
    // something else entirely.
    let projector = projector(&[("identity", &["role"])], &["agent"]);
    let claims = vec![claim("agent", "identity", vec![derived("role", "admin")])];
    let principal = Principal::holding(vec![held("identity", "team", "core")]);

    let projection = projector
        .project(&subject(), &principal, &claims)
        .expect("the identity verified, so there is a projection to look at");

    // `role` is whitelisted, and it is still not there.
    assert_eq!(
        projected(&projection, "identity", "role"),
        None,
        "a derived attribute the principal does not back has no entry"
    );
    assert!(projection.is_empty(), "nothing else was claimed either");
    assert!(
        projection
            .attributes()
            .iter()
            .all(|entry| entry.value() != &Value::text("admin")),
        "the refused value is nowhere in the output"
    );
    // What was asked for is visible; what was asked for is not.
    assert_eq!(
        projection.stripped(),
        &[qualifier("identity", "role")][..],
        "the qualifier is recorded as stripped, and no value of it is kept"
    );
}

#[test]
fn the_same_attribute_backed_by_the_verified_principal_does_appear() {
    // The same claim, the same declarations, and the principal now holds `role: admin`.
    let projector = projector(&[("identity", &["role"])], &["agent"]);
    let claims = vec![claim("agent", "identity", vec![derived("role", "admin")])];
    let principal = Principal::holding(vec![held("identity", "role", "admin")]);

    let projection = projector
        .project(&subject(), &principal, &claims)
        .expect("the principal backs the derivation");

    let entry = projection
        .get(&group("identity"), &attribute("role"))
        .expect("the backed attribute is projected");
    assert_eq!(entry.value(), &Value::text("admin"));
    assert_eq!(
        entry.basis(),
        Basis::Backed,
        "the entry says the value came from the principal's answer"
    );
    assert!(
        projection.stripped().is_empty(),
        "nothing was refused, so nothing is reported as stripped"
    );
}

#[test]
fn a_held_name_at_another_value_does_not_back_the_derivation() {
    // The extra step the attack takes when the name alone is checked: the principal holds `role`,
    // and the caller derives a different value for it. A name-only match would let the caller put any
    // value it liked under a name that is real.
    let projector = projector(&[("identity", &["role"])], &["agent"]);
    let claims = vec![claim("agent", "identity", vec![derived("role", "admin")])];
    let principal = Principal::holding(vec![held("identity", "role", "user")]);

    let projection = projector
        .project(&subject(), &principal, &claims)
        .expect("a projection");

    assert_eq!(
        projected(&projection, "identity", "role"),
        None,
        "the principal holds the name at another value, so it backs nothing here"
    );
    assert_eq!(projection.stripped(), &[qualifier("identity", "role")][..]);
}

#[test]
fn a_derived_attribute_in_another_group_is_not_backed_by_a_lookalike() {
    // The qualifier is the whole name, both halves: `identity/role` and `assignment/role` are two
    // attributes, and holding one says nothing about the other.
    let projector = projector(
        &[("identity", &["role"]), ("assignment", &["role"])],
        &["agent"],
    );
    let claims = vec![claim("agent", "assignment", vec![derived("role", "admin")])];
    let principal = Principal::holding(vec![held("identity", "role", "admin")]);

    let projection = projector
        .project(&subject(), &principal, &claims)
        .expect("a projection");

    assert_eq!(projected(&projection, "assignment", "role"), None);
    assert_eq!(
        projected(&projection, "identity", "role"),
        None,
        "the principal's own attribute is not projected either: no claim asked for it"
    );
}

#[test]
fn an_asserted_attribute_needs_no_backing_and_says_so() {
    // The boundary, stated: an assertion is the claim's own evidence and the principal is not
    // consulted about it. An entry whose basis is `Asserted` is exactly that, and a reader of a
    // projection can tell it apart from a backed derivation.
    let projector = projector(&[("identity", &["role"])], &["directory"]);
    let claims = vec![claim(
        "directory",
        "identity",
        vec![asserted("role", "admin")],
    )];

    let projection = projector
        .project(&subject(), &Principal::holding_nothing(), &claims)
        .expect("a projection");

    let entry = projection
        .get(&group("identity"), &attribute("role"))
        .expect("an asserted attribute is projected without the principal");
    assert_eq!(entry.value(), &Value::text("admin"));
    assert_eq!(entry.basis(), Basis::Asserted);
}

#[test]
fn a_backed_derivation_does_not_outrank_a_stronger_assertion() {
    // Backing is permission to be a candidate, not a promotion. Once a derived attribute is admitted
    // it competes on rank like any other, so a derivation cannot displace the source the precedence
    // put above it.
    let projector = projector(&[("identity", &["role"])], &["directory", "agent"]);
    let claims = vec![
        claim("directory", "identity", vec![asserted("role", "user")]),
        claim("agent", "identity", vec![derived("role", "admin")]),
    ];
    let principal = Principal::holding(vec![held("identity", "role", "admin")]);

    let projection = projector
        .project(&subject(), &principal, &claims)
        .expect("both candidates are admissible");

    let entry = projection
        .get(&group("identity"), &attribute("role"))
        .expect("the attribute is projected");
    assert_eq!(entry.value(), &Value::text("user"));
    assert_eq!(entry.source().as_str(), "directory");
    assert_eq!(entry.basis(), Basis::Asserted);
}

#[test]
fn a_derived_attribute_outside_the_whitelist_is_not_reached_at_all() {
    // A derived attribute the whitelist does not declare is not in the output and is not in the
    // stripped list either: the whitelist is the iterable, so it was never looked at. `stripped`
    // means "asked for, whitelisted, and refused", which is a different sentence.
    let projector = projector(&[("identity", &["role"])], &["agent"]);
    let claims = vec![claim(
        "agent",
        "identity",
        vec![derived("team", "core"), derived("role", "admin")],
    )];
    let principal = Principal::holding(vec![held("identity", "role", "admin")]);

    let projection = projector
        .project(&subject(), &principal, &claims)
        .expect("a projection");

    assert_eq!(projected(&projection, "identity", "team"), None);
    assert!(
        projection.stripped().is_empty(),
        "an undeclared name is never reached, so nothing is reported about it"
    );
    assert_eq!(
        projected(&projection, "identity", "role").and_then(Value::as_text),
        Some("admin"),
        "the backed, declared attribute is still projected"
    );
}

#[test]
fn a_principal_that_cannot_be_verified_refuses_rather_than_projecting_an_empty_backing() {
    // A failed verification is not "this identity holds nothing". If the crate cannot be told who the
    // subject is, it cannot produce a projection about them, and an empty output would be a
    // sentence about the wrong thing.
    let projector = projector(&[("identity", &["role", "team"])], &["directory"]);
    let claims = vec![claim(
        "directory",
        "identity",
        vec![asserted("role", "admin"), derived("team", "core")],
    )];

    let refusal = projector
        .project(&subject(), &Unverifiable, &claims)
        .expect_err("an unverified identity cannot be projected");

    assert_eq!(refusal.code(), "attestation_failed");
    let text = refusal.to_string();
    assert!(
        text.contains("the directory is unreachable"),
        "the refusal carries the seam's own words: {text}"
    );
    assert!(
        text.contains("no output"),
        "the refusal says there is no output rather than an empty one: {text}"
    );
    match &refusal {
        Refusal::AttestationFailed { problem } => {
            assert_eq!(problem.message(), "the directory is unreachable");
        }
        other => panic!("expected an attestation failure, got {other}"),
    }
}

#[test]
fn a_principal_that_states_two_values_for_one_attribute_is_refused() {
    // The principal gets to say what it holds, but not two things at once: there is no value for it
    // to back, and choosing between them would be this crate inventing an answer.
    let projector = projector(&[("identity", &["role"])], &["agent"]);
    let claims = vec![claim("agent", "identity", vec![derived("role", "admin")])];
    let principal = Principal::holding(vec![
        held("identity", "role", "admin"),
        held("identity", "role", "user"),
    ]);

    let refusal = projector
        .project(&subject(), &principal, &claims)
        .expect_err("a principal that contradicts itself backs nothing");

    assert_eq!(refusal.code(), "contradictory_attestation");
    match &refusal {
        Refusal::ContradictoryAttestation { qualifier } => {
            assert_eq!(qualifier.to_string(), "identity/role");
        }
        other => panic!("expected a contradictory attestation, got {other}"),
    }
}

#[test]
fn a_principal_repeating_one_value_is_not_a_contradiction() {
    let projector = projector(&[("identity", &["role"])], &["agent"]);
    let claims = vec![claim("agent", "identity", vec![derived("role", "admin")])];
    let principal = Principal::holding(vec![
        held("identity", "role", "admin"),
        held("identity", "role", "admin"),
    ]);

    let projection = projector
        .project(&subject(), &principal, &claims)
        .expect("one value stated twice is one value");

    assert_eq!(
        projected(&projection, "identity", "role").and_then(Value::as_text),
        Some("admin")
    );
}

#[test]
fn a_stripped_attribute_is_stripped_for_every_source_that_asked_for_it() {
    // Stripping is a property of the value, not of the claim: both sources derive the same unbacked
    // value, so neither contributes a candidate, and the qualifier appears once in the report.
    let projector = projector(&[("identity", &["role"])], &["directory", "agent"]);
    let claims = vec![
        claim("directory", "identity", vec![derived("role", "admin")]),
        claim("agent", "identity", vec![derived("role", "admin")]),
    ];
    let principal = Principal::holding(vec![held("identity", "team", "core")]);

    let projection = projector
        .project(&subject(), &principal, &claims)
        .expect("a projection");

    assert!(projection.is_empty());
    assert_eq!(
        projection.stripped(),
        &[qualifier("identity", "role")][..],
        "the qualifier is named once, however many claims asked for it"
    );
}
