//! Bounded dependency-graph expansion under a token budget, plus a pointer table for lazy loading.
//!
//! A context is compiled by walking a dependency graph from a root. Each node is one unit of context
//! with a token cost and a list of children, which are the things it depends on. The walk stops at a
//! declared token budget rather than at the end of the graph, so what a caller gets back is a
//! bounded selection plus a statement of what it could pull later.
//!
//! # The traversal rule, stated
//!
//! Expansion is **pre-order depth-first from the root, visiting each node's children in ascending
//! byte order of [`NodeId`]**. The order a [`GraphSource`] happens to return children in is never
//! used, so the same graph and the same budget produce the same selection, in the same order,
//! whatever order the source answers with. That is the promise [`compile`] makes, and the
//! determinism tests keep it by building one graph twice in two child orders and comparing the two
//! results field for field.
//!
//! A node reached by two paths is included once, at the first position the rule reaches it, and its
//! subtree is walked there. So a diamond in the graph does not pay for its shared node twice, and
//! does not put it in the selection twice either.
//!
//! # Deferred, or refused: the distinction the crate exists for
//!
//! Every node declares a [`Requirement`] of its own, and that declaration decides what happens when
//! the node does not fit the budget left at the moment the walk reaches it:
//!
//! * [`Requirement::Optional`] and it does not fit: the node is **deferred**. It is not included, the
//!   walk does not descend into it, and it is listed in the pointer table with its cost. This is the
//!   lazy-loading design working: nothing was dropped, the caller knows the node exists, what it
//!   would cost and how to pull it.
//! * [`Requirement::Required`] and it does not fit: the compile is **refused** with
//!   [`Refusal::RequiredOverBudget`]. Not truncated, not skipped, and not a selection with a hole in
//!   it: no [`Compiled`] is returned at all. A context that is missing something it declared it
//!   cannot run without is not a smaller context, it is a wrong one.
//!
//! A deferred node is not decided, and the walk does not descend into it, so a required node under a
//! deferred parent is not a refusal yet: its cost was read during validation, but the walk never
//! reached it, and a node the walk does not reach is not being dropped from anything. It becomes a
//! refusal when the pointer is pulled and the walk does reach it. A caller that needs to know in
//! advance should compile with the budget it intends to load under, not with a smaller one.
//!
//! # A cycle is refused, and the budget does not get to hide one
//!
//! Compilation validates the graph reachable from the root before it spends a single token: every
//! reachable node is read once, and a cycle is [`Refusal::Cycle`] carrying the path that closes it.
//! The check is budget-independent on purpose. Detecting a cycle only among the nodes the budget
//! happened to reach would mean a graph is well-formed at a small budget and refused at a large one,
//! which is exactly the sort of thing a reviewer finds out in production.
//!
//! The cost of that ordering is stated rather than hidden: validation reads the whole reachable
//! graph, including the part this budget defers, so a compile touches every node that can be reached
//! even when it includes few of them. What it saves the caller is a walk of its own: the pointer
//! table names the frontier directly, and a pointer is enough to pull a deferred node, because that
//! node can be compiled as a root in its own right under a budget of its own.
//!
//! # The pointer table
//!
//! [`Compiled::pointers`] lists the frontier: nodes that are one edge from an included node and were
//! not included, in ascending [`NodeId`] order, one entry each. It is a frontier and not a closure,
//! deliberately - a deferred node's own children are not listed, because the walk never descended
//! into it, and listing them would be the expansion this crate just declined to do.
//!
//! # No ambient authority
//!
//! The graph arrives behind [`GraphSource`], a trait this crate declares and takes an implementation
//! of. Nothing here opens a file, a socket, the environment or a clock, so a compile is a pure
//! function of the graph and the budget, and the same run happens under qemu on arm64 as on x86_64.
//! [`MemorySource`] is the in-memory implementation the tests use; it validates nothing beyond a
//! duplicate identifier, because a source that quietly repaired what it held would hide the graph a
//! caller has to know about.
//!
//! # Costs are tokens, and this crate does not estimate them
//!
//! A [`Tokens`] value is a number somebody else measured against a particular model and tokeniser.
//! Nothing here converts characters to tokens or scales an estimate: a budget that is wrong about
//! what a node costs is a number no amount of arithmetic in this crate can fix, and guessing would
//! make the refusal depend on a constant instead of on the graph.
//!
//! ```
//! use context_compile::{Budget, MemorySource, Node, NodeId, Requirement, Tokens, compile};
//!
//! let source = MemorySource::new([
//!     Node::new("summary", Tokens::new(40), Requirement::Required, &["facts"]).expect("a node"),
//!     Node::new("facts", Tokens::new(60), Requirement::Optional, &["appendix"]).expect("a node"),
//!     Node::new("appendix", Tokens::new(500), Requirement::Optional, &[]).expect("a node"),
//! ])
//! .expect("a graph");
//!
//! let root = NodeId::new("summary").expect("an identifier");
//! let compiled = compile(&source, &root, Budget::new(120)).expect("a compile");
//!
//! assert_eq!(compiled.included().len(), 2);
//! assert_eq!(compiled.used(), Tokens::new(100));
//! assert_eq!(compiled.pointers().len(), 1);
//! assert_eq!(compiled.pointers()[0].id().as_str(), "appendix");
//! ```

#![deny(missing_docs)]

use std::fmt;

pub mod compile;
pub mod graph;

pub use compile::{Compiled, Included, Pointer, compile};
pub use graph::{GraphSource, MemorySource, Node, SourceError};

/// The name of a node in the graph.
///
/// Opaque on purpose, and compared byte for byte: the crate sorts identifiers to get a stable
/// traversal order, so `"10"` sorts before `"9"` and `"Facts"` before `"facts"`. Normalising case or
/// numbers here would be the crate deciding that two nodes a source named differently are one node,
/// which is the source's decision to make and not this crate's.
///
/// An identifier that is empty or whitespace only is [`Refusal::EmptyNodeId`] rather than a name,
/// because a node nothing can name cannot be cited in a pointer table, compared for a cycle, or
/// asked for again.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct NodeId(String);

impl NodeId {
    /// The identifier spelled `id`.
    ///
    /// # Errors
    ///
    /// [`Refusal::EmptyNodeId`] when `id` is empty or whitespace only.
    pub fn new(id: impl Into<String>) -> Result<Self, Refusal> {
        let id = id.into();
        if id.trim().is_empty() {
            return Err(Refusal::EmptyNodeId);
        }
        Ok(Self(id))
    }

    /// The identifier as written.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for NodeId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// So a map keyed by [`NodeId`] can be read with the `&str` a [`GraphSource`] is asked with.
///
/// The ordering has to agree with the identifier's own, and it does: [`NodeId`] orders by the bytes
/// of the string it holds, which is exactly how `str` orders. A source implementation that keeps a
/// keyed index therefore gets the same answer from `get(id)` as from a walk.
impl std::borrow::Borrow<str> for NodeId {
    fn borrow(&self) -> &str {
        &self.0
    }
}

/// A number of tokens.
///
/// The crate's unit for both a node's cost and a selection's total, so that a cost and a ceiling
/// cannot be swapped without the compiler noticing. Where the number came from - a tokeniser, a
/// provider's usage report, a measurement - is the caller's business and is not recorded here.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct Tokens(u64);

impl Tokens {
    /// Nothing at all. A node that costs nothing fits every budget, including a budget of zero.
    pub const ZERO: Self = Self(0);

    /// `tokens` tokens.
    #[must_use]
    pub const fn new(tokens: u64) -> Self {
        Self(tokens)
    }

    /// The number, for a caller that logs it or adds it to a bill.
    #[must_use]
    pub const fn value(self) -> u64 {
        self.0
    }
}

impl fmt::Display for Tokens {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.0 == 1 {
            f.write_str("1 token")
        } else {
            write!(f, "{} tokens", self.0)
        }
    }
}

/// The ceiling on what a compile may include.
///
/// There is no default and no builder that supplies one: the number is a decision about the model
/// that will read the context, and a library that guessed it would be guessing about somebody else's
/// window. A budget of zero is allowed and means what it says - nothing with a cost is admitted, so
/// an optional root is deferred and a required one is refused. It is not refused at construction,
/// because "compile nothing" is a question with a well-defined answer, unlike "compile an unbounded
/// amount".
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Budget(Tokens);

impl Budget {
    /// A ceiling of `tokens` tokens.
    #[must_use]
    pub const fn new(tokens: u64) -> Self {
        Self(Tokens::new(tokens))
    }

    /// The ceiling.
    #[must_use]
    pub const fn capacity(self) -> Tokens {
        self.0
    }

    /// What is left of the budget after `used` has been included.
    ///
    /// Saturating rather than wrapping or panicking: a caller that reports more used than the budget
    /// allowed has already broken the invariant, and zero remaining is the reading that refuses
    /// everything afterwards instead of admitting nodes on a wrapped-around number.
    #[must_use]
    pub const fn remaining(self, used: Tokens) -> Tokens {
        Tokens::new(self.0.value().saturating_sub(used.value()))
    }
}

impl fmt::Display for Budget {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "budget of {0}", self.0)
    }
}

/// Whether a node must be in the selection, or may be deferred.
///
/// Declared per node by the source rather than per compile, because it is a fact about the node:
/// the instruction a context is compiled to satisfy is required and the appendix behind it is not,
/// and only the source knows which is which. The root is not special - its own declaration decides
/// what happens when it does not fit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Requirement {
    /// Must be included. Not fitting the budget refuses the compile.
    Required,
    /// May be deferred. Not fitting the budget puts it in the pointer table.
    Optional,
}

impl Requirement {
    /// The contract spelling, for a log line or a receipt.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Required => "required",
            Self::Optional => "optional",
        }
    }

    /// Whether this node must be included.
    #[must_use]
    pub const fn is_required(self) -> bool {
        matches!(self, Self::Required)
    }
}

impl fmt::Display for Requirement {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Why a compile was not answered.
///
/// Every variant carries a stable [`code`](Self::code): a refusal is consumed by a caller that has
/// to route it - widen the budget, fix the graph, page somebody - and a code that moves between
/// releases is a routing table that silently stops working. A new refusal gets a new code; none is
/// renamed.
///
/// A refusal is never a partial answer. `Err` means no selection and no pointer table were
/// produced, so a caller cannot mistake a refused compile for a small one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// A node was named with an empty or whitespace-only identifier.
    EmptyNodeId,
    /// A source was handed two nodes with the same identifier.
    DuplicateNode {
        /// The identifier that appeared twice.
        id: NodeId,
    },
    /// The root named by the caller is not in the graph.
    UnknownRoot {
        /// The identifier that was asked for.
        root: NodeId,
    },
    /// A node's child is not in the graph, so the dependency cannot be costed.
    UnknownChild {
        /// The node that named the child.
        parent: NodeId,
        /// The identifier that could not be read.
        child: NodeId,
    },
    /// The graph reachable from the root contains a cycle.
    Cycle {
        /// The node the walk reached a second time, which closes the cycle.
        node: NodeId,
        /// The cycle: `node`'s first occurrence in the traversal path, through to `node` again.
        path: Vec<NodeId>,
    },
    /// A node that must be included does not fit the budget left when the walk reached it.
    RequiredOverBudget {
        /// The required node.
        node: NodeId,
        /// What including it would have cost.
        cost: Tokens,
        /// What was left of the budget at that moment.
        remaining: Tokens,
    },
    /// The source could not be read.
    Source(SourceError),
}

impl Refusal {
    /// A stable code for this refusal.
    ///
    /// A consumer routes on this string and a log line carries it. It does not change between
    /// releases of a minor version.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::EmptyNodeId => "empty_node_id",
            Self::DuplicateNode { .. } => "duplicate_node",
            Self::UnknownRoot { .. } => "unknown_root",
            Self::UnknownChild { .. } => "unknown_child",
            Self::Cycle { .. } => "cycle",
            Self::RequiredOverBudget { .. } => "required_over_budget",
            Self::Source(_) => "source_failure",
        }
    }
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyNodeId => f.write_str("a node identifier is empty or whitespace only"),
            Self::DuplicateNode { id } => {
                write!(f, "the graph holds more than one node named {id}")
            }
            Self::UnknownRoot { root } => write!(f, "the root {root} is not in the graph"),
            Self::UnknownChild { parent, child } => {
                write!(
                    f,
                    "the node {parent} depends on {child}, which is not in the graph"
                )
            }
            Self::Cycle { node, path } => {
                let mut trail = String::new();
                for (index, step) in path.iter().enumerate() {
                    if index > 0 {
                        trail.push_str(" -> ");
                    }
                    trail.push_str(step.as_str());
                }
                write!(f, "the graph has a cycle through {node}: {trail}")
            }
            Self::RequiredOverBudget {
                node,
                cost,
                remaining,
            } => write!(
                f,
                "the required node {node} costs {cost} but only {remaining} of the budget is left",
            ),
            Self::Source(error) => write!(f, "the graph source could not be read: {error}"),
        }
    }
}

impl std::error::Error for Refusal {}

impl From<SourceError> for Refusal {
    fn from(error: SourceError) -> Self {
        Self::Source(error)
    }
}

#[cfg(test)]
mod tests {
    use super::{Budget, NodeId, Refusal, Requirement, Tokens};

    #[test]
    fn an_empty_identifier_is_refused() {
        assert_eq!(
            NodeId::new("").expect_err("an empty id").code(),
            "empty_node_id"
        );
        assert_eq!(
            NodeId::new("  \t").expect_err("a blank id").code(),
            "empty_node_id"
        );
    }

    #[test]
    fn identifiers_sort_as_bytes_and_are_never_normalised() {
        let mut ids: Vec<NodeId> = ["b", "A", "a", "B"]
            .iter()
            .map(|id| NodeId::new(*id).expect("an identifier"))
            .collect();
        ids.sort();
        let spelled: Vec<&str> = ids.iter().map(NodeId::as_str).collect();
        assert_eq!(spelled, vec!["A", "B", "a", "b"]);
    }

    #[test]
    fn a_zero_budget_has_no_room_at_all() {
        let budget = Budget::new(0);
        assert_eq!(budget.capacity(), Tokens::ZERO);
        assert_eq!(budget.remaining(Tokens::ZERO), Tokens::ZERO);
    }

    #[test]
    fn remaining_is_measured_against_what_was_used() {
        let budget = Budget::new(100);
        assert_eq!(budget.remaining(Tokens::new(60)), Tokens::new(40));
        // A used amount past the ceiling reports zero rather than wrapping around.
        assert_eq!(budget.remaining(Tokens::new(140)), Tokens::ZERO);
    }

    #[test]
    fn the_two_requirements_spell_themselves() {
        assert_eq!(Requirement::Required.as_str(), "required");
        assert_eq!(Requirement::Optional.as_str(), "optional");
        assert!(Requirement::Required.is_required());
        assert!(!Requirement::Optional.is_required());
    }

    #[test]
    fn every_refusal_has_a_code_and_a_readable_message() {
        let refusals = [
            Refusal::EmptyNodeId,
            Refusal::DuplicateNode {
                id: NodeId::new("a").expect("an identifier"),
            },
            Refusal::UnknownRoot {
                root: NodeId::new("a").expect("an identifier"),
            },
            Refusal::UnknownChild {
                parent: NodeId::new("a").expect("an identifier"),
                child: NodeId::new("b").expect("an identifier"),
            },
            Refusal::Cycle {
                node: NodeId::new("a").expect("an identifier"),
                path: vec![NodeId::new("a").expect("an identifier")],
            },
            Refusal::RequiredOverBudget {
                node: NodeId::new("a").expect("an identifier"),
                cost: Tokens::new(10),
                remaining: Tokens::new(1),
            },
        ];
        for refusal in refusals {
            assert!(!refusal.code().is_empty());
            assert!(!refusal.to_string().is_empty());
        }
    }
}
