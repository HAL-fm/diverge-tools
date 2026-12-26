//! The traversal rule, and the property that makes it a rule: the source's child order is ignored.
//!
//! Everything here is about *order*, not about the budget. The graph is small enough to fit any
//! budget the tests use, so a difference between two selections can only come from how the walk
//! reads the graph, never from what it could afford.
//!
//! The rule under test: pre-order depth-first from the root, children in ascending byte order of
//! `NodeId`, each node included once at the first position the rule reaches it.

use std::cell::RefCell;

use context_compile::{
    Budget, Compiled, GraphSource, MemorySource, Node, NodeId, Requirement, SourceError, Tokens,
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

fn included(compiled: &Compiled) -> Vec<&str> {
    compiled
        .included()
        .iter()
        .map(|entry| entry.id().as_str())
        .collect()
}

/// A source that records every identifier it was asked for and answers from a graph.
///
/// The recording is why the crate has a trait at all: a test can see the reads, which is how "each
/// reachable node is read once" and "a node outside the root is never asked for" become assertions
/// instead of claims.
struct Counting {
    inner: MemorySource,
    reads: RefCell<Vec<String>>,
}

impl Counting {
    fn new(inner: MemorySource) -> Self {
        Self {
            inner,
            reads: RefCell::new(Vec::new()),
        }
    }

    fn reads(&self) -> Vec<String> {
        self.reads.borrow().clone()
    }
}

impl GraphSource for Counting {
    fn node(&self, id: &str) -> Result<Option<Node>, SourceError> {
        self.reads.borrow_mut().push(id.to_owned());
        self.inner.node(id)
    }
}

#[test]
fn the_same_graph_in_two_child_orders_compiles_identically() {
    // One graph, described twice: once with children in the order a person would write them and
    // once reversed, as a different index of the same documents might return them. Nothing about
    // the two sources says which order is "right", so the compile may not prefer either.
    let written = source(vec![
        node("root", 10, &["summary", "evidence", "instructions"]),
        node("summary", 20, &["facts", "decisions"]),
        node("evidence", 30, &["facts"]),
        node("instructions", 40, &[]),
        node("facts", 50, &[]),
        node("decisions", 60, &[]),
    ]);
    let reversed = source(vec![
        node("root", 10, &["instructions", "evidence", "summary"]),
        node("summary", 20, &["decisions", "facts"]),
        node("evidence", 30, &["facts"]),
        node("instructions", 40, &[]),
        node("facts", 50, &[]),
        node("decisions", 60, &[]),
    ]);

    let budget = Budget::new(1000);
    let first = compile(&written, &id("root"), budget).expect("a compile");
    let second = compile(&reversed, &id("root"), budget).expect("a compile");

    // Field for field, including the order of the selection and of the pointer table.
    assert_eq!(first, second);
    assert_eq!(
        included(&first),
        vec![
            "root",
            "evidence",
            "facts",
            "instructions",
            "summary",
            "decisions"
        ]
    );
}

#[test]
fn expansion_is_pre_order_depth_first_with_children_in_identifier_order() {
    let graph = source(vec![
        node("root", 1, &["c", "a", "b"]),
        node("a", 1, &["a2", "a1"]),
        node("b", 1, &["b1"]),
        node("c", 1, &[]),
        node("a1", 1, &[]),
        node("a2", 1, &[]),
        node("b1", 1, &[]),
    ]);

    let compiled = compile(&graph, &id("root"), Budget::new(100)).expect("a compile");
    assert_eq!(
        included(&compiled),
        vec!["root", "a", "a1", "a2", "b", "b1", "c"]
    );
    assert!(compiled.pointers().is_empty());
}

#[test]
fn identifiers_sort_as_bytes_so_a_numbered_graph_is_not_numerically_ordered() {
    // Ten sorts before nine, because the rule is byte order and not a reading of the digits. Stated
    // as a test so nobody "fixes" it into numeric ordering and silently changes every selection.
    let graph = source(vec![
        node("root", 1, &["10", "9", "1"]),
        node("1", 1, &[]),
        node("9", 1, &[]),
        node("10", 1, &[]),
    ]);

    let compiled = compile(&graph, &id("root"), Budget::new(100)).expect("a compile");
    assert_eq!(included(&compiled), vec!["root", "1", "10", "9"]);
}

#[test]
fn a_shared_node_is_included_once_at_the_first_place_the_rule_reaches_it() {
    // A diamond: `evidence` depends on `facts`, `summary` depends on `facts` too. `facts` is paid
    // for once, at the position the pre-order reaches it, and is not repeated later.
    let graph = source(vec![
        node("root", 1, &["evidence", "summary"]),
        node("evidence", 1, &["facts"]),
        node("summary", 1, &["facts"]),
        node("facts", 1, &[]),
    ]);

    let compiled = compile(&graph, &id("root"), Budget::new(100)).expect("a compile");
    assert_eq!(
        included(&compiled),
        vec!["root", "evidence", "facts", "summary"]
    );
    assert_eq!(compiled.used(), Tokens::new(4));
}

#[test]
fn every_reachable_node_is_read_exactly_once() {
    let graph = Counting::new(source(vec![
        node("root", 1, &["b", "a"]),
        node("a", 1, &["shared"]),
        node("b", 1, &["shared"]),
        node("shared", 1, &["leaf"]),
        node("leaf", 1, &[]),
    ]));

    let compiled = compile(&graph, &id("root"), Budget::new(100)).expect("a compile");
    assert_eq!(
        included(&compiled),
        vec!["root", "a", "shared", "leaf", "b"]
    );

    let mut reads = graph.reads();
    reads.sort();
    // Each node once, including the shared one that the walk reaches down two paths.
    assert_eq!(reads, vec!["a", "b", "leaf", "root", "shared"]);
}

#[test]
fn a_node_the_root_cannot_reach_is_never_asked_for() {
    let graph = Counting::new(source(vec![
        node("root", 1, &["kept"]),
        node("kept", 1, &[]),
        node("orphan", 1, &["orphan-child"]),
        node("orphan-child", 1, &[]),
    ]));

    let compiled = compile(&graph, &id("root"), Budget::new(100)).expect("a compile");
    assert_eq!(included(&compiled), vec!["root", "kept"]);
    assert!(compiled.pointers().is_empty());

    let mut reads = graph.reads();
    reads.sort();
    assert_eq!(reads, vec!["kept", "root"]);
}
