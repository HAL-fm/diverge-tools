//! The six deviations from the reference, each one a test.
//!
//! A port that only reran the reference's own tests would pass while carrying all six of the
//! reference's faults, so each one is pinned here by the answer this crate gives instead. The
//! fixture is the reference's: `{1: none, 2: 1, 3: 2, 4: none}`.

use lineage_acyclic::{Chain, MaxDepth, NodeId, Refusal, Verdict, depth, would_cycle};

fn id(value: u64) -> NodeId {
    NodeId::new(value)
}

fn chain(links: &[(u64, Option<u64>)]) -> Chain {
    Chain::new(
        links
            .iter()
            .map(|(node, parent)| (id(*node), parent.map(id))),
    )
    .expect("a chain")
}

fn fixture() -> Chain {
    chain(&[(1, None), (2, Some(1)), (3, Some(2)), (4, None)])
}

// Deviation 1: a dangling parent is a refusal, not a root.
//
// The reference returned "no cycle" for a proposed parent that is not in the chain, because a row
// lookup that found nothing ended the walk and the end of a walk is a root. So a parent that does
// not exist and a parent that is a legitimate root were the same answer, and an editor would allow
// a write that pointed at nothing.

#[test]
fn a_dangling_parent_is_refused_rather_than_read_as_a_root() {
    let refused = would_cycle(&fixture(), id(4), Some(id(5)), MaxDepth::DEFAULT)
        .expect_err("a parent the chain does not hold");
    assert_eq!(refused.code(), "parent-unknown");
    assert_eq!(refused, Refusal::ParentUnknown { parent: id(5) });
    // A real root is still allowed, which is the distinction the reference could not make.
    let root = would_cycle(&fixture(), id(4), Some(id(1)), MaxDepth::DEFAULT).expect("a verdict");
    assert!(!root.is_cyclic());
}

#[test]
fn an_ancestor_that_dangles_is_refused() {
    // The proposed parent is a row; the row above it is not. The walk stops at the same place the
    // reference's did, but answers with the node it could not read rather than "a root".
    let broken = chain(&[(1, Some(9)), (2, Some(1))]);
    let refused = would_cycle(&broken, id(4), Some(id(2)), MaxDepth::DEFAULT)
        .expect_err("an ancestor the chain does not hold");
    assert_eq!(refused, Refusal::ParentUnknown { parent: id(9) });
}

#[test]
fn depth_refuses_a_dangling_ancestor() {
    let broken = chain(&[(1, Some(9)), (2, Some(1))]);
    let refused =
        depth(&broken, id(2), MaxDepth::DEFAULT).expect_err("an ancestor the chain does not hold");
    assert_eq!(refused.code(), "parent-unknown");
}

#[test]
fn depth_of_a_node_the_chain_does_not_hold_is_zero() {
    // The one place absence reads as zero, and it is a different question: a depth is asked about
    // the node itself, and a node no store has heard of has no recorded ancestors. A link check
    // asks about a *reference*, and a reference that does not resolve is refused above.
    assert_eq!(
        depth(&fixture(), id(7), MaxDepth::DEFAULT).expect("a depth"),
        0
    );
}

// Deviation 2: a cycle already in the store is one answer from both functions.
//
// The reference's link check answered "true" - a cycle - when the walk met a node it had already
// seen, even when that repeat was in the stored chain and the proposed link had nothing to do with
// it; its depth function raised a cycle instead. A caller could not tell a bad link from a bad
// store, and the two need different repairs.

#[test]
fn a_stored_cycle_is_one_answer_from_both_functions() {
    // 1's parent is 3, so 4 -> 3 -> 2 -> 1 -> 3 repeats 3. The subject is outside the loop.
    let cyclic = chain(&[(1, Some(3)), (2, Some(1)), (3, Some(2)), (4, Some(3))]);
    let from_link =
        would_cycle(&cyclic, id(9), Some(id(4)), MaxDepth::DEFAULT).expect_err("a stored cycle");
    let from_depth = depth(&cyclic, id(4), MaxDepth::DEFAULT).expect_err("a stored cycle");
    assert_eq!(from_link.code(), "node-cycle");
    assert_eq!(from_link.code(), from_depth.code());
    match (&from_link, &from_depth) {
        (Refusal::NodeCycle { node: first, .. }, Refusal::NodeCycle { node: second, .. }) => {
            assert_eq!(first, &id(3));
            assert_eq!(first, second);
        }
        other => panic!("expected one stored-cycle refusal, got {other:?}"),
    }
}

#[test]
fn a_link_onto_a_stored_cycle_is_not_reported_as_the_link_cycling() {
    // The reference answered "true" here: a cycle. It is not this link that cycles - declining the
    // link leaves the store exactly as corrupt as it was - so the answer is a refusal naming the
    // store fault, and never `Verdict::Cyclic`.
    let cyclic = chain(&[(1, Some(3)), (2, Some(1)), (3, Some(2)), (4, Some(3))]);
    let answer = would_cycle(&cyclic, id(9), Some(id(4)), MaxDepth::DEFAULT);
    assert!(!matches!(answer, Ok(Verdict::Cyclic { .. })));
    assert_eq!(answer.expect_err("a stored cycle").code(), "node-cycle");
}

// Deviation 3: the ancestor count is bounded too.
//
// The reference's depth walked until it found a root or a repeat, so a long chain was a long walk;
// only its link check stopped at the maximum.

#[test]
fn depth_is_bounded_like_the_link_check() {
    let mut rows: Vec<(NodeId, Option<NodeId>)> = vec![(id(0), None)];
    for node in 1..=1_000u64 {
        rows.push((id(node), Some(id(node - 1))));
    }
    let long = Chain::new(rows).expect("a chain");
    let refused = depth(&long, id(1_000), MaxDepth::DEFAULT).expect_err("a chain past the maximum");
    assert_eq!(
        refused,
        Refusal::TooDeep {
            visited: 65,
            limit: MaxDepth::DEFAULT
        }
    );
    // Bounded, and the same bound the link check applies: a parent at 63 is 64 nodes and answers,
    // one at 64 is 65 and does not.
    assert_eq!(
        depth(&long, id(64), MaxDepth::DEFAULT).expect("a depth"),
        64
    );
}

// Deviation 4: a long chain and a repeating chain keep separate codes.
//
// The database trigger that enforces the same rule reports a chain deeper than 64 with its cycle
// code, so its log cannot tell "shorten this" from "cut this link". This module keeps the
// reference's distinct too-deep code and its own generic cycle code, and a caller routing on the
// code gets two different actions.

#[test]
fn a_long_chain_and_a_repeating_chain_carry_different_codes() {
    let mut rows: Vec<(NodeId, Option<NodeId>)> = vec![(id(0), None)];
    for node in 1..=100u64 {
        rows.push((id(node), Some(id(node - 1))));
    }
    let long = Chain::new(rows).expect("a chain");
    let too_deep = depth(&long, id(100), MaxDepth::DEFAULT).expect_err("a long chain");
    assert_eq!(too_deep.code(), "lineage-too-deep");

    let repeating = chain(&[(1, Some(2)), (2, Some(1))]);
    let cycle = depth(&repeating, id(1), MaxDepth::DEFAULT).expect_err("a repeating chain");
    assert_eq!(cycle.code(), "node-cycle");
    assert_ne!(too_deep.code(), cycle.code());
}

// Deviation 5: the seen set starts with the node, so re-parenting through a descendant is caught.
//
// This is the reference's `1 -> 3` case generalised: it is not that the walk found a cycle, it is
// that the walk found *the node*, which is what makes the node its own ancestor.

#[test]
fn re_parenting_a_node_under_its_own_descendant_is_a_cycle() {
    // 5 is a child of 6, 6 is a child of 7. Making 7 a child of 5 closes the loop through 7.
    let descendant = chain(&[(5, Some(6)), (6, Some(7)), (7, None)]);
    let verdict =
        would_cycle(&descendant, id(7), Some(id(5)), MaxDepth::DEFAULT).expect("a verdict");
    assert_eq!(
        verdict,
        Verdict::Cyclic {
            node: id(7),
            visited: 2
        }
    );
    // Shortening the chain is not a cycle: 5 may be re-anchored under its grandparent 7.
    assert!(
        !would_cycle(&descendant, id(5), Some(id(7)), MaxDepth::DEFAULT)
            .expect("a verdict")
            .is_cyclic()
    );
}

// Deviation 6: generic vocabulary.
//
// The reference names reviews and reports a review-shaped cycle reason; this crate names nodes,
// parents and chains, and its cycle code is `node-cycle`. The rename is not a test so much as the
// thing every test above is written in.

#[test]
fn the_cycle_code_carries_no_domain_noun() {
    let repeating = chain(&[(1, Some(2)), (2, Some(1))]);
    let refusal = depth(&repeating, id(1), MaxDepth::DEFAULT).expect_err("a repeating chain");
    assert_eq!(refusal.code(), "node-cycle");
}
