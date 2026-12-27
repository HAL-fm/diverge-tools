//! The two questions: may this link be written, and how deep is this node.
//!
//! Both walk the same rule upward from a node, one row at a time, stopping at the first node they
//! have already seen, at the first row the chain does not hold, or one step past the declared
//! limit. The difference between them is where the walk starts and what it counts:
//!
//! * [`would_cycle`] starts at the **proposed parent** and counts every node it visits, including
//!   that parent. So the count it answers with is the depth the node would have once the link is
//!   written, and the shared bound means a link is refused exactly when the node it would produce
//!   is deeper than the limit.
//! * [`depth`] starts at the node's **recorded parent** and counts ancestors. A root is zero.
//!
//! # Why the seen set starts with the node
//!
//! The set of nodes already seen is seeded with the node being re-parented, before the walk takes
//! its first step. That single decision is what makes a proposed parent that is a **descendant** of
//! the node a cycle: the walk climbs from the descendant and meets the node again, which is the
//! definition of the node becoming its own ancestor. Seeding the set with the parent instead, or
//! with nothing, would let exactly that link through - the case the reference's fixture pins
//! (`1 -> 3` where `3` is already a grandchild of `1`).
//!
//! # Why the walk is a loop
//!
//! A chain's length is somebody else's data. A cycle of a million nodes is a legal thing for a
//! store to hold after a bug, and a recursive walk of it would be a stack overflow - a crash in the
//! editor that was only trying to refuse a write. The loop carries its own state in the seen set,
//! so a hostile chain costs heap proportional to the limit and never the process's stack.
//!
//! # Why the counter is checked
//!
//! Every step adds one to a `u64` and compares it with the limit. `checked_add` is used rather than
//! an unchecked add because a caller may pass `MaxDepth::new(u64::MAX)`, and an overflow there
//! would wrap the counter to zero and let the walk run forever. A counter that cannot be
//! incremented is already past every limit a caller could have declared, so it is reported as
//! [`Refusal::TooDeep`].

use std::collections::BTreeSet;

use crate::{Chain, MaxDepth, NodeId, Record, Refusal};

/// What a link check decided, with the count it decided on.
///
/// [`Verdict::Cyclic`] is an answer and not a refusal: the store is consistent, and the one thing
/// that must not happen is this write. The refusals in [`crate::Refusal`] are the other channel,
/// for the cases where the walk could not finish - a chain that repeats, a row that is missing, a
/// chain that is too long. A caller that treats a refusal as "no cycle" has the reference's bug.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    /// The link may be written.
    Acyclic {
        /// The depth the node will have once the link is written, which is the number of nodes the
        /// walk visited: the proposed parent and every ancestor above it. Zero when no parent was
        /// proposed.
        visited: u64,
    },
    /// The link must not be written: it would make the node its own ancestor.
    Cyclic {
        /// The node that closes the cycle, which is always the node being re-parented - the walk
        /// was seeded with it, so meeting it again means the proposed parent is below it.
        node: NodeId,
        /// How many nodes the walk visited before it closed the cycle.
        visited: u64,
    },
}

impl Verdict {
    /// Whether the link must be refused.
    #[must_use]
    pub const fn is_cyclic(self) -> bool {
        matches!(self, Self::Cyclic { .. })
    }

    /// How many nodes the walk visited.
    #[must_use]
    pub const fn visited(self) -> u64 {
        match self {
            Self::Acyclic { visited } | Self::Cyclic { visited, .. } => visited,
        }
    }

    /// The node that closes the cycle, when there is one.
    #[must_use]
    pub const fn node(self) -> Option<NodeId> {
        match self {
            Self::Cyclic { node, .. } => Some(node),
            Self::Acyclic { .. } => None,
        }
    }
}

/// Would setting `node`'s parent to `parent` make `node` its own ancestor?
///
/// `Ok(Verdict::Acyclic)` means the link can be written, `Ok(Verdict::Cyclic)` means it must not
/// be, and `Err` means the question could not be answered about this chain. No proposed parent is
/// never a cycle: a root has nothing above it, so nothing can close around it.
///
/// # Errors
///
/// [`Refusal::ParentUnknown`] when the proposed parent, or an ancestor of it, is not a row in the
/// chain - the reference read that as a root and allowed the write, and this crate does not;
/// [`Refusal::NodeCycle`] when the stored chain already repeats a node that is not `node`;
/// [`Refusal::TooDeep`] when the walk would visit more nodes than `limit` allows.
///
/// # The boundary
///
/// With the chain `{i: i - 1}` and the default limit, a proposed parent at 62 or 63 is allowed (63
/// or 64 nodes visited) and one at 64 or 65 is refused (65 or 66 visited) - and the count the
/// refusal carries stops on the sixty-fifth node in both cases, because the walk does not measure a
/// chain it has already refused.
///
/// ```
/// # fn main() -> Result<(), lineage_acyclic::Refusal> {
/// use lineage_acyclic::{Chain, MaxDepth, NodeId, would_cycle};
///
/// let chain = Chain::new([(NodeId::new(1), None), (NodeId::new(2), Some(NodeId::new(1)))])?;
///
/// // A node proposed as its own parent is a cycle, and the walk says so on its first step.
/// let self_parent = would_cycle(&chain, NodeId::new(2), Some(NodeId::new(2)), MaxDepth::DEFAULT)?;
/// assert!(self_parent.is_cyclic());
/// assert_eq!(self_parent.visited(), 1);
///
/// // A real parent gives the depth the node would have.
/// let linked = would_cycle(&chain, NodeId::new(9), Some(NodeId::new(2)), MaxDepth::DEFAULT)?;
/// assert!(!linked.is_cyclic());
/// assert_eq!(linked.visited(), 2);
/// # Ok(())
/// # }
/// ```
pub fn would_cycle(
    chain: &Chain,
    node: NodeId,
    parent: Option<NodeId>,
    limit: MaxDepth,
) -> Result<Verdict, Refusal> {
    let Some(parent) = parent else {
        return Ok(Verdict::Acyclic { visited: 0 });
    };
    // The walk below would catch this too - the seen set holds `node` - but naming the case keeps
    // the count honest: one node was visited.
    if parent == node {
        return Ok(Verdict::Cyclic { node, visited: 1 });
    }

    let mut seen: BTreeSet<NodeId> = BTreeSet::new();
    seen.insert(node);
    let mut cursor = parent;
    let mut visited: u64 = 0;

    loop {
        if seen.contains(&cursor) {
            // Seeded with `node`, so a repeat of anything else is a cycle that was already stored.
            return if cursor == node {
                Ok(Verdict::Cyclic { node, visited })
            } else {
                Err(Refusal::NodeCycle {
                    node: cursor,
                    visited,
                })
            };
        }
        seen.insert(cursor);
        visited = match visited.checked_add(1) {
            Some(next) => next,
            // Past every limit a caller could declare: the counter cannot say how deep this is.
            None => return Err(Refusal::TooDeep { visited, limit }),
        };
        if visited > limit.value() {
            return Err(Refusal::TooDeep { visited, limit });
        }
        match chain.record(cursor) {
            Record::Parent(next) => cursor = next,
            Record::NoParent => return Ok(Verdict::Acyclic { visited }),
            Record::Unrecorded => return Err(Refusal::ParentUnknown { parent: cursor }),
        }
    }
}

/// How many ancestors sit above `node`.
///
/// A root is zero, and so is a node the chain holds no row for: a depth question is about the node
/// itself, and a node no store has heard of has no recorded ancestors. That is the one place this
/// crate reads absence as zero, and it is not the same question as a link check - there, a missing
/// parent is a reference that failed to resolve and is refused.
///
/// # Errors
///
/// [`Refusal::NodeCycle`] when the chain repeats a node at or above `node`, which is the same
/// refusal [`would_cycle`] gives for the same chain; [`Refusal::ParentUnknown`] when an ancestor is
/// not a row in the chain; [`Refusal::TooDeep`] when more than `limit` ancestors would be counted.
///
/// # The boundary
///
/// The bound is the link check's: at most `limit` nodes may be visited, and each ancestor is one
/// visit. So with the default limit a node with 64 ancestors answers 64 and a node with 65 is
/// [`Refusal::TooDeep`] - exactly the nodes a link check would let in, which is what makes the two
/// functions agree about a chain that sits on the boundary.
///
/// ```
/// # fn main() -> Result<(), lineage_acyclic::Refusal> {
/// use lineage_acyclic::{Chain, MaxDepth, NodeId, depth};
///
/// let chain = Chain::new([
///     (NodeId::new(1), None),
///     (NodeId::new(2), Some(NodeId::new(1))),
///     (NodeId::new(3), Some(NodeId::new(2))),
/// ])?;
///
/// assert_eq!(depth(&chain, NodeId::new(3), MaxDepth::DEFAULT)?, 2);
/// assert_eq!(depth(&chain, NodeId::new(1), MaxDepth::DEFAULT)?, 0);
/// # Ok(())
/// # }
/// ```
pub fn depth(chain: &Chain, node: NodeId, limit: MaxDepth) -> Result<u64, Refusal> {
    let mut cursor = match chain.record(node) {
        Record::Parent(parent) => parent,
        // A root, or a node the chain does not hold: either way nothing sits above it.
        Record::NoParent | Record::Unrecorded => return Ok(0),
    };

    let mut seen: BTreeSet<NodeId> = BTreeSet::new();
    seen.insert(node);
    let mut ancestors: u64 = 0;

    loop {
        if seen.contains(&cursor) {
            return Err(Refusal::NodeCycle {
                node: cursor,
                visited: ancestors,
            });
        }
        seen.insert(cursor);
        ancestors = match ancestors.checked_add(1) {
            Some(next) => next,
            None => {
                return Err(Refusal::TooDeep {
                    visited: ancestors,
                    limit,
                });
            }
        };
        if ancestors > limit.value() {
            return Err(Refusal::TooDeep {
                visited: ancestors,
                limit,
            });
        }
        match chain.record(cursor) {
            Record::Parent(next) => cursor = next,
            Record::NoParent => return Ok(ancestors),
            Record::Unrecorded => return Err(Refusal::ParentUnknown { parent: cursor }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{depth, would_cycle};
    use crate::{Chain, MaxDepth, NodeId, Refusal, Verdict};

    fn chain(links: &[(u64, Option<u64>)]) -> Chain {
        Chain::new(
            links
                .iter()
                .map(|(node, parent)| (NodeId::new(*node), parent.map(NodeId::new))),
        )
        .expect("a chain")
    }

    fn id(value: u64) -> NodeId {
        NodeId::new(value)
    }

    /// The chain with one more row, for comparing a verdict with the depth it produces.
    fn with_link(chain: &Chain, node: NodeId, parent: Option<NodeId>) -> Chain {
        let mut rows: Vec<(NodeId, Option<NodeId>)> = chain
            .nodes()
            .map(|held| (held, chain.record(held).parent()))
            .collect();
        rows.push((node, parent));
        Chain::new(rows).expect("a chain")
    }

    #[test]
    fn a_verdict_carries_its_count_and_its_node() {
        let allowed = Verdict::Acyclic { visited: 2 };
        assert!(!allowed.is_cyclic());
        assert_eq!(allowed.visited(), 2);
        assert_eq!(allowed.node(), None);

        let refused = Verdict::Cyclic {
            node: id(5),
            visited: 3,
        };
        assert!(refused.is_cyclic());
        assert_eq!(refused.visited(), 3);
        assert_eq!(refused.node(), Some(id(5)));
    }

    #[test]
    fn the_visited_count_is_the_depth_the_node_would_have() {
        // The two functions are two views of one walk: writing the link and asking for the depth
        // afterwards must not disagree, or a caller could be told a link is fine and then be told
        // the node it produced is too deep.
        let chain = chain(&[(1, None), (2, Some(1)), (3, Some(2))]);
        for parent in 1..=3u64 {
            let verdict =
                would_cycle(&chain, id(9), Some(id(parent)), MaxDepth::DEFAULT).expect("a verdict");
            let after = with_link(&chain, id(9), Some(id(parent)));
            assert_eq!(
                depth(&after, id(9), MaxDepth::DEFAULT).expect("a depth"),
                verdict.visited()
            );
        }
    }

    #[test]
    fn a_link_with_no_parent_visits_nothing() {
        let chain = chain(&[(1, None)]);
        let verdict = would_cycle(&chain, id(1), None, MaxDepth::new(0)).expect("a verdict");
        assert_eq!(verdict, Verdict::Acyclic { visited: 0 });
        assert_eq!(verdict.visited(), 0);
    }

    #[test]
    fn a_limit_of_zero_refuses_the_first_step() {
        let chain = chain(&[(1, None)]);
        let refused = would_cycle(&chain, id(9), Some(id(1)), MaxDepth::new(0));
        assert_eq!(
            refused.expect_err("a limit of zero"),
            Refusal::TooDeep {
                visited: 1,
                limit: MaxDepth::new(0)
            }
        );
        // A root is still depth zero under a limit of zero: nothing was visited.
        assert_eq!(depth(&chain, id(1), MaxDepth::new(0)).expect("a depth"), 0);
    }

    #[test]
    fn a_stored_cycle_is_reported_with_its_count() {
        // 1's parent is 3, so 4 -> 3 -> 2 -> 1 -> 3 repeats 3. The subject is not in the loop, so
        // this is the store being wrong rather than the link.
        let cyclic = chain(&[(1, Some(3)), (2, Some(1)), (3, Some(2)), (4, Some(3))]);
        let from_link = would_cycle(&cyclic, id(9), Some(id(4)), MaxDepth::DEFAULT)
            .expect_err("a stored cycle");
        let from_depth = depth(&cyclic, id(4), MaxDepth::DEFAULT).expect_err("a stored cycle");
        assert_eq!(from_link.code(), "node-cycle");
        assert_eq!(from_link.code(), from_depth.code());
        assert_eq!(
            from_link,
            Refusal::NodeCycle {
                node: id(3),
                visited: 4
            }
        );
        // The counts differ because the two walks start in different places - the link check
        // starts at the proposed parent, the depth at the node's own parent - and both stop at the
        // same repeated node, which is what makes this one fault.
        assert_eq!(
            from_depth,
            Refusal::NodeCycle {
                node: id(3),
                visited: 3
            }
        );
    }
}
