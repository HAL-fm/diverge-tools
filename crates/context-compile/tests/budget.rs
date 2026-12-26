//! Where the budget is spent, where it stops, and what happens to the node that does not fit.
//!
//! Two answers and only two, decided by the node's own `Requirement`:
//!
//! * optional and out of room: deferred, and named in the pointer table;
//! * required and out of room: the compile is refused with `required_over_budget`, and no selection
//!   is returned at all.
//!
//! The second is the case this file spends most of its tests on, because a quiet omission there
//! would look exactly like a successful compile to a caller that never compared the two lists.

use context_compile::{
    Budget, Compiled, MemorySource, Node, NodeId, Refusal, Requirement, Tokens, compile,
};

fn id(name: &str) -> NodeId {
    NodeId::new(name).expect("an identifier")
}

fn source(nodes: Vec<Node>) -> MemorySource {
    MemorySource::new(nodes).expect("a graph")
}

fn node(name: &str, cost: u64, requirement: Requirement, children: &[&str]) -> Node {
    Node::new(name, Tokens::new(cost), requirement, children).expect("a node")
}

fn included(compiled: &Compiled) -> Vec<&str> {
    compiled
        .included()
        .iter()
        .map(|entry| entry.id().as_str())
        .collect()
}

fn deferred(compiled: &Compiled) -> Vec<&str> {
    compiled
        .pointers()
        .iter()
        .map(|pointer| pointer.id().as_str())
        .collect()
}

#[test]
fn a_node_that_costs_exactly_what_is_left_is_included() {
    // The boundary belongs to the selection: a budget is a ceiling, so a node that lands on it
    // fits. Off-by-one here would defer a node the caller has already paid for.
    let graph = source(vec![
        node("root", 50, Requirement::Required, &["second"]),
        node("second", 50, Requirement::Required, &[]),
    ]);

    let compiled = compile(&graph, &id("root"), Budget::new(100)).expect("a compile");
    assert_eq!(included(&compiled), vec!["root", "second"]);
    assert_eq!(compiled.used(), Tokens::new(100));
    assert_eq!(compiled.remaining(), Tokens::ZERO);
    assert!(compiled.pointers().is_empty());
}

#[test]
fn an_optional_node_that_does_not_fit_is_deferred_and_named() {
    let graph = source(vec![
        node("root", 40, Requirement::Required, &["appendix"]),
        node("appendix", 100, Requirement::Optional, &[]),
    ]);

    let compiled = compile(&graph, &id("root"), Budget::new(100)).expect("a compile");
    assert_eq!(included(&compiled), vec!["root"]);
    assert_eq!(deferred(&compiled), vec!["appendix"]);

    let pointer = compiled.pointer(&id("appendix")).expect("a pointer");
    assert_eq!(pointer.cost(), Tokens::new(100));
    assert_eq!(pointer.requirement(), Requirement::Optional);
    // Nothing was paid for it, so the budget is untouched by the deferral.
    assert_eq!(compiled.used(), Tokens::new(40));
    assert_eq!(compiled.remaining(), Tokens::new(60));
}

#[test]
fn a_required_node_that_does_not_fit_refuses_the_whole_compile() {
    // The nodes before it fit. A compile that returned them would be a context missing something
    // the graph says it needs, wrapped in an Ok.
    let graph = source(vec![
        node("root", 10, Requirement::Required, &["fits", "must-have"]),
        node("fits", 10, Requirement::Optional, &[]),
        node("must-have", 200, Requirement::Required, &[]),
    ]);

    let refused = compile(&graph, &id("root"), Budget::new(100));
    assert_eq!(
        refused.expect_err("a compile that fits").code(),
        "required_over_budget"
    );
}

#[test]
fn the_refusal_names_the_node_its_cost_and_what_was_left() {
    let graph = source(vec![
        node("root", 10, Requirement::Required, &["must-have"]),
        node("must-have", 200, Requirement::Required, &[]),
    ]);

    match compile(&graph, &id("root"), Budget::new(100)).expect_err("a compile that fits") {
        Refusal::RequiredOverBudget {
            node,
            cost,
            remaining,
        } => {
            assert_eq!(node.as_str(), "must-have");
            assert_eq!(cost, Tokens::new(200));
            assert_eq!(remaining, Tokens::new(90));
        }
        other => panic!("expected a required node over budget, got {other}"),
    }
}

#[test]
fn a_required_root_that_does_not_fit_refuses_rather_than_deferring_everything() {
    // The root is not special: its own declaration decides. A pointer table naming the root would
    // have been a plausible answer here, and it is the wrong one - nothing was included, so the
    // caller has no context and should be told so.
    let graph = source(vec![node("root", 10, Requirement::Required, &[])]);

    match compile(&graph, &id("root"), Budget::new(0)).expect_err("a compile that fits") {
        Refusal::RequiredOverBudget { node, cost, .. } => {
            assert_eq!(node.as_str(), "root");
            assert_eq!(cost, Tokens::new(10));
        }
        other => panic!("expected a required node over budget, got {other}"),
    }
}

#[test]
fn a_budget_of_zero_defers_an_optional_root() {
    let graph = source(vec![node("root", 10, Requirement::Optional, &[])]);

    let compiled = compile(&graph, &id("root"), Budget::new(0)).expect("a compile");
    assert!(compiled.included().is_empty());
    assert_eq!(deferred(&compiled), vec!["root"]);
    assert_eq!(compiled.used(), Tokens::ZERO);
}

#[test]
fn a_node_that_costs_nothing_fits_a_budget_of_zero() {
    let graph = source(vec![node("root", 0, Requirement::Required, &[])]);

    let compiled = compile(&graph, &id("root"), Budget::new(0)).expect("a compile");
    assert_eq!(included(&compiled), vec!["root"]);
    assert_eq!(compiled.used(), Tokens::ZERO);
}

#[test]
fn a_deferred_node_is_not_walked_so_its_children_are_not_listed() {
    let graph = source(vec![
        node("root", 1, Requirement::Required, &["big"]),
        node("big", 500, Requirement::Optional, &["deeper"]),
        node("deeper", 500, Requirement::Optional, &[]),
    ]);

    let compiled = compile(&graph, &id("root"), Budget::new(100)).expect("a compile");
    // `deeper` is not reachable in this compile: the walk never entered `big`, so it is not on the
    // frontier either. Pulling `big` is what makes `deeper` reachable.
    assert_eq!(deferred(&compiled), vec!["big"]);
    assert!(compiled.pointer(&id("deeper")).is_none());
}

#[test]
fn a_pointer_is_enough_to_pull_the_deferred_node_later() {
    // The lazy-loading contract, end to end: the first compile defers `evidence`, and the pointer it
    // returns is all a caller needs to compile that node on its own - no second walk of the graph,
    // no knowledge of what was deferred beyond the table itself.
    let graph = source(vec![
        node("root", 10, Requirement::Required, &["evidence"]),
        // Optional, so this budget defers it instead of refusing: a required node here would be a
        // refusal and there would be no pointer to test with.
        node(
            "evidence",
            400,
            Requirement::Optional,
            &["transcript", "notes"],
        ),
        node("transcript", 100, Requirement::Required, &[]),
        node("notes", 50, Requirement::Optional, &[]),
    ]);

    let first = compile(&graph, &id("root"), Budget::new(100)).expect("a compile");
    assert_eq!(included(&first), vec!["root"]);
    let pointer = first.pointer(&id("evidence")).expect("a pointer");
    assert_eq!(pointer.cost(), Tokens::new(400));

    let pulled = compile(&graph, pointer.id(), Budget::new(1000)).expect("a compile");
    assert_eq!(included(&pulled), vec!["evidence", "notes", "transcript"]);
    assert_eq!(pulled.used(), Tokens::new(550));
}

#[test]
fn a_required_node_behind_a_deferred_parent_refuses_when_the_pointer_is_pulled() {
    // Deferral is not permission: the node was required all along, and the compile that reaches it
    // says so instead of quietly leaving it out of the pulled context too.
    let graph = source(vec![
        node("root", 10, Requirement::Required, &["evidence"]),
        node("evidence", 50, Requirement::Optional, &["must-have"]),
        node("must-have", 500, Requirement::Required, &[]),
    ]);

    let first = compile(&graph, &id("root"), Budget::new(20)).expect("a compile");
    let pointer = first.pointer(&id("evidence")).expect("a pointer");

    let refused = compile(&graph, pointer.id(), Budget::new(100));
    assert_eq!(
        refused.expect_err("a compile that fits").code(),
        "required_over_budget"
    );
}

#[test]
fn the_pointer_table_is_in_ascending_identifier_order() {
    // Three nodes deferred during one walk, listed in the order the walk met them only by accident:
    // the table is sorted, so a caller that diffs two compiles sees the same rows in the same places.
    let graph = source(vec![
        node(
            "root",
            1,
            Requirement::Required,
            &["zulu", "mike", "bravo", "alpha"],
        ),
        node("alpha", 100, Requirement::Optional, &[]),
        node("bravo", 100, Requirement::Optional, &[]),
        node("mike", 100, Requirement::Optional, &[]),
        node("zulu", 100, Requirement::Optional, &[]),
    ]);

    let compiled = compile(&graph, &id("root"), Budget::new(10)).expect("a compile");
    assert_eq!(deferred(&compiled), vec!["alpha", "bravo", "mike", "zulu"]);
}

#[test]
fn the_selection_costs_the_sum_of_what_it_includes() {
    let graph = source(vec![
        node("root", 7, Requirement::Required, &["left", "right"]),
        node("left", 11, Requirement::Required, &["leaf"]),
        node("right", 13, Requirement::Optional, &[]),
        node("leaf", 17, Requirement::Required, &[]),
    ]);

    let compiled = compile(&graph, &id("root"), Budget::new(1000)).expect("a compile");
    let summed: u64 = compiled
        .included()
        .iter()
        .map(|entry| entry.cost().value())
        .sum();
    assert_eq!(compiled.used(), Tokens::new(summed));
    assert_eq!(compiled.used(), Tokens::new(7 + 11 + 17 + 13));
    assert_eq!(compiled.remaining(), Tokens::new(1000 - 48));
}

#[test]
fn a_selection_never_costs_more_than_its_budget() {
    // A graph wide enough that the walk has to make a decision at every step, compiled at many
    // budgets: the invariant is the same at each one, and the two lists never overlap.
    let mut nodes = vec![node(
        "root",
        5,
        Requirement::Required,
        &["a", "b", "c", "d", "e"],
    )];
    for name in ["a", "b", "c", "d", "e"] {
        nodes.push(node(name, 30, Requirement::Optional, &[]));
    }
    let graph = source(nodes);

    // The root costs 5 and is required, so a budget below that is a refusal rather than a walk.
    assert_eq!(
        compile(&graph, &id("root"), Budget::new(4))
            .expect_err("a compile that fits")
            .code(),
        "required_over_budget"
    );

    for budget in [5, 34, 35, 65, 100, 155] {
        let compiled = compile(&graph, &id("root"), Budget::new(budget))
            .unwrap_or_else(|refusal| panic!("a compile at budget {budget}: {refusal}"));
        assert!(compiled.used() <= compiled.budget().capacity());
        for entry in compiled.included() {
            assert!(
                compiled.pointer(entry.id()).is_none(),
                "a node is in both the selection and the pointer table"
            );
        }
        // The deferred nodes are exactly the frontier: every name in the graph is either included,
        // deferred, or the root that was not reached at all. Nothing vanishes.
        for name in ["a", "b", "c", "d", "e"] {
            let pointer = compiled.pointer(&id(name)).is_some();
            let selected = compiled
                .included()
                .iter()
                .any(|entry| entry.id().as_str() == name);
            assert!(pointer != selected, "{name} is both or neither");
        }
    }
}
