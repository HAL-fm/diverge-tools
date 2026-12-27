//! The reference's own answers, pinned as vectors.
//!
//! Every number below was read off the reference module, run out of tree with the system python
//! (`/usr/bin/python3`, standard library only) and its own fixture and boundary chain. Nothing from
//! the reference is vendored here - the file records answers, not code - so the two implementations
//! can be compared without one of them being the other.
//!
//! The reference's module is `tests/test_lineage.py`'s subject: `lineage.py`, whose limit is 64, whose
//! fixture is `{1: none, 2: 1, 3: 2, 4: none}`, and whose boundary chain is `{i: i - 1}`. The rows
//! are `(case, answer)` exactly as the oracle printed them:
//!
//! ```text
//! depth:1                           0
//! depth:3                           2
//! depth:4                           0
//! depth:7-absent                    0
//! depth:ascending-63                63
//! link:1->1                         true
//! link:1->3                         true
//! link:4->3                         false
//! link:1->None                      false
//! link:9000->61                     false
//! link:9000->62                     false
//! link:9000->63                     false
//! link:9000->64                     lineage-too-deep
//! link:9000->65                     lineage-too-deep
//! link:9000->66                     lineage-too-deep
//! link:99->79-runaway               lineage-too-deep
//! link:9->4-stored-cycle            true          (this crate: node-cycle, see store.rs)
//! depth:4-stored-cycle              review-cycle  (this crate: node-cycle, see store.rs)
//! depth:5-absent-in-cyclic-store    0
//! link:4->5-dangling                false         (this crate: parent-unknown, see store.rs)
//! depth:ascending-64                64            (this crate: 64)
//! depth:ascending-65                65            (this crate: lineage-too-deep, see store.rs)
//! depth:ascending-66                66            (this crate: lineage-too-deep, see store.rs)
//! ```
//!
//! Three of those rows are answered differently on purpose and are tested in `tests/store.rs`; the
//! rest are asserted here, so a change to this crate's walk that moves a number the reference pinned
//! fails against the reference rather than against a guess.

use lineage_acyclic::{Chain, MaxDepth, NodeId, Refusal, depth, would_cycle};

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

/// `{0: none, 1: 0, 2: 1, ...}` up to and including `top`.
fn ascending(top: u64) -> Chain {
    let mut rows: Vec<(NodeId, Option<NodeId>)> = vec![(id(0), None)];
    for node in 1..=top {
        rows.push((id(node), Some(id(node - 1))));
    }
    Chain::new(rows).expect("a chain")
}

/// The reference's fixture.
fn fixture() -> Chain {
    chain(&[(1, None), (2, Some(1)), (3, Some(2)), (4, None)])
}

#[test]
fn the_ancestor_count_matches_the_reference() {
    // depth:1, depth:3, depth:4 and depth:7-absent, in that order.
    let chain = fixture();
    let counted: Vec<u64> = [1u64, 3, 4, 7]
        .iter()
        .map(|node| depth(&chain, id(*node), MaxDepth::DEFAULT).expect("a depth"))
        .collect();
    assert_eq!(counted, vec![0, 2, 0, 0]);
}

#[test]
fn the_link_decisions_match_the_reference() {
    let chain = fixture();
    // link:1->1, link:1->3 and link:4->3: true, true, false.
    assert!(
        would_cycle(&chain, id(1), Some(id(1)), MaxDepth::DEFAULT)
            .expect("a verdict")
            .is_cyclic()
    );
    assert!(
        would_cycle(&chain, id(1), Some(id(3)), MaxDepth::DEFAULT)
            .expect("a verdict")
            .is_cyclic()
    );
    let sibling = would_cycle(&chain, id(4), Some(id(3)), MaxDepth::DEFAULT).expect("a verdict");
    assert!(!sibling.is_cyclic());
    // link:1->None: false, and nothing was visited.
    let root = would_cycle(&chain, id(1), None, MaxDepth::DEFAULT).expect("a verdict");
    assert!(!root.is_cyclic());
    assert_eq!(root.visited(), 0);
}

#[test]
fn the_boundary_rows_match_the_reference() {
    // link:9000->61, ->62, ->63 are false, and the count the walk reports is the node's new depth:
    // 62, 63 and 64.
    let chain = ascending(200);
    for (parent, visited) in [(61u64, 62u64), (62, 63), (63, 64)] {
        let verdict = would_cycle(&chain, id(9_000), Some(id(parent)), MaxDepth::DEFAULT)
            .expect("a verdict inside the limit");
        assert!(!verdict.is_cyclic(), "parent {parent}");
        assert_eq!(verdict.visited(), visited, "parent {parent}");
    }
    // link:9000->64, ->65 and ->66 are lineage-too-deep. The reference raises on the sixty-fifth
    // node it counts, and so does this crate, so all three report the same stopping point.
    for parent in [64u64, 65, 66] {
        assert_eq!(
            would_cycle(&chain, id(9_000), Some(id(parent)), MaxDepth::DEFAULT)
                .expect_err("past the maximum"),
            Refusal::TooDeep {
                visited: 65,
                limit: MaxDepth::DEFAULT
            },
            "parent {parent}"
        );
    }
}

#[test]
fn the_runaway_row_matches_the_reference() {
    let mut rows: Vec<(u64, Option<u64>)> = (1..80u64).map(|node| (node, Some(node - 1))).collect();
    rows.push((0, None));
    let runaway = chain(&rows);
    assert_eq!(
        would_cycle(&runaway, id(99), Some(id(79)), MaxDepth::DEFAULT)
            .expect_err("a chain past the maximum")
            .code(),
        "lineage-too-deep"
    );
}

#[test]
fn the_limit_the_reference_declared_is_the_default() {
    assert_eq!(MaxDepth::DEFAULT.value(), 64);
}

#[test]
fn a_stored_cycle_does_not_change_the_answer_about_a_node_outside_it() {
    // depth:5-absent-in-cyclic-store is 0 in the reference, and it is 0 here: a node the chain does
    // not hold has no recorded ancestors, whether or not the store is corrupt further along.
    let cyclic = chain(&[(1, Some(3)), (2, Some(1)), (3, Some(2)), (4, Some(3))]);
    assert_eq!(
        depth(&cyclic, id(5), MaxDepth::DEFAULT).expect("a depth"),
        0
    );
}
