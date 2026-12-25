# The track contract

Every crate in this workspace is graded against this document. If a story's acceptance criteria and
this contract disagree, the contract wins and the story is wrong.

## 1. The port keeps the source's behaviour, and says so

A ported test that passes is not evidence unless it is the *source's* test. Every test that came from
the source repo cites it in the test name or a comment:

```rust
// ported: neuron tests/test_segment.py::test_budget_denies_over_ceiling
#[test]
fn budget_denies_over_ceiling() { … }
```

Behaviour changes are allowed only where the story names a gotcha to fix. A change with no gotcha
cited is a bug in the port.

## 2. No organ names

Crates carry generic roles — `participant`, `event`, `evidence`, `criterion`, `knowledge`,
`subject.placement`, `procedure`, `step` — with defaults of the form `diverge:<role>:<id>`, and
subject identifiers under `urn:diverge:<platform>:<kind>:<id>`. The estate name at the second index
is the operator's to choose (`Profile::default_profile_for_estate`); it is a root, not an alias.
`mnemosyne`, `reliquary`, `criterium`, `pia`, `arachnoid`, `dura`, `urn:hal:` and `urn:tm:` never
appear in a crate. HAL-fm's names arrive as a naming profile (data, loaded at startup), and the
interim `scripts/naming-check.sh` fails the gate when one leaks in.

A line may name one deliberately, to explain why it is refused, if it carries `id-contract: mention`
— the estate's own marker for a documented mention. A name on a line that also mentions an allowed
identifier still passes, so a reviewer reads the diff rather than trusting the script.

## 3. Bytes that a signature covers have golden vectors

Any crate that produces or consumes canonical bytes ships the vectors it was built against, and the
vectors come from the reference implementation, not from the port:

```
crates/canonical-json/tests/vectors/*.json      the documents
scripts/ref-canonical.py                        the reference canonicaliser (from loom validate.py)
```

A vector is a claim two implementations can disagree about. When the rule changes, the reference
script and the vectors move in the same PR as the port.

## 4. Traits live in the crate that needs them

A tool declares the seams it needs (`Signer`, `Verifier`, `StorySource`, `Store`, …) in its own
crate, and takes an implementation. A Wave 1 crate does not depend on another Wave 1 crate;
composition happens in Wave 2, where a consumer wires two tools together.

## 5. No ambient authority

No crate reads the environment for a secret, opens a socket at start-up, or shells out to a CLI to
get a decision. Anything with a side effect arrives behind a trait, passed in by the caller. This is
what lets the ported tests run under qemu on arm64 with no network.

## 6. The gate command

```bash
scripts/ci.sh
```

`cargo fmt --check`, `cargo clippy -- -D warnings`, `cargo test` on x86_64 **and** aarch64 (under
qemu), then `gitleaks` and the naming check. G1 evidence is this command's output, attached to the
story's PR. A story that cannot show it has not landed.
