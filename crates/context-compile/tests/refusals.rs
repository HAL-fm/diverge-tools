//! Every way a compile refuses, and the code a caller routes on.
//!
//! The refusal set is deliberately small and each member is a different repair:
//!
//! * `unknown_root`, `unknown_child`, `duplicate_node`, `empty_node_id` - the graph is wrong;
//! * `cycle` - the graph is wrong in a way that would loop a naive walk;
//! * `required_over_budget` - the budget is too small for what the graph says it needs;
//! * `source_failure` - the graph could not be read at all.
//!
//! None of them returns a selection. A refusal is the whole answer, which is what makes "did the
//! compile succeed?" a question with no partial case.

use context_compile::{
    Budget, GraphSource, MemorySource, Node, NodeId, Refusal, Requirement, SourceError, Tokens,
    compile,
};

fn id(name: &str) -> NodeId {
    NodeId::new(name).expect("an identifier")
}

fn node(name: &str, cost: u64, children: &[&str]) -> Node {
    Node::new(name, Tokens::new(cost), Requirement::Optional, children).expect("a node")
}

fn source(nodes: Vec<Node>) -> MemorySource {
    MemorySource::new(nodes).expect("a graph")
}

fn code(nodes: Vec<Node>, root: &str, budget: u64) -> &'static str {
    match compile(&source(nodes), &id(root), Budget::new(budget)) {
        Ok(compiled) => panic!("expected a refusal, got {compiled:?}"),
        Err(refusal) => refusal.code(),
    }
}

/// A source whose answers are an error rather than a node.
struct Offline;

impl GraphSource for Offline {
    fn node(&self, _id: &str) -> Result<Option<Node>, SourceError> {
        Err(SourceError::new("the graph index is offline"))
    }
}

#[test]
fn a_cycle_of_one_node_is_refused() {
    assert_eq!(code(vec![node("root", 1, &["root"])], "root", 100), "cycle");
}

#[test]
fn a_cycle_of_two_nodes_is_refused() {
    assert_eq!(
        code(
            vec![node("root", 1, &["a"]), node("a", 1, &["root"])],
            "root",
            100
        ),
        "cycle"
    );
}

#[test]
fn a_cycle_deep_in_the_graph_is_refused() {
    assert_eq!(
        code(
            vec![
                node("root", 1, &["a"]),
                node("a", 1, &["b"]),
                node("b", 1, &["c"]),
                node("c", 1, &["b"]),
            ],
            "root",
            100
        ),
        "cycle"
    );
}

#[test]
fn a_cycle_names_the_node_that_closes_it_and_the_path_to_it() {
    let graph = source(vec![
        node("root", 1, &["a"]),
        node("a", 1, &["b"]),
        node("b", 1, &["c"]),
        node("c", 1, &["b"]),
    ]);

    match compile(&graph, &id("root"), Budget::new(100)).expect_err("an acyclic graph") {
        Refusal::Cycle { node, path } => {
            assert_eq!(node.as_str(), "b");
            let spelled: Vec<&str> = path.iter().map(NodeId::as_str).collect();
            // From the repeated node, through the cycle, back to it.
            assert_eq!(spelled, vec!["b", "c", "b"]);
        }
        other => panic!("expected a cycle, got {other}"),
    }
}

#[test]
fn a_cycle_is_refused_at_any_budget() {
    // Validation does not spend the budget, so the verdict cannot depend on it. A graph that is
    // refused at one budget and accepted at another is a graph whose error hides behind a number.
    let nodes = || vec![node("root", 1, &["a"]), node("a", 1, &["root"])];
    for budget in [0, 1, 2, 1000] {
        assert_eq!(code(nodes(), "root", budget), "cycle");
    }
}

#[test]
fn a_diamond_is_not_a_cycle() {
    // The two shapes are easy to confuse in a walk that only remembers what it has seen. Reaching a
    // finished node twice is a diamond; reaching a node that is still on the path is a cycle.
    assert_eq!(
        compile(
            &source(vec![
                node("root", 1, &["left", "right"]),
                node("left", 1, &["shared"]),
                node("right", 1, &["shared"]),
                node("shared", 1, &[]),
            ]),
            &id("root"),
            Budget::new(100)
        )
        .map(|compiled| compiled.included().len()),
        Ok(4)
    );
}

#[test]
fn a_child_the_graph_does_not_hold_is_refused() {
    let graph = source(vec![node("root", 1, &["missing"])]);
    match compile(&graph, &id("root"), Budget::new(100)).expect_err("a complete graph") {
        Refusal::UnknownChild { parent, child } => {
            assert_eq!(parent.as_str(), "root");
            assert_eq!(child.as_str(), "missing");
        }
        other => panic!("expected an unknown child, got {other}"),
    }
}

#[test]
fn a_root_the_graph_does_not_hold_is_refused() {
    assert_eq!(
        code(vec![node("root", 1, &[])], "elsewhere", 100),
        "unknown_root"
    );
}

#[test]
fn a_child_is_refused_before_the_budget_is_consulted() {
    // The missing node is past the point where the budget would have stopped; the hole is a fact
    // about the graph, so it is reported anyway.
    let graph = source(vec![
        node("root", 1, &["big"]),
        node("big", 500, &["nowhere"]),
    ]);
    assert_eq!(
        compile(&graph, &id("root"), Budget::new(2))
            .expect_err("a complete graph")
            .code(),
        "unknown_child"
    );
}

#[test]
fn two_nodes_with_one_identifier_are_refused_at_construction() {
    let refused = MemorySource::new([node("a", 1, &[]), node("a", 2, &[])]);
    assert_eq!(refused.expect_err("a graph").code(), "duplicate_node");
}

#[test]
fn an_empty_identifier_is_refused_before_the_graph_is_built() {
    assert_eq!(
        Node::new(" ", Tokens::new(1), Requirement::Optional, &[])
            .expect_err("an empty id")
            .code(),
        "empty_node_id"
    );
    assert_eq!(
        Node::new("a", Tokens::new(1), Requirement::Optional, &[""])
            .expect_err("an empty child")
            .code(),
        "empty_node_id"
    );
    assert_eq!(
        NodeId::new("").expect_err("an empty id").code(),
        "empty_node_id"
    );
}

#[test]
fn an_unreadable_source_is_a_source_failure_not_a_missing_node() {
    // "The index is offline" and "there is no such node" are different repairs, so the trait keeps
    // them apart and the refusal codes differ.
    let refused = compile(&Offline, &id("root"), Budget::new(100));
    match refused.expect_err("a readable graph") {
        Refusal::Source(error) => assert_eq!(error.message(), "the graph index is offline"),
        other => panic!("expected a source failure, got {other}"),
    }
}

#[test]
fn every_refusal_code_is_stable() {
    // The codes are a routing table. If one of these strings changes, a caller's match stops
    // matching and the refusal is silently reclassified, so they are pinned here.
    let codes = [
        (
            MemorySource::new([node("a", 1, &[]), node("a", 1, &[])])
                .expect_err("a duplicate")
                .code(),
            "duplicate_node",
        ),
        (code(vec![], "root", 10), "unknown_root"),
        (
            code(vec![node("root", 1, &["x"])], "root", 10),
            "unknown_child",
        ),
        (code(vec![node("root", 1, &["root"])], "root", 10), "cycle"),
        (
            code(
                vec![
                    Node::new("root", Tokens::new(9), Requirement::Required, &[]).expect("a node"),
                ],
                "root",
                1,
            ),
            "required_over_budget",
        ),
        (
            compile(&Offline, &id("root"), Budget::new(1))
                .expect_err("a readable graph")
                .code(),
            "source_failure",
        ),
        (
            NodeId::new("").expect_err("an empty id").code(),
            "empty_node_id",
        ),
    ];
    for (actual, expected) in codes {
        assert_eq!(actual, expected);
    }
}
