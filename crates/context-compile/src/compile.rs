//! The expansion itself: validate the reachable graph, then walk it against the budget.
//!
//! Two passes, in this order, and the order is part of the answer:
//!
//! 1. **Load and validate.** Every node reachable from the root is read once into a map, and a cycle
//!    is refused. This pass is budget-independent: a cycle is refused even when the budget would have
//!    ended the walk before it, so a graph is never well-formed at one budget and refused at another.
//!    A missing child is refused here too, because a dependency the source does not hold cannot be
//!    costed.
//! 2. **Expand.** The validated graph is walked in the documented pre-order - depth-first from the
//!    root, children in ascending [`NodeId`] order - and each node is included, deferred or refused
//!    according to the budget left when the walk reaches it.
//!
//! Loading before expanding is also why a source is read once per reachable node rather than once
//! per visit: a shared node is read once, and cannot disagree with itself between two readings
//! during one compile.
//!
//! # Why the walk sorts instead of trusting the source
//!
//! A source returns children in whatever order its storage hands them over, and two deployments of
//! the same graph - or one deployment after a re-index - will not agree on it. If the walk used that
//! order, the selection would depend on storage layout: a node that fits today would be deferred
//! tomorrow because its parent's children came back in another order, and the pointer table would
//! churn for no reason a reviewer could see. Sorting by identifier makes the selection a function of
//! the graph and the budget, and of nothing else.
//!
//! The cost is that the compile cannot honour an authored order ("read the summary before the
//! evidence"). That is a real feature to want and it belongs in the identifiers, which is where this
//! crate reads order from, rather than in a child list the source is free to reorder.
//!
//! # Why the refusal happens instead of a shorter selection
//!
//! When a required node does not fit, the walk has already included nodes that a returned selection
//! would carry. Returning them anyway - "here is what fitted, the rest is refused" - would hand the
//! caller a context that is missing something the graph says it needs, with a `Ok` in front of it,
//! and the caller would pass it to a model. So the refusal discards the walk and there is no
//! selection, which is why a refusal cannot be mistaken for a small result.

use std::collections::{BTreeMap, BTreeSet};

use crate::{Budget, GraphSource, Node, NodeId, Refusal, Requirement, Tokens};

/// One node of the selection, in the position the traversal rule gave it.
///
/// The requirement travels with it because it is part of why the node is there: a caller that later
/// compiles the same graph under a smaller budget wants to know which of these it cannot afford to
/// lose.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Included {
    id: NodeId,
    cost: Tokens,
    requirement: Requirement,
}

impl Included {
    fn new(id: NodeId, cost: Tokens, requirement: Requirement) -> Self {
        Self {
            id,
            cost,
            requirement,
        }
    }

    /// The node's identifier.
    #[must_use]
    pub fn id(&self) -> &NodeId {
        &self.id
    }

    /// What including it cost.
    #[must_use]
    pub fn cost(&self) -> Tokens {
        self.cost
    }

    /// Whether it had to be included.
    #[must_use]
    pub fn requirement(&self) -> Requirement {
        self.requirement
    }
}

/// One node of the pointer table: reachable, not loaded, and cheap to name.
///
/// A pointer is the lazy-loading contract. It says the node exists, what pulling it would cost on
/// its own, and whether it is needed - so a caller that decides to spend more can pull exactly this
/// node rather than recompiling the graph and hoping it comes out the same. `cost` is the node's own
/// cost and not the cost of its subtree: pulling it may defer its own children in turn, and each of
/// those appears in the next pointer table rather than this one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pointer {
    id: NodeId,
    cost: Tokens,
    requirement: Requirement,
}

impl Pointer {
    fn new(id: NodeId, cost: Tokens, requirement: Requirement) -> Self {
        Self {
            id,
            cost,
            requirement,
        }
    }

    /// The deferred node's identifier.
    #[must_use]
    pub fn id(&self) -> &NodeId {
        &self.id
    }

    /// What the node costs on its own.
    #[must_use]
    pub fn cost(&self) -> Tokens {
        self.cost
    }

    /// Whether the node must be included when it is pulled, or may be deferred again.
    #[must_use]
    pub fn requirement(&self) -> Requirement {
        self.requirement
    }
}

/// What a compile selected, and what it left for later.
///
/// Two lists with two different meanings and no overlap: `included` is what the budget paid for,
/// `pointers` is what is one edge away and was not paid for. A node is in exactly one of them, or in
/// neither when it is not reachable.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Compiled {
    root: NodeId,
    budget: Budget,
    used: Tokens,
    included: Vec<Included>,
    pointers: Vec<Pointer>,
}

impl Compiled {
    /// The node the walk started at.
    #[must_use]
    pub fn root(&self) -> &NodeId {
        &self.root
    }

    /// The ceiling the compile was given.
    #[must_use]
    pub fn budget(&self) -> Budget {
        self.budget
    }

    /// What the selection costs, which is the sum of the included nodes' costs.
    #[must_use]
    pub fn used(&self) -> Tokens {
        self.used
    }

    /// What is left of the budget.
    #[must_use]
    pub fn remaining(&self) -> Tokens {
        self.budget.remaining(self.used)
    }

    /// The selection: the nodes the budget paid for, in traversal order.
    #[must_use]
    pub fn included(&self) -> &[Included] {
        &self.included
    }

    /// The pointer table: reachable nodes that were not included, in ascending identifier order.
    #[must_use]
    pub fn pointers(&self) -> &[Pointer] {
        &self.pointers
    }

    /// The pointer for `id`, when that node was deferred.
    ///
    /// Cheap enough to call per node a caller is considering: the table is sorted, so this is a
    /// binary search rather than a walk of the graph.
    #[must_use]
    pub fn pointer(&self, id: &NodeId) -> Option<&Pointer> {
        self.pointers
            .binary_search_by(|pointer| pointer.id.cmp(id))
            .ok()
            .map(|index| &self.pointers[index])
    }
}

/// Expand the graph from `root` under `budget`.
///
/// Pre-order depth-first, children in ascending [`NodeId`] order. An optional node that does not fit
/// is deferred to the pointer table; a required node that does not fit refuses the whole compile; a
/// cycle, a missing node and a source that cannot be read are all refusals, and none of them returns
/// a partial selection.
///
/// # Errors
///
/// [`Refusal::UnknownRoot`] when the graph holds no node named `root`,
/// [`Refusal::UnknownChild`] when a node depends on one the graph does not hold,
/// [`Refusal::Cycle`] when the graph reachable from `root` contains a cycle,
/// [`Refusal::RequiredOverBudget`] when a node that must be included does not fit, and
/// [`Refusal::Source`] when the source cannot be read.
pub fn compile<S: GraphSource + ?Sized>(
    source: &S,
    root: &NodeId,
    budget: Budget,
) -> Result<Compiled, Refusal> {
    let loaded = load(source, root)?;
    expand(&loaded, root, budget)
}

/// A node the walk has entered and not yet finished with.
struct Frame {
    id: NodeId,
    /// Sorted once, here, so every pass over the graph walks children in one order.
    children: Vec<NodeId>,
    next: usize,
}

impl Frame {
    fn new(node: &Node) -> Self {
        let mut children = node.children().to_vec();
        children.sort();
        Self {
            id: node.id().clone(),
            children,
            next: 0,
        }
    }
}

/// Read every node reachable from `root` once, refusing a cycle or a hole.
fn load<S: GraphSource + ?Sized>(
    source: &S,
    root: &NodeId,
) -> Result<BTreeMap<NodeId, Node>, Refusal> {
    let root_node = source
        .node(root.as_str())?
        .ok_or_else(|| Refusal::UnknownRoot { root: root.clone() })?;
    let mut stack = vec![Frame::new(&root_node)];
    let mut loaded: BTreeMap<NodeId, Node> = BTreeMap::new();
    loaded.insert(root.clone(), root_node);
    let mut on_path: BTreeSet<NodeId> = BTreeSet::new();
    on_path.insert(root.clone());

    loop {
        // One step at a time, with the frame borrow confined to this block so the stack can be
        // pushed to or popped from below it.
        let step = match stack.last_mut() {
            Some(frame) if frame.next < frame.children.len() => {
                let child = frame.children[frame.next].clone();
                frame.next += 1;
                Some((frame.id.clone(), child))
            }
            Some(_) => None,
            None => break,
        };

        let Some((parent, child)) = step else {
            if let Some(done) = stack.pop() {
                on_path.remove(&done.id);
            }
            continue;
        };

        // A node already on the current path closes a cycle. Checked before the `loaded` test,
        // because a node on the path is in `loaded` by definition.
        if on_path.contains(&child) {
            return Err(cycle_refusal(&stack, &child));
        }
        // Reached again by another path: a diamond, not a cycle. Already loaded, so its subtree was
        // walked once and is not walked again.
        if loaded.contains_key(&child) {
            continue;
        }

        let node = source
            .node(child.as_str())?
            .ok_or_else(|| Refusal::UnknownChild {
                parent: parent.clone(),
                child: child.clone(),
            })?;
        let frame = Frame::new(&node);
        loaded.insert(child.clone(), node);
        on_path.insert(child);
        stack.push(frame);
    }

    Ok(loaded)
}

/// The position of `child` in the traversal path, which is where the cycle starts.
fn cycle_refusal(stack: &[Frame], child: &NodeId) -> Refusal {
    let mut path: Vec<NodeId> = stack.iter().map(|frame| frame.id.clone()).collect();
    let start = match path.iter().position(|id| id == child) {
        Some(index) => index,
        None => path.len().saturating_sub(1),
    };
    let mut cycle = path.split_off(start);
    cycle.push(child.clone());
    Refusal::Cycle {
        node: child.clone(),
        path: cycle,
    }
}

/// Walk the validated graph against the budget.
///
/// An explicit stack rather than recursion: a dependency chain is as deep as a caller's graph, and a
/// deep one should cost heap rather than the process's stack. Children are pushed in reverse so
/// popping walks them in ascending order, and a node already decided is skipped where it is popped
/// rather than where it is pushed - the position of a shared node is then the first position the
/// pre-order reaches it, whichever subtree was pushed second.
fn expand(
    loaded: &BTreeMap<NodeId, Node>,
    root: &NodeId,
    budget: Budget,
) -> Result<Compiled, Refusal> {
    let mut used = Tokens::ZERO;
    let mut included: Vec<Included> = Vec::new();
    let mut pointers: BTreeMap<NodeId, Pointer> = BTreeMap::new();
    let mut decided: BTreeSet<NodeId> = BTreeSet::new();
    // The parent travels with each pending node so a hole can be named, though validation has
    // already refused one by this point.
    let mut stack: Vec<(Option<NodeId>, NodeId)> = vec![(None, root.clone())];

    while let Some((parent, id)) = stack.pop() {
        if decided.contains(&id) {
            continue;
        }
        let Some(node) = loaded.get(&id) else {
            let parent = match parent {
                Some(parent) => parent,
                None => id.clone(),
            };
            return Err(Refusal::UnknownChild {
                parent,
                child: id.clone(),
            });
        };

        let remaining = budget.remaining(used);
        if node.cost() <= remaining {
            // Bounded by the check above: the total never passes the ceiling, so the sum cannot
            // leave the range of the underlying integer.
            used = Tokens::new(used.value() + node.cost().value());
            included.push(Included::new(id.clone(), node.cost(), node.requirement()));
            decided.insert(id.clone());
            // Pushed in reverse so the stack, read by popping, yields children in ascending order.
            let mut children = node.children().to_vec();
            children.sort();
            for child in children.into_iter().rev() {
                if !decided.contains(&child) {
                    stack.push((Some(id.clone()), child));
                }
            }
        } else if node.requirement().is_required() {
            return Err(Refusal::RequiredOverBudget {
                node: id,
                cost: node.cost(),
                remaining,
            });
        } else {
            pointers.insert(
                id.clone(),
                Pointer::new(id.clone(), node.cost(), node.requirement()),
            );
            decided.insert(id);
        }
    }

    Ok(Compiled {
        root: root.clone(),
        budget,
        used,
        included,
        pointers: pointers.into_values().collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::{Compiled, compile};
    use crate::{
        Budget, GraphSource, MemorySource, Node, NodeId, Refusal, Requirement, SourceError, Tokens,
    };

    fn id(name: &str) -> NodeId {
        NodeId::new(name).expect("an identifier")
    }

    fn source(nodes: Vec<Node>) -> MemorySource {
        MemorySource::new(nodes).expect("a graph")
    }

    fn optional(name: &str, cost: u64, children: &[&str]) -> Node {
        Node::new(name, Tokens::new(cost), Requirement::Optional, children).expect("a node")
    }

    /// A source that cannot answer, to prove the third answer travels as a refusal.
    struct Unreadable;

    impl GraphSource for Unreadable {
        fn node(&self, _id: &str) -> Result<Option<Node>, SourceError> {
            Err(SourceError::new("the index is offline"))
        }
    }

    #[test]
    fn an_unreadable_source_refuses_with_its_own_code() {
        let refused = compile(&Unreadable, &id("root"), Budget::new(10));
        assert_eq!(
            refused.expect_err("a readable graph").code(),
            "source_failure"
        );
    }

    #[test]
    fn a_cycle_behind_the_budget_is_still_refused() {
        // The budget would stop at the root, so a walk that checked cycles as it went would never
        // see the repeat at all.
        let graph = source(vec![
            optional("root", 100, &["next"]),
            optional("next", 100, &["root"]),
        ]);
        let refused = compile(&graph, &id("root"), Budget::new(1));
        assert_eq!(refused.expect_err("an acyclic graph").code(), "cycle");
    }

    #[test]
    fn a_cycle_names_the_path_that_closes_it() {
        let graph = source(vec![
            optional("root", 1, &["a"]),
            optional("a", 1, &["b"]),
            optional("b", 1, &["a"]),
        ]);
        match compile(&graph, &id("root"), Budget::new(10)).expect_err("an acyclic graph") {
            Refusal::Cycle { node, path } => {
                assert_eq!(node.as_str(), "a");
                let spelled: Vec<&str> = path.iter().map(NodeId::as_str).collect();
                assert_eq!(spelled, vec!["a", "b", "a"]);
            }
            other => panic!("expected a cycle, got {other}"),
        }
    }

    #[test]
    fn a_shared_child_is_included_once() {
        // Validation is what makes the diamond cheap: `shared` is read once and its subtree walked
        // once, whichever parent's branch the rule reaches first.
        let graph = source(vec![
            optional("root", 1, &["left", "right"]),
            optional("left", 1, &["shared"]),
            optional("right", 1, &["shared"]),
            optional("shared", 1, &[]),
        ]);
        let compiled: Compiled = compile(&graph, &id("root"), Budget::new(10)).expect("a compile");
        let spelled: Vec<&str> = compiled
            .included()
            .iter()
            .map(|entry| entry.id().as_str())
            .collect();
        assert_eq!(spelled, vec!["root", "left", "shared", "right"]);
    }

    #[test]
    fn an_empty_graph_refuses_an_unknown_root() {
        let refused = compile(&source(vec![]), &id("root"), Budget::new(10));
        assert_eq!(refused.expect_err("a known root").code(), "unknown_root");
    }
}
