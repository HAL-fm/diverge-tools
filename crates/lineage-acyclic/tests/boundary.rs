//! Where the limit falls, and what it costs to find out.
//!
//! The reference's numbers pin the boundary: with the chain `{i: i - 1}`, a proposed parent at 62 or
//! 63 is allowed (63 or 64 nodes visited) and one at 64 or 65 is refused (65 or 66 visited). So a
//! link that would visit exactly 64 nodes is allowed and one that would visit 65 is refused, and the
//! depth function applies the same edge to the ancestor count - 64 ancestors answer, 65 refuse.
//!
//! The last two tests are about work rather than answers. A walk that stopped only when the chain
//! ran out would answer the same thing, but it would do a store's worth of work to get there; these
//! tests assert the number of nodes visited, which is a count and not a timer, so they mean the same
//! thing on a loaded host as on an idle one and the same thing under emulation.

use lineage_acyclic::{Chain, MaxDepth, NodeId, Refusal, depth, would_cycle};

fn id(value: u64) -> NodeId {
    NodeId::new(value)
}

/// The chain `{0: none, 1: 0, 2: 1, ...}` up to and including `top`.
fn ascending(top: u64) -> Chain {
    let mut rows: Vec<(NodeId, Option<NodeId>)> = vec![(id(0), None)];
    for node in 1..=top {
        rows.push((id(node), Some(id(node - 1))));
    }
    Chain::new(rows).expect("a chain")
}

#[test]
fn a_link_that_visits_sixty_four_nodes_is_allowed() {
    let chain = ascending(200);
    // A parent at 62 is 63 nodes: 62 down to 0.
    let at_62 = would_cycle(&chain, id(9_000), Some(id(62)), MaxDepth::DEFAULT).expect("a verdict");
    assert!(!at_62.is_cyclic());
    assert_eq!(at_62.visited(), 63);
    // A parent at 63 is 64 nodes, which is the whole allowance.
    let at_63 = would_cycle(&chain, id(9_000), Some(id(63)), MaxDepth::DEFAULT).expect("a verdict");
    assert!(!at_63.is_cyclic());
    assert_eq!(at_63.visited(), 64);
}

#[test]
fn a_link_that_would_visit_sixty_five_nodes_is_refused() {
    let chain = ascending(200);
    assert_eq!(
        would_cycle(&chain, id(9_000), Some(id(64)), MaxDepth::DEFAULT)
            .expect_err("past the maximum"),
        Refusal::TooDeep {
            visited: 65,
            limit: MaxDepth::DEFAULT
        }
    );
    // The count stops at the first node past the limit rather than measuring the whole chain:
    // that is the bound, and it is why a two-node overshoot and a two-million-node one cost the
    // same. A parent at 65 would have been 66 nodes; the walk says 65 and returns.
    assert_eq!(
        would_cycle(&chain, id(9_000), Some(id(65)), MaxDepth::DEFAULT)
            .expect_err("past the maximum"),
        Refusal::TooDeep {
            visited: 65,
            limit: MaxDepth::DEFAULT
        }
    );
}

#[test]
fn a_node_with_sixty_four_ancestors_has_a_depth() {
    let chain = ascending(200);
    assert_eq!(
        depth(&chain, id(64), MaxDepth::DEFAULT).expect("a depth"),
        64
    );
}

#[test]
fn a_node_with_sixty_five_ancestors_is_refused() {
    let chain = ascending(200);
    assert_eq!(
        depth(&chain, id(65), MaxDepth::DEFAULT).expect_err("past the maximum"),
        Refusal::TooDeep {
            visited: 65,
            limit: MaxDepth::DEFAULT
        }
    );
}

#[test]
fn a_link_is_refused_exactly_when_the_node_it_would_make_is_too_deep() {
    // The count a verdict carries is the depth the node would have, so the link check's boundary and
    // the ancestor count's boundary are the same boundary seen from one row apart: every link it
    // refuses is a link that would have produced a sixty-fifth ancestor.
    let chain = ascending(200);
    for parent in 0..=64u64 {
        let verdict = would_cycle(&chain, id(9_000), Some(id(parent)), MaxDepth::DEFAULT);
        let ancestors = depth(&chain, id(parent), MaxDepth::DEFAULT).expect("a depth");
        match verdict {
            Ok(verdict) => assert_eq!(verdict.visited(), ancestors + 1),
            Err(refusal) => {
                assert_eq!(refusal.code(), "lineage-too-deep");
                assert_eq!(ancestors + 1, 65);
            }
        }
    }
    // One past the last node the ancestor count will answer for.
    assert!(depth(&chain, id(65), MaxDepth::DEFAULT).is_err());
}

#[test]
fn a_caller_declared_limit_is_the_bound() {
    // The limit is a parameter because it belongs to the store: three here, three allowed.
    let chain = ascending(10);
    let limit = MaxDepth::new(3);
    let allowed = would_cycle(&chain, id(9_000), Some(id(2)), limit).expect("a verdict");
    assert_eq!(allowed.visited(), 3);
    assert_eq!(
        would_cycle(&chain, id(9_000), Some(id(3)), limit).expect_err("past three"),
        Refusal::TooDeep { visited: 4, limit }
    );
    assert_eq!(depth(&chain, id(3), limit).expect("a depth"), 3);
    assert_eq!(
        depth(&chain, id(4), limit).expect_err("past three"),
        Refusal::TooDeep { visited: 4, limit }
    );
}

#[test]
fn a_zero_limit_admits_a_root_and_nothing_else() {
    let chain = ascending(10);
    let limit = MaxDepth::new(0);
    assert!(
        !would_cycle(&chain, id(1), None, limit)
            .expect("a verdict")
            .is_cyclic()
    );
    assert_eq!(
        would_cycle(&chain, id(1), Some(id(0)), limit).expect_err("one node is too many"),
        Refusal::TooDeep { visited: 1, limit }
    );
    assert_eq!(depth(&chain, id(0), limit).expect("a depth"), 0);
    assert_eq!(
        depth(&chain, id(1), limit).expect_err("one ancestor is too many"),
        Refusal::TooDeep { visited: 1, limit }
    );
}

#[test]
fn a_long_chain_costs_the_limit_and_not_the_chain() {
    // A hundred thousand rows, and the walk still stops on its sixty-fifth step: the work is bound
    // by the limit, so a store's size cannot turn a refusal into a stall.
    let chain = ascending(100_000);
    let refused = would_cycle(&chain, id(200_000), Some(id(50_000)), MaxDepth::DEFAULT)
        .expect_err("past the maximum");
    assert_eq!(
        refused,
        Refusal::TooDeep {
            visited: 65,
            limit: MaxDepth::DEFAULT
        }
    );
    // The same walk under a limit that covers the chain reaches the root and counts every node:
    // 50_000 down to 0.
    let walked = would_cycle(
        &chain,
        id(200_000),
        Some(id(50_000)),
        MaxDepth::new(100_000),
    )
    .expect("a verdict within the limit");
    assert_eq!(walked.visited(), 50_001);
    assert!(!walked.is_cyclic());
}

#[test]
fn a_cyclic_chain_costs_the_cycle_and_not_the_chain() {
    // Ten thousand rows, and the reachable part is a six-node loop: 0's parent is 5. The walk turns
    // back at the first repeat, seven thousand rows away from the end of the chain.
    let mut rows: Vec<(NodeId, Option<NodeId>)> = vec![(id(0), Some(id(5)))];
    for node in 1..=10_000 {
        rows.push((id(node), Some(id(node - 1))));
    }
    let chain = Chain::new(rows).expect("a chain");

    assert_eq!(
        would_cycle(&chain, id(20_000), Some(id(5)), MaxDepth::DEFAULT).expect_err("a stored loop"),
        Refusal::NodeCycle {
            node: id(5),
            visited: 6
        }
    );
    assert_eq!(
        depth(&chain, id(6), MaxDepth::DEFAULT).expect_err("a stored loop"),
        Refusal::NodeCycle {
            node: id(5),
            visited: 6
        }
    );
}
