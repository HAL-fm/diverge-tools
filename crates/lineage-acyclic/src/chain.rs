//! The chain itself: what a store holds about one node's parent, and nothing else.
//!
//! [`Chain`] is a map from a node to its parent, built once by the caller from whatever its store
//! returns, and read by the two checks in [`crate::check`]. It holds no policy, no limit and no
//! state: the same chain answers the same way every time, which is what lets a check run twice -
//! once in an editor, once in a worker - and give the same answer.
//!
//! # Three answers about a node, not two
//!
//! [`Chain::record`] returns a [`Record`], and the third variant is the point of the type:
//!
//! * [`Record::NoParent`] - the chain holds the node and records no parent. A root, and a link
//!   proposed to it is a real link.
//! * [`Record::Parent`] - the chain holds the node and names its parent, so the walk continues.
//! * [`Record::Unrecorded`] - the chain holds no row for the node at all. This is **not** a root:
//!   nothing is known about the node, and a check that read it as a root would answer "no cycle"
//!   about a link it could not see.
//!
//! A map lookup that returned `Option<Option<NodeId>>` would say the same thing in a type that
//! invites `unwrap_or(None)`, which collapses the last two variants into one and is exactly the
//! mistake the reference made. The enum makes the collapse visible in the code that would do it.
//!
//! # Order
//!
//! The map is ordered by [`NodeId`], so [`Chain::nodes`] iterates in sorted order and two chains
//! built from the same rows in two arrival orders are equal. Nothing in this crate uses hash order,
//! and a caller that publishes what a check looked at gets the same listing every time.

use std::collections::BTreeMap;

use crate::{NodeId, Refusal};

/// What a chain holds about one node.
///
/// Three variants because a store can answer three ways, and the two that look alike - a root and a
/// node nobody has heard of - are the ones a parent check must not confuse.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Record {
    /// The chain holds the node, and it has no parent: a root.
    NoParent,
    /// The chain holds the node and names its parent.
    Parent(NodeId),
    /// The chain holds no row for the node.
    Unrecorded,
}

impl Record {
    /// The parent this record names, when it names one.
    ///
    /// `None` for a root and `None` for an unrecorded node: a caller that has to distinguish them
    /// matches on the record rather than asking this question, which is why the accessor is a
    /// convenience and not the type.
    #[must_use]
    pub const fn parent(self) -> Option<NodeId> {
        match self {
            Self::Parent(parent) => Some(parent),
            Self::NoParent | Self::Unrecorded => None,
        }
    }

    /// Whether the chain holds a row for the node at all.
    #[must_use]
    pub const fn is_recorded(self) -> bool {
        !matches!(self, Self::Unrecorded)
    }
}

/// Every node a store knows about, mapped to its parent.
///
/// Built through [`Chain::new`], which reads the rows once so a check cannot see the chain change
/// under it. A node with no parent is a row whose parent is `None`, and a node with no row is
/// absent: the difference between the two is the whole reason [`Record`] exists.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Chain {
    parents: BTreeMap<NodeId, Option<NodeId>>,
}

impl Chain {
    /// A chain holding `links`, each a node and its parent.
    ///
    /// # Errors
    ///
    /// [`Refusal::DuplicateNode`] when two rows name the same node: which of the two the chain
    /// would answer with would depend on the order they arrived in, and both readings cannot be
    /// right.
    pub fn new(links: impl IntoIterator<Item = (NodeId, Option<NodeId>)>) -> Result<Self, Refusal> {
        let mut parents: BTreeMap<NodeId, Option<NodeId>> = BTreeMap::new();
        for (node, parent) in links {
            if parents.insert(node, parent).is_some() {
                return Err(Refusal::DuplicateNode { node });
            }
        }
        Ok(Self { parents })
    }

    /// What the chain holds about `node`.
    #[must_use]
    pub fn record(&self, node: NodeId) -> Record {
        match self.parents.get(&node) {
            None => Record::Unrecorded,
            Some(None) => Record::NoParent,
            Some(Some(parent)) => Record::Parent(*parent),
        }
    }

    /// How many rows the chain holds.
    #[must_use]
    pub fn len(&self) -> usize {
        self.parents.len()
    }

    /// Whether the chain holds no rows at all.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.parents.is_empty()
    }

    /// The nodes the chain holds, in sorted order.
    pub fn nodes(&self) -> impl Iterator<Item = NodeId> + '_ {
        self.parents.keys().copied()
    }
}

#[cfg(test)]
mod tests {
    use super::{Chain, Record};
    use crate::{NodeId, Refusal};

    fn chain(links: &[(u64, Option<u64>)]) -> Chain {
        Chain::new(
            links
                .iter()
                .map(|(node, parent)| (NodeId::new(*node), parent.map(NodeId::new))),
        )
        .expect("a chain")
    }

    #[test]
    fn a_root_a_parent_and_an_unrecorded_node_are_three_answers() {
        let chain = chain(&[(1, None), (2, Some(1))]);
        assert_eq!(chain.record(NodeId::new(1)), Record::NoParent);
        assert_eq!(chain.record(NodeId::new(2)), Record::Parent(NodeId::new(1)));
        assert_eq!(chain.record(NodeId::new(3)), Record::Unrecorded);
    }

    #[test]
    fn a_record_distinguishes_a_root_from_an_unknown_node() {
        assert!(Record::NoParent.is_recorded());
        assert!(Record::Parent(NodeId::new(1)).is_recorded());
        assert!(!Record::Unrecorded.is_recorded());
        assert_eq!(
            Record::Parent(NodeId::new(1)).parent(),
            Some(NodeId::new(1))
        );
        // The convenience accessor cannot tell these apart, which is why matching on the record is
        // the way to ask.
        assert_eq!(Record::NoParent.parent(), None);
        assert_eq!(Record::Unrecorded.parent(), None);
    }

    #[test]
    fn two_arrival_orders_build_the_same_chain() {
        let forwards = chain(&[(1, None), (2, Some(1)), (3, Some(2))]);
        let backwards = chain(&[(2, Some(1)), (3, Some(2)), (1, None)]);
        assert_eq!(forwards, backwards);
    }

    #[test]
    fn a_duplicate_row_is_refused() {
        let refused = Chain::new([(NodeId::new(1), None), (NodeId::new(1), None)]);
        assert_eq!(
            refused.expect_err("a duplicate row"),
            Refusal::DuplicateNode {
                node: NodeId::new(1)
            }
        );
    }

    #[test]
    fn the_nodes_come_back_sorted() {
        // Sorted by identifier, never by the order the rows arrived in and never by hash.
        let chain = chain(&[(9, None), (3, Some(9)), (40, Some(3))]);
        let nodes: Vec<u64> = chain.nodes().map(NodeId::value).collect();
        assert_eq!(nodes, vec![3, 9, 40]);
        assert_eq!(chain.len(), 3);
    }
}
