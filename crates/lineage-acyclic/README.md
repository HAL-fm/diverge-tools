# lineage-acyclic

A parent-chain check that runs before a write. A node points at one parent or at nothing; this crate
answers whether setting a node's parent would make it its own ancestor, and how deep the chain below
a node runs, against a maximum the caller declares. A store enforces the same rule with a trigger;
this answers before the write, so an editor refuses without a round trip.

## Inputs and outputs

- `Chain::new([(NodeId::new(1), None), (NodeId::new(2), Some(NodeId::new(1)))]) -> Result<Chain, Refusal>`
  - the links, in any order. `Chain::record(NodeId) -> Record` is `NoParent`, `Parent(id)` or
  `Unrecorded`; `nodes()` iterates in sorted identifier order.
- `would_cycle(&Chain, NodeId, Option<NodeId>, MaxDepth) -> Result<Verdict, Refusal>`. `Verdict` is
  `Acyclic { visited }` or `Cyclic { .. }`; `is_cyclic()`, `visited()` and `node()` read it, and
  `visited` is the depth the node will have once the link is written.
- `depth(&Chain, NodeId, MaxDepth) -> Result<u64, Refusal>`.
- `MaxDepth::DEFAULT` is 64 visited nodes; `MaxDepth::new(n)` declares another.

Three outcomes, and the difference is the point. `Acyclic` means write it. `Cyclic` means this link
is refused and the store is fine. `Err(Refusal::NodeCycle)` means the store was already wrong before
this link was proposed, and declining the link repairs nothing.

## Refusal codes

| code | what it means |
|---|---|
| `parent-unknown` | the proposed parent, or an ancestor of it, is not a row in the chain |
| `node-cycle` | the walk met a node it had already seen, and it was not the one being re-parented |
| `lineage-too-deep` | the walk would visit more than `MaxDepth` nodes |
| `duplicate-node` | `Chain::new` was given two rows for one node |

A missing row is not evidence of a valid link: `parent-unknown` is a refusal, not a root. A long
chain and a repeating one carry different codes because they are different repairs.

## Seams the caller supplies

There is none, and that is safe because the crate has nothing to own. The chain arrives as a value
and the limit arrives as an argument; nothing opens a file, a socket, the environment or a clock. A
caller that keeps its chain in a database loads the rows it needs into a `Chain` and hands it over,
which keeps one answer type: `Ok` means the walk finished, `Err` means it did not.

## Example

```rust
fn main() -> Result<(), lineage_acyclic::Refusal> {
use lineage_acyclic::{Chain, MaxDepth, NodeId, Verdict, depth, would_cycle};

// 1 is a root, 2 is a child of 1, 3 is a child of 2, and 4 is a root of its own.
let chain = Chain::new([
    (NodeId::new(1), None),
    (NodeId::new(2), Some(NodeId::new(1))),
    (NodeId::new(3), Some(NodeId::new(2))),
    (NodeId::new(4), None),
])?;

// A sibling is not a cycle: 4 may be attached under 3.
let sibling = would_cycle(&chain, NodeId::new(4), Some(NodeId::new(3)), MaxDepth::DEFAULT)?;
assert!(!sibling.is_cyclic());
// ... and it lands the node three levels down, which is the count the verdict carries.
assert_eq!(sibling.visited(), 3);

// Attaching 1 under 3 would make 1 a child of its own grandchild.
let through_a_descendant =
    would_cycle(&chain, NodeId::new(1), Some(NodeId::new(3)), MaxDepth::DEFAULT)?;
assert!(through_a_descendant.is_cyclic());

// A parent the chain does not hold is a refusal, not a root.
assert_eq!(
    would_cycle(&chain, NodeId::new(4), Some(NodeId::new(9)), MaxDepth::DEFAULT),
    Err(lineage_acyclic::Refusal::ParentUnknown {
        parent: NodeId::new(9)
    })
);

assert_eq!(depth(&chain, NodeId::new(3), MaxDepth::DEFAULT)?, 2);
assert_eq!(depth(&chain, NodeId::new(1), MaxDepth::DEFAULT)?, 0);
Ok(())
}
```
