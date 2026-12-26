//! The merge: a declared order over sources, a total one, and no answer that depends on how the
//! claims arrived.
//!
//! The table these tests walk:
//!
//! | the claims | the output |
//! |---|---|
//! | two sources, two values, both ranked | the value of the stronger source |
//! | one source, two values | refused: `conflicting_values` |
//! | one source, one value twice | that value, once |
//! | a source the precedence does not rank | refused: `unranked_source` |
//! | the same claims in another order | the same projection, or the same refusal |
//!
//! These are tests for a new crate, not a port: there is no reference implementation to cite.

mod support;

use claim_projection::{Projection, Refusal, Value};
use support::*;

#[test]
fn the_stronger_source_wins_when_two_sources_disagree() {
    let projector = projector(&[("identity", &["role"])], &["directory", "agent"]);
    let claims = vec![
        claim("agent", "identity", vec![asserted("role", "operator")]),
        claim("directory", "identity", vec![asserted("role", "admin")]),
    ];

    let projection = projector
        .project(&subject(), &Principal::holding_nothing(), &claims)
        .expect("both sources are ranked");

    assert_eq!(
        projected(&projection, "identity", "role").and_then(Value::as_text),
        Some("admin"),
        "the directory is ranked first, and the agent arrived first; rank decides"
    );
}

#[test]
fn the_winning_source_and_its_rank_are_reported() {
    let projector = projector(
        &[("identity", &["role"])],
        &["directory", "agent", "ledger"],
    );
    let claims = vec![
        claim("agent", "identity", vec![asserted("role", "operator")]),
        claim("ledger", "identity", vec![asserted("role", "guest")]),
        claim("directory", "identity", vec![asserted("role", "admin")]),
    ];

    let projection = projector
        .project(&subject(), &Principal::holding_nothing(), &claims)
        .expect("every source is ranked");

    let entry = projection
        .get(&group("identity"), &attribute("role"))
        .expect("the attribute is projected");
    assert_eq!(entry.source().as_str(), "directory");
    assert_eq!(entry.precedence_rank(), 0);
}

#[test]
fn every_arrival_order_produces_the_same_projection() {
    // The property the crate promises: the merge is over ranks, never over the sequence the claims
    // were handed in.
    let projector = projector(
        &[("identity", &["role", "team"])],
        &["directory", "agent", "ledger"],
    );
    let directory = claim(
        "directory",
        "identity",
        vec![asserted("role", "admin"), asserted("team", "core")],
    );
    let agent = claim(
        "agent",
        "identity",
        vec![asserted("role", "operator"), asserted("team", "edge")],
    );
    let ledger = claim("ledger", "identity", vec![asserted("role", "guest")]);

    let orderings = [
        vec![directory.clone(), agent.clone(), ledger.clone()],
        vec![ledger.clone(), directory.clone(), agent.clone()],
        vec![agent.clone(), ledger.clone(), directory.clone()],
    ];
    let principal = Principal::holding_nothing();
    let projections: Vec<Projection> = orderings
        .iter()
        .map(|claims| {
            projector
                .project(&subject(), &principal, claims)
                .expect("a projection")
        })
        .collect();

    for (index, projection) in projections.iter().enumerate().skip(1) {
        assert_eq!(
            projection, &projections[0],
            "arrival order {index} produced a different projection from arrival order 0"
        );
    }
    assert_eq!(
        projected(&projections[0], "identity", "team").and_then(Value::as_text),
        Some("core")
    );
}

#[test]
fn a_source_the_precedence_does_not_rank_refuses_the_whole_projection() {
    let projector = projector(&[("identity", &["role"])], &["directory"]);
    let claims = vec![
        claim("directory", "identity", vec![asserted("role", "admin")]),
        claim("agent", "identity", vec![asserted("team", "edge")]),
    ];

    let refusal = projector
        .project(&subject(), &Principal::holding_nothing(), &claims)
        .expect_err("an unranked source makes the precedence not total");

    assert_eq!(refusal.code(), "unranked_source");
    match &refusal {
        Refusal::UnrankedSource { source } => assert_eq!(source, "agent"),
        other => panic!("expected an unranked source, got {other}"),
    }
    assert!(
        refusal.to_string().contains("not total"),
        "the refusal says why an unranked source is fatal: {refusal}"
    );
}

#[test]
fn an_unranked_source_is_named_the_same_way_whatever_order_the_claims_arrive_in() {
    // Two unranked sources, and the refusal names the first in sorted order, so the answer to "why
    // was this refused" does not depend on which claim was read first.
    let projector = projector(&[("identity", &["role"])], &["directory"]);
    let first = claim("zulu", "identity", vec![asserted("role", "admin")]);
    let second = claim("alpha", "identity", vec![asserted("role", "guest")]);

    let one = projector
        .project(
            &subject(),
            &Principal::holding_nothing(),
            &[first.clone(), second.clone()],
        )
        .expect_err("both sources are unranked");
    let other = projector
        .project(&subject(), &Principal::holding_nothing(), &[second, first])
        .expect_err("both sources are unranked");

    assert_eq!(one, other);
    match &one {
        Refusal::UnrankedSource { source } => assert_eq!(source, "alpha"),
        other => panic!("expected an unranked source, got {other}"),
    }
}

#[test]
fn one_source_stating_two_values_for_one_attribute_is_refused() {
    // Precedence ranks sources, not a source against itself. A source that has not decided what its
    // answer is has not given one, and insertion order is not a tie rule.
    let projector = projector(&[("identity", &["role"])], &["agent"]);
    let claims = vec![
        claim("agent", "identity", vec![asserted("role", "operator")]),
        claim("agent", "identity", vec![asserted("role", "admin")]),
    ];

    let refusal = projector
        .project(&subject(), &Principal::holding_nothing(), &claims)
        .expect_err("one source holding two values is a conflict, not a tie");

    assert_eq!(refusal.code(), "conflicting_values");
    match &refusal {
        Refusal::ConflictingValues { qualifier, source } => {
            assert_eq!(qualifier.to_string(), "identity/role");
            assert_eq!(source, "agent");
        }
        other => panic!("expected a conflicting value, got {other}"),
    }
}

#[test]
fn one_claim_naming_an_attribute_twice_at_two_values_is_refused() {
    // The same rule one level down: a single claim is a single source, and it cannot contradict
    // itself inside one document either.
    let projector = projector(&[("identity", &["role"])], &["agent"]);
    let claims = vec![claim(
        "agent",
        "identity",
        vec![asserted("role", "operator"), asserted("role", "admin")],
    )];

    let refusal = projector
        .project(&subject(), &Principal::holding_nothing(), &claims)
        .expect_err("one claim stating two values is a conflict");

    assert_eq!(refusal.code(), "conflicting_values");
}

#[test]
fn one_source_repeating_one_value_is_one_candidate() {
    let projector = projector(&[("identity", &["role"])], &["agent"]);
    let claims = vec![
        claim("agent", "identity", vec![asserted("role", "admin")]),
        claim("agent", "identity", vec![asserted("role", "admin")]),
    ];

    let projection = projector
        .project(&subject(), &Principal::holding_nothing(), &claims)
        .expect("agreement is not a conflict");

    assert_eq!(projection.len(), 1);
    assert_eq!(
        projected(&projection, "identity", "role").and_then(Value::as_text),
        Some("admin")
    );
}

#[test]
fn two_sources_at_the_same_value_are_decided_by_rank_and_the_winner_is_named() {
    // The values agree, so nothing visible would change - but the projection still says which source
    // it took the value from, and that source is the stronger one.
    let projector = projector(&[("identity", &["role"])], &["directory", "agent"]);
    let claims = vec![
        claim("agent", "identity", vec![asserted("role", "admin")]),
        claim("directory", "identity", vec![asserted("role", "admin")]),
    ];

    let projection = projector
        .project(&subject(), &Principal::holding_nothing(), &claims)
        .expect("a projection");

    let entry = projection
        .get(&group("identity"), &attribute("role"))
        .expect("the attribute is projected");
    assert_eq!(entry.source().as_str(), "directory");
    assert_eq!(projection.len(), 1);
}

#[test]
fn a_conflict_is_refused_the_same_way_whatever_order_the_claims_arrive_in() {
    let projector = projector(&[("identity", &["role"])], &["agent"]);
    let one = claim("agent", "identity", vec![asserted("role", "operator")]);
    let other = claim("agent", "identity", vec![asserted("role", "admin")]);
    let principal = Principal::holding_nothing();

    let forwards = projector
        .project(&subject(), &principal, &[one.clone(), other.clone()])
        .expect_err("a conflict");
    let backwards = projector
        .project(&subject(), &principal, &[other, one])
        .expect_err("a conflict");

    assert_eq!(forwards, backwards);
    assert_eq!(forwards.code(), "conflicting_values");
}
