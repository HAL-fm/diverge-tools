//! A parent-chain check that runs before a write.
//!
//! A node in a parent chain points at one parent, or at nothing when it is a root. The rule this
//! crate answers is the acyclic one: a write that sets a node's parent must not make that node its
//! own ancestor, and the chain above it must not run deeper than a maximum the caller declares.
//! A database enforces the same rule with a trigger; this crate answers the question before the
//! write, so an editor refuses without a round trip to the store.
//!
//! Two functions, and one shape they both answer with: [`would_cycle`] for the link about to be
//! written, and [`depth`] for a node's ancestor count.
//!
//! # The answers, and what each one means
//!
//! `would_cycle` has three outcomes because there are three different things to tell a caller:
//!
//! * [`Verdict::Acyclic`] - the link can be written. Its `visited` count is the depth the node will
//!   have once the link is written, so a caller does not have to ask a second question.
//! * [`Verdict::Cyclic`] - this link is refused: the node would become its own ancestor. The store
//!   is fine, the proposed link is not.
//! * `Err(Refusal::NodeCycle)` - the **store** is already wrong. The walk met a node it had seen
//!   before, and that node is not the one being re-parented, so the repeat was there before this
//!   link was proposed. Declining the link does not repair anything, which is why this is a refusal
//!   and not a verdict: a bad link and a bad store are different repairs.
//!
//! [`Refusal::ParentUnknown`] is the third store fault: the proposed parent, or an ancestor of it,
//! is not a row in the chain. A missing row is not evidence of a valid link. The reference this
//! crate ports treated a missing row as a root and allowed the write; that is the first of the
//! deviations from its behaviour, and it is stated under [`Refusal::ParentUnknown`].
//!
//! [`Refusal::TooDeep`] is the boundary, and both functions apply the same one: a walk that would
//! visit more than [`MaxDepth`] nodes is refused rather than followed. Counting that boundary from
//! the reference's own numbers: with the chain `{i: i - 1}`, a proposed parent at 62 or 63 is
//! allowed (63 or 64 nodes visited) and one at 64 or 65 is refused (65 or 66 visited), so exactly
//! 64 visited nodes are allowed and 65 are refused. [`MaxDepth::DEFAULT`] is 64; a caller whose own
//! store declares a different limit passes its own.
//!
//! # A cycle already in the store reads the same from both functions
//!
//! Both functions walk the same rule and stop at the first node they have seen before, so a stored
//! cycle is [`Refusal::NodeCycle`] naming the same node from [`would_cycle`] and from [`depth`].
//! That is deliberate: a caller that cannot tell a corrupt chain from a corrupt link will report the
//! wrong fault to whoever has to fix it.
//!
//! # The walk
//!
//! From the proposed parent upwards, one row at a time, with the nodes already seen kept in a set
//! that starts with the node itself - so a proposed parent that is a descendant of the node is
//! caught on the step that reaches it. The walk is a loop and not a recursion: a chain is as long
//! as somebody's store, a hostile one is longer, and a deep chain should cost heap rather than the
//! process's stack. Every step is one row lookup, the counter is checked arithmetic, and the walk
//! stops at the limit, so the work done is bounded by [`MaxDepth`] and not by the store.
//!
//! # No ambient authority
//!
//! The chain arrives as an argument, [`Chain`], and nothing here opens a file, a socket, the
//! environment or a clock. There is no source trait to implement: a caller that keeps its chain in
//! a database loads the rows it needs into a [`Chain`] and hands it over, which keeps one answer
//! type - `Ok` means the walk finished, `Err` means it did not - instead of two. Every identifier
//! and every count is an integer, so no rendered string is ever compared, sorted or used as an
//! identity, and the chain's own iteration order is the sorted order of its identifiers.
//!
//! ```
//! # fn main() -> Result<(), lineage_acyclic::Refusal> {
//! use lineage_acyclic::{Chain, MaxDepth, NodeId, Verdict, depth, would_cycle};
//!
//! // 1 is a root, 2 is a child of 1, 3 is a child of 2, and 4 is a root of its own.
//! let chain = Chain::new([
//!     (NodeId::new(1), None),
//!     (NodeId::new(2), Some(NodeId::new(1))),
//!     (NodeId::new(3), Some(NodeId::new(2))),
//!     (NodeId::new(4), None),
//! ])?;
//!
//! // A sibling is not a cycle: 4 may be attached under 3.
//! let sibling = would_cycle(&chain, NodeId::new(4), Some(NodeId::new(3)), MaxDepth::DEFAULT)?;
//! assert!(!sibling.is_cyclic());
//! // ... and it lands the node three levels down, which is the count the verdict carries.
//! assert_eq!(sibling.visited(), 3);
//!
//! // Attaching 1 under 3 would make 1 a child of its own grandchild.
//! let through_a_descendant =
//!     would_cycle(&chain, NodeId::new(1), Some(NodeId::new(3)), MaxDepth::DEFAULT)?;
//! assert!(through_a_descendant.is_cyclic());
//!
//! // A parent the chain does not hold is a refusal, not a root.
//! assert_eq!(
//!     would_cycle(&chain, NodeId::new(4), Some(NodeId::new(9)), MaxDepth::DEFAULT),
//!     Err(lineage_acyclic::Refusal::ParentUnknown {
//!         parent: NodeId::new(9)
//!     })
//! );
//!
//! assert_eq!(depth(&chain, NodeId::new(3), MaxDepth::DEFAULT)?, 2);
//! assert_eq!(depth(&chain, NodeId::new(1), MaxDepth::DEFAULT)?, 0);
//! # Ok(())
//! # }
//! ```

#![deny(missing_docs)]

use std::fmt;

pub mod chain;
pub mod check;

pub use chain::{Chain, Record};
pub use check::{Verdict, depth, would_cycle};

/// The name of a node in a parent chain.
///
/// An integer and nothing else, because the identifier a store minted is the identifier this crate
/// compares and counts; there is no parsing, no normalisation and no arithmetic on it. A newtype
/// rather than a bare `u64` so that a node and a [`MaxDepth`] cannot be swapped by a caller that
/// has both in hand, which is the mistake that would silently turn a limit into a subject.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct NodeId(u64);

impl NodeId {
    /// The identifier `value`.
    #[must_use]
    pub const fn new(value: u64) -> Self {
        Self(value)
    }

    /// The number, for a caller that writes it back to its store.
    #[must_use]
    pub const fn value(self) -> u64 {
        self.0
    }
}

impl fmt::Display for NodeId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// The deepest chain a caller will accept, counted as the number of nodes a walk may visit.
///
/// A parameter and not a constant, because the limit belongs to the store that enforces it: the
/// reference this crate ports declared 64 and so does [`MaxDepth::DEFAULT`], but a caller whose own
/// store or trigger declares a different number passes that one and the two agree by construction.
///
/// A limit of zero is defined and means what it says: no walk may visit a node at all, so a link
/// with no proposed parent is allowed (it visits nothing, which is why a root is always writable)
/// and every link with a parent is [`Refusal::TooDeep`] on its first step. It is not refused at
/// construction, because "no ancestors allowed" is a question with an answer, unlike "an unbounded
/// number of them".
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct MaxDepth(u64);

impl MaxDepth {
    /// The reference's limit: 64 nodes visited.
    pub const DEFAULT: Self = Self(64);

    /// A limit of `nodes` visited nodes.
    #[must_use]
    pub const fn new(nodes: u64) -> Self {
        Self(nodes)
    }

    /// The number of nodes a walk may visit.
    #[must_use]
    pub const fn value(self) -> u64 {
        self.0
    }
}

impl fmt::Display for MaxDepth {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "at most {} nodes visited", self.0)
    }
}

/// Why a chain walk did not produce an answer.
///
/// Every variant carries a stable [`code`](Self::code), which a consumer routes on and a log line
/// carries; a code that moves between releases is a routing table that silently stops working.
///
/// The variants are not the same kind of fault, and the two of them that describe the shape of a
/// stored chain say where the walk stopped rather than only that it stopped, because a caller
/// reporting a corrupt store has to say how far in it turned back. [`Refusal::ParentUnknown`] names
/// the missing node instead: that node is the repair, and the distance to it is not.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// The proposed parent, or an ancestor of it, is not a row in the chain.
    ///
    /// # The deviation this variant is
    ///
    /// The reference returned no cycle here, because a row lookup that finds nothing ends the walk
    /// and a walk that ends is a root. So a parent that does not exist and a parent that is a
    /// legitimate root were the same answer, and a proposed link to a missing node was allowed.
    /// A missing row is not evidence of a valid link, so this crate refuses it with a code of its
    /// own rather than reading absence as permission. A caller that wants the reference's leniency
    /// has to load the row first and will then find that the chain holds it.
    ParentUnknown {
        /// The identifier the chain has no row for.
        parent: NodeId,
    },
    /// The stored chain already repeats a node, and that node is not the one being re-parented.
    ///
    /// The link the caller asked about would not create this cycle: the repeat was already there,
    /// among the ancestors of the proposed parent. [`crate::would_cycle`] and [`crate::depth`] both
    /// answer with this variant and the same node, so a corrupt chain is one fault and not two.
    /// The code is `node-cycle`.
    NodeCycle {
        /// The node the walk met a second time.
        node: NodeId,
        /// How many nodes the walk had counted when it turned back.
        visited: u64,
    },
    /// The walk would visit more than the declared maximum.
    ///
    /// Distinct from [`Refusal::NodeCycle`] on purpose: a chain that is merely long is repaired by
    /// shortening it, a chain that repeats is repaired by cutting a link, and a caller that cannot
    /// tell them apart pages the wrong person. The code is `lineage-too-deep`, kept from the
    /// reference; the database trigger that enforces the same rule reports this case with its cycle
    /// code instead, so an operator reading both logs should expect the difference rather than
    /// treat it as a second fault.
    TooDeep {
        /// The number of nodes the walk would have visited.
        visited: u64,
        /// The limit it passed.
        limit: MaxDepth,
    },
    /// The chain was handed two rows for one node.
    ///
    /// There is no reading of the chain in which this is fine: two rows make every later answer
    /// about that node ambiguous, and which row won would depend on the order they arrived in.
    DuplicateNode {
        /// The identifier that appeared twice.
        node: NodeId,
    },
}

impl Refusal {
    /// A stable code for this refusal.
    ///
    /// A consumer routes on this string and a log line carries it. It does not change between
    /// releases of a minor version.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::ParentUnknown { .. } => "parent-unknown",
            Self::NodeCycle { .. } => "node-cycle",
            Self::TooDeep { .. } => "lineage-too-deep",
            Self::DuplicateNode { .. } => "duplicate-node",
        }
    }
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ParentUnknown { parent } => {
                write!(f, "the chain holds no row for the parent {parent}")
            }
            Self::NodeCycle { node, visited } => write!(
                f,
                "the stored chain repeats the node {node}, {visited} steps into the walk"
            ),
            Self::TooDeep { visited, limit } => {
                write!(
                    f,
                    "the walk would visit {visited} nodes, past the limit of {limit}"
                )
            }
            Self::DuplicateNode { node } => {
                write!(f, "the chain holds more than one row for the node {node}")
            }
        }
    }
}

impl std::error::Error for Refusal {}

#[cfg(test)]
mod tests {
    use super::{Chain, MaxDepth, NodeId, Record, Refusal};

    #[test]
    fn an_identifier_is_the_number_it_was_given() {
        let id = NodeId::new(7);
        assert_eq!(id.value(), 7);
        assert_eq!(id.to_string(), "7");
        assert!(NodeId::new(1) < NodeId::new(2));
    }

    #[test]
    fn the_default_limit_is_the_reference_sixty_four() {
        assert_eq!(MaxDepth::DEFAULT.value(), 64);
        assert_eq!(MaxDepth::new(3).value(), 3);
        assert_eq!(MaxDepth::new(3).to_string(), "at most 3 nodes visited");
    }

    #[test]
    fn every_refusal_has_its_own_code_and_a_readable_message() {
        let refusals = [
            Refusal::ParentUnknown {
                parent: NodeId::new(1),
            },
            Refusal::NodeCycle {
                node: NodeId::new(2),
                visited: 3,
            },
            Refusal::TooDeep {
                visited: 4,
                limit: MaxDepth::DEFAULT,
            },
            Refusal::DuplicateNode {
                node: NodeId::new(5),
            },
        ];
        let codes: Vec<&str> = refusals.iter().map(Refusal::code).collect();
        assert_eq!(
            codes,
            vec![
                "parent-unknown",
                "node-cycle",
                "lineage-too-deep",
                "duplicate-node"
            ]
        );
        for refusal in refusals {
            assert!(!refusal.to_string().is_empty());
        }
    }

    #[test]
    fn the_two_codes_a_long_chain_can_earn_are_distinct() {
        // A long chain and a repeating chain are different repairs, so they are different codes.
        // The database trigger reports both with one cycle code; this crate keeps them apart.
        let long = Refusal::TooDeep {
            visited: 65,
            limit: MaxDepth::DEFAULT,
        };
        let repeats = Refusal::NodeCycle {
            node: NodeId::new(2),
            visited: 3,
        };
        assert_ne!(long.code(), repeats.code());
    }

    #[test]
    fn the_chain_has_three_answers_about_a_node() {
        let chain = Chain::new([
            (NodeId::new(1), None),
            (NodeId::new(2), Some(NodeId::new(1))),
        ])
        .expect("a chain");
        assert_eq!(chain.record(NodeId::new(1)), Record::NoParent);
        assert_eq!(chain.record(NodeId::new(2)), Record::Parent(NodeId::new(1)));
        assert_eq!(chain.record(NodeId::new(3)), Record::Unrecorded);
        assert_eq!(chain.len(), 2);
        assert!(!chain.is_empty());
        assert!(Chain::new([]).expect("an empty chain").is_empty());
    }

    #[test]
    fn two_rows_for_one_node_are_refused_at_construction() {
        let refused = Chain::new([
            (NodeId::new(1), None),
            (NodeId::new(1), Some(NodeId::new(2))),
        ]);
        assert_eq!(
            refused.expect_err("a duplicate row").code(),
            "duplicate-node"
        );
    }

    #[test]
    fn a_chain_iterates_its_nodes_in_sorted_order() {
        // No hash order: the identifiers come back as a number line, whatever order they arrived in.
        let chain = Chain::new([
            (NodeId::new(30), None),
            (NodeId::new(4), None),
            (NodeId::new(200), None),
        ])
        .expect("a chain");
        let spelled: Vec<u64> = chain.nodes().map(NodeId::value).collect();
        assert_eq!(spelled, vec![4, 30, 200]);
    }
}
