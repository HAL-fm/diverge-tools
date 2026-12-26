//! Where the graph comes from: one read method, and an in-memory adapter for tests.
//!
//! [`GraphSource`] is the seam. A deployment already has its dependencies recorded somewhere - an
//! index, a table, a directory of documents that cite each other - and none of that is going to be
//! rewritten to suit a compiler. So the trait is one method: given an identifier, answer with the
//! node or with the fact that there is no such node. Nothing here writes, caches or enumerates; a
//! source that could enumerate would tempt a caller into walking the whole graph directly, and the
//! budget this crate exists to enforce only holds if the walk goes through [`crate::compile`].
//!
//! # Three answers, not two
//!
//! [`GraphSource::node`] returns `Result<Option<Node>, SourceError>`, because "there is no node with
//! this identifier" and "the source could not answer" are different facts and only one of them is
//! about the graph:
//!
//! * `Ok(Some(node))` - the node, in whatever order its children happen to be listed.
//! * `Ok(None)` - no such node. The compile refuses, because a dependency nobody can produce cannot
//!   be costed and a graph with a hole in it is not a graph.
//! * `Err(error)` - the source is unreachable. The compile refuses as [`crate::Refusal::Source`],
//!   which is the same answer as a missing node to the caller but a different thing to fix.
//!
//! Collapsing the last two into `Ok(None)` would be the tempting simplification, and it would mean a
//! database outage is reported to the operator as a malformed graph. So the trait keeps both, and a
//! source that cannot answer owes an error rather than an empty answer.
//!
//! # The in-memory adapter validates one thing
//!
//! [`MemorySource`] refuses a duplicate identifier at construction, because two nodes with one name
//! make every later answer ambiguous and there is no reading of the graph in which it is fine. It
//! stores everything else exactly as given, including a child that does not exist and a cycle, so a
//! test can hand [`crate::compile`] a graph it will refuse and check that the refusal is reported.

use std::collections::BTreeMap;
use std::fmt;

use crate::{NodeId, Refusal, Requirement, Tokens};

/// Why a source could not be read.
///
/// A newtype: sources are implemented outside this crate, and a database, a file and an in-memory
/// index have nothing in common to enumerate. [`SourceError::new`] is public so an implementation
/// can build one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceError(String);

impl SourceError {
    /// Wrap a description.
    pub fn new(message: impl Into<String>) -> Self {
        Self(message.into())
    }

    /// The description.
    #[must_use]
    pub fn message(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for SourceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for SourceError {}

/// One unit of context: what it costs, whether it is needed, and what it depends on.
///
/// Built through [`Node::new`], which parses the identifiers, so a node that exists cannot name
/// itself or a child with an empty identifier. The children are kept in the order the source
/// supplied them and that order is never used for anything: [`crate::compile`] sorts before it
/// walks, which is what makes two sources holding one graph indistinguishable.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Node {
    id: NodeId,
    cost: Tokens,
    requirement: Requirement,
    children: Vec<NodeId>,
}

impl Node {
    /// A node named `id` costing `cost`, with `children` as its dependencies.
    ///
    /// # Errors
    ///
    /// [`Refusal::EmptyNodeId`] when `id` or any child is empty or whitespace only.
    pub fn new(
        id: &str,
        cost: Tokens,
        requirement: Requirement,
        children: &[&str],
    ) -> Result<Self, Refusal> {
        let id = NodeId::new(id)?;
        let mut parsed = Vec::with_capacity(children.len());
        for child in children {
            parsed.push(NodeId::new(*child)?);
        }
        Ok(Self {
            id,
            cost,
            requirement,
            children: parsed,
        })
    }

    /// A node with no dependencies.
    ///
    /// # Errors
    ///
    /// As [`Node::new`].
    pub fn leaf(id: &str, cost: Tokens, requirement: Requirement) -> Result<Self, Refusal> {
        Self::new(id, cost, requirement, &[])
    }

    /// The node's identifier.
    #[must_use]
    pub fn id(&self) -> &NodeId {
        &self.id
    }

    /// What including the node costs.
    #[must_use]
    pub fn cost(&self) -> Tokens {
        self.cost
    }

    /// Whether the node must be included or may be deferred.
    #[must_use]
    pub fn requirement(&self) -> Requirement {
        self.requirement
    }

    /// The node's dependencies, in the order the source listed them.
    #[must_use]
    pub fn children(&self) -> &[NodeId] {
        &self.children
    }
}

/// Where nodes come from.
///
/// # The contract
///
/// An implementation owes three things, and the crate's tests are written against them rather than
/// against [`MemorySource`]:
///
/// 1. **Answers are stable.** Reading one identifier twice within a compile answers the same node:
///    same cost, same requirement, same children. A source whose answers drift makes the budget
///    meaningless, because the cost that was checked is not the cost that would be included.
/// 2. **Child order carries no meaning.** The order children are listed in is not used; a source may
///    list them in any order, and two sources holding one graph in two orders must compile
///    identically. A source that needs an order to be preserved should put it in the identifiers.
/// 3. **Absence and failure are distinct.** `Ok(None)` means there is no such node; `Err` means the
///    source could not say. Answering `Ok(None)` for an outage is a bug in the implementation, not a
///    simplification of this trait.
///
/// Reads happen at most once per reachable node per compile - the compile loads the reachable graph
/// into its own map before it walks it - so an implementation is not asked to be fast, but it is
/// asked to be pure.
pub trait GraphSource {
    /// The node named `id`, or `None` when the graph holds no such node.
    ///
    /// # Errors
    ///
    /// [`SourceError`] when the source cannot be read. A source that cannot answer must say so
    /// rather than answering `Ok(None)`, because the two lead to different repairs.
    fn node(&self, id: &str) -> Result<Option<Node>, SourceError>;
}

impl<T: GraphSource + ?Sized> GraphSource for &T {
    fn node(&self, id: &str) -> Result<Option<Node>, SourceError> {
        (*self).node(id)
    }
}

/// The in-memory graph the tests compile, and the one a caller reaches for when the graph is small
/// enough to hold.
///
/// A [`BTreeMap`] and nothing else. The map's own ordering is not what makes the compile
/// deterministic - the walk sorts identifiers itself, because a source that is a database has no
/// map to inherit an order from - but it does mean this adapter reads back in a fixed order, so a
/// test that is wrong about the rule cannot pass by accident on this implementation.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MemorySource {
    nodes: BTreeMap<NodeId, Node>,
}

impl MemorySource {
    /// A graph holding `nodes`.
    ///
    /// # Errors
    ///
    /// [`Refusal::DuplicateNode`] when two nodes share an identifier: the graph would then answer
    /// one name with two costs, and neither reading is the right one.
    pub fn new(nodes: impl IntoIterator<Item = Node>) -> Result<Self, Refusal> {
        let mut held: BTreeMap<NodeId, Node> = BTreeMap::new();
        for node in nodes {
            let id = node.id().clone();
            if held.insert(id.clone(), node).is_some() {
                return Err(Refusal::DuplicateNode { id });
            }
        }
        Ok(Self { nodes: held })
    }

    /// How many nodes the graph holds, reachable or not.
    #[must_use]
    pub fn len(&self) -> usize {
        self.nodes.len()
    }

    /// Whether the graph holds no nodes at all.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }
}

impl GraphSource for MemorySource {
    fn node(&self, id: &str) -> Result<Option<Node>, SourceError> {
        Ok(self.nodes.get(id).cloned())
    }
}

#[cfg(test)]
mod tests {
    use super::{GraphSource, MemorySource, Node};
    use crate::{Refusal, Requirement, Tokens};

    fn node(id: &str, children: &[&str]) -> Node {
        Node::new(id, Tokens::new(1), Requirement::Optional, children).expect("a node")
    }

    #[test]
    fn a_graph_answer_is_the_node_or_absence() {
        let source = MemorySource::new([node("a", &["b"]), node("b", &[])]).expect("a graph");
        let a = source.node("a").expect("a read").expect("a node named a");
        assert_eq!(a.id().as_str(), "a");
        assert_eq!(a.children().len(), 1);
        assert!(source.node("c").expect("a read").is_none());
        assert_eq!(source.len(), 2);
        assert!(!source.is_empty());
    }

    #[test]
    fn two_nodes_with_one_identifier_are_refused_at_construction() {
        let refused = MemorySource::new([node("a", &[]), node("a", &[])]);
        assert_eq!(
            refused.expect_err("a duplicate").code(),
            Refusal::DuplicateNode {
                id: crate::NodeId::new("a").expect("an identifier")
            }
            .code()
        );
    }

    #[test]
    fn an_empty_child_identifier_is_refused_at_construction() {
        let refused = Node::new("a", Tokens::new(1), Requirement::Optional, &[""]);
        assert_eq!(refused.expect_err("an empty id").code(), "empty_node_id");
    }
}
