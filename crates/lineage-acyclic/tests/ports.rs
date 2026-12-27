//! The seven tests from the reference module `tests/test_lineage.py`, ported one for one.
//!
//! The reference's domain noun is a review; this crate's is a node, and the reference's
//! `review-cycle` reason became `node-cycle`. The tests are otherwise the same questions asked of
//! the same fixture: `1` is a root, `2` is a child of `1`, `3` is a child of `2`, and `4` is a root
//! of its own.
//!
//! The reference's module names its tests in its own vocabulary, so each test below cites the
//! module it came from and the behaviour it covers rather than the reference's identifier.

use lineage_acyclic::{Chain, MaxDepth, NodeId, depth, would_cycle};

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

/// The fixture the reference's module builds: `{1: none, 2: 1, 3: 2, 4: none}`.
fn fixture() -> Chain {
    chain(&[(1, None), (2, Some(1)), (3, Some(2)), (4, None)])
}

// ported: tests/test_lineage.py (a node with no parent has depth zero)
#[test]
fn a_root_is_depth_zero() {
    assert_eq!(
        depth(&fixture(), id(1), MaxDepth::DEFAULT).expect("a depth"),
        0
    );
}

// ported: tests/test_lineage.py (a child of a child counts two ancestors)
#[test]
fn a_child_of_a_child_counts_two() {
    assert_eq!(
        depth(&fixture(), id(3), MaxDepth::DEFAULT).expect("a depth"),
        2
    );
}

// ported: tests/test_lineage.py (a node proposed as its own parent is refused)
#[test]
fn a_node_proposed_as_its_own_parent_is_a_cycle() {
    let verdict =
        would_cycle(&fixture(), id(1), Some(id(1)), MaxDepth::DEFAULT).expect("a verdict");
    assert!(verdict.is_cyclic());
    // One node was visited: the parent the caller proposed, which is the node itself.
    assert_eq!(verdict.visited(), 1);
}

// ported: tests/test_lineage.py (a node attached under its own grandchild is refused)
#[test]
fn an_indirect_cycle_is_a_cycle() {
    // 1 under 3 would make 1 a child of its own grandchild.
    let verdict =
        would_cycle(&fixture(), id(1), Some(id(3)), MaxDepth::DEFAULT).expect("a verdict");
    assert!(verdict.is_cyclic());
    // The walk climbed 3 then 2, and met 1: two nodes visited before the cycle closed.
    assert_eq!(verdict.visited(), 2);
    assert_eq!(verdict.node(), Some(id(1)));
}

// ported: tests/test_lineage.py (a sibling link is not a cycle)
#[test]
fn a_sibling_is_not_a_cycle() {
    let verdict =
        would_cycle(&fixture(), id(4), Some(id(3)), MaxDepth::DEFAULT).expect("a verdict");
    assert!(!verdict.is_cyclic());
    // 3, 2, 1: attaching 4 under 3 lands it three levels down.
    assert_eq!(verdict.visited(), 3);
}

// ported: tests/test_lineage.py (no proposed parent is never a cycle)
#[test]
fn no_parent_is_never_a_cycle() {
    let verdict = would_cycle(&fixture(), id(1), None, MaxDepth::DEFAULT).expect("a verdict");
    assert!(!verdict.is_cyclic());
    assert_eq!(verdict.visited(), 0);
}

// ported: tests/test_lineage.py (a chain past the maximum is refused as too deep)
#[test]
fn a_runaway_chain_is_refused() {
    // `{i: i - 1}` for 0..80, and a subject that is not in the chain at all: the walk starts at
    // the proposed parent and counts its way up, so the subject does not have to be a row.
    let mut rows: Vec<(u64, Option<u64>)> = (1..80u64).map(|node| (node, Some(node - 1))).collect();
    rows.push((0, None));
    let runaway = chain(&rows);
    let refused = would_cycle(&runaway, id(99), Some(id(79)), MaxDepth::DEFAULT)
        .expect_err("a chain past the maximum");
    assert_eq!(refused.code(), "lineage-too-deep");
}
