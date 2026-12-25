# diverge-tools

The Diverge toolkit: reusable logic extracted from HAL-fm as Apache-2.0 Rust crates.

Each crate carries **pure logic only** — no OpenBao built-ins, no estate wiring, no HAL-fm organ
names. HAL-fm is one deployment of these tools, behind the adapter seams; an independent operator
plugs in local files, Keyman, or their own custody layer and gets the same behaviour.

## Branches and gates

| Branch | Meaning |
|---|---|
| `story/<n>-<slug>` | one story in progress. Pushed by the lane that holds it. |
| `working` | graded work. G1: a reviewer verdict, then a merge by the gate identity. |
| `main` | promoted. G2: sprint batch, promotion reviewer **and** the owner's second key. |

A reviewer is never the author, and an approval stops counting the moment newer commits land.

## The track contract

Read [`CONTRIBUTING.md`](CONTRIBUTING.md) before opening a crate. The short version:

- one crate per tool; traits declared in-crate so composition happens at the edges;
- ported tests keep the same behaviour as the source, and say which source test they are;
- golden vectors are required for anything that produces bytes a signature covers;
- identifiers go through the naming profile, never as literals;
- the leak scan and the naming check are part of the gate, not a follow-up.

## Standing rule

Nothing is published, pushed to a public remote, or filed as an issue between 09:00 and 17:00 ET.
Queue it and release outside those hours.
