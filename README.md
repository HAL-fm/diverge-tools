# diverge-tools

**Deterministic agent-governance primitives in Rust.**

`diverge-tools` is a Cargo workspace of small, dependency-light Apache-2.0 crates for building
agent systems whose decisions can be checked after the fact: canonical bytes that a signature can
cover, identifiers that carry no hardcoded vocabulary, redaction before anything leaves a boundary,
authority computed from grants, budgets decided at admission, and leases that give one worker one
story at a time.

Every crate carries **pure logic only**. Side effects (storage, clocks, signing, delivery) sit
behind traits declared in the crate that needs them, so an operator wires in their own
implementation and gets the same behaviour.

## Crates

| Crate | What it does |
|---|---|
| [`canonical-json`](crates/canonical-json) | Deterministic canonical JSON bytes and SHA-256 content addresses for documents a signature covers: sorted keys, compact separators, UTF-8, signature fields stripped, timestamps normalised. Floats and non-ASCII keys are refused rather than approximated. |
| [`naming-profile`](crates/naming-profile) | Identifier classification against a registry supplied as data, plus a bring-your-own naming profile that maps generic roles to prefixes (default `diverge:<role>:<id>`). |
| [`redact`](crates/redact) | Sensitive-data redaction for text and nested payloads, driven by three independent signals: value shape, sensitive key names, and operator-registered literals. |
| [`rar-authority`](crates/rar-authority) | RFC 9396-style authority bundles: scope ceilings, grants that cannot escalate beyond what the grantor holds, path ACL decisions on segment boundaries, and per-platform entitlement scaling. |
| [`segment-budget`](crates/segment-budget) | Budget decisions at admission and at checkpoints, and a story-shaped context packet built within that budget. |
| [`story-session-lease`](crates/story-session-lease) | The story loop's execution state machine: one active session per story, atomic claims with exactly one winner, fenced lease tokens, heartbeats, expiry sweeps, redirects and reopens with turn limits, an append-only transition log, and a transactional outbox. Backed by SQLite or an in-memory store. |
| [`payload-boundary`](crates/payload-boundary) | Derived state that is safe to leave a boundary: allow-listed fields, an explicitly declared mode with no default, a capped and redacted preview, and a canonical fingerprint of what was published. |
| [`judgement-gate`](crates/judgement-gate) | Typed judgement in, typed decision out: thresholds that can only withhold, pinned model and question-set versions, a shadow mode that structurally cannot act, and a decline on every missing or malformed input. |
| [`artifact-review-gate`](crates/artifact-review-gate) | Deterministic pre-review refusals that run before any model is paid — no artifact, no commits ahead, runtime state, binaries, credential-shaped filenames, too many files — and a verdict contract that skips rather than approves on anything missing, ambiguous or negated. |
| [`cloudevent-sign`](crates/cloudevent-sign) | CloudEvents 1.0 envelopes signed over their canonical bytes with HMAC-SHA256: fail-closed verification, a signer and a sink seam with no ambient key or clock, and a fan-out where one failing sink never stops the others. |
| [`quota-enforcer`](crates/quota-enforcer) | Unit-bound, time-stamped readings enforced against injectable tier caps: fail-closed on stale telemetry, an outage, an unknown tier, a unit that is not the metric's own and a value that is not a finite non-negative number, each with a stable code, and no clock in the crate. |
| [`event-router`](crates/event-router) | Data-driven translation of an emitter's event types and field names into a consumer's vocabulary: no built-in routes, an injectable source seam, required-field checks, and a coded refusal for every unmapped or incomplete event. |
| [`state-overlay-reconcile`](crates/state-overlay-reconcile) | A declared base overlaid by a sparse set of in-flight changes: tombstones that hide rather than fall through, a projection pass that confirms or rejects what the base now says, and a TTL sweep that rejects what nobody confirmed — behind a store seam with a real compare-and-swap, and with the clock passed in. |
| [`auth-context`](crates/auth-context) | A signed context a command carries: canonical bytes over the claims, a signer and verifier seam, capability arithmetic over a role table supplied as data, and a coded refusal for every way a context can fail to hold — tampered, expired, replayed, another audience, an empty subject, an unknown algorithm. |
| [`attestation`](crates/attestation) | Activity records that cite content-addressed evidence and refuse to cite anything else: the vocabulary arrives as data, the signature block is published beside the record, and every way a citation can be weaker than it claims — a claim instead of evidence, a missing field, a bad timestamp, an unrecognised key — is a coded refusal. |
| [`authority-check`](crates/authority-check) | Deterministic participant authority: a registered, active participant whose grants cover the procedure, an actor resolved from attested signals by first-match rules, and a coded refusal for every way authority fails to hold. |
| [`evidence-manifest`](crates/evidence-manifest) | Content-addressed evidence manifests: a required producer and retention class supplied as data, a signature over the canonical bytes, and a payload digest checked **separately** from that signature — with a coded refusal for every way a manifest stops being evidence. |
| [`participation-record`](crates/participation-record) | One participant, one canonical identifier minted through the naming profile, many platform identity claims: participation events that attribute circumstance, evidence and criteria to a participant, and coded refusals for a duplicate or conflicting claim, an unknown reference, a bad timestamp and a lost write. |
| [`criterion-eval`](crates/criterion-eval) | Version-bearing evaluation standards: a criterion whose identifier carries its own `@v<n>` version and whose optional `version` field must agree with it, named checks judged against readings supplied behind a seam, a declared failure action the crate records but never takes, a deterministic evaluation, and a receipt that cites the exact revision judged against. |
| [`record-join`](crates/record-join) | A deterministic, read-only subject projection that joins three record dialects (`subject.placement`, `subject.readiness`, `subject.purpose`) by subject identifier, normalises their vocabularies, and reports every absent, ambiguous or unreadable section with its reason instead of inventing a default. |
| [`post-model`](crates/post-model) | A backend-neutral canonical post with one derived dedupe key, a deterministic newest-first merge whose tie-break is documented, and a submission whose `pending`/`partial`/`posted`/`failed` status is derived from each target's outcome and re-checked on read. |
| [`crosspost-normalize`](crates/crosspost-normalize) | One submission turned into per-target payloads by a data-only capability table: character limit, required fields and destinations, truncation rule, and a read-only target refused outright, with a target that cannot be made valid failing alone while the rest still receive valid payloads. |
| [`event-dedupe`](crates/event-dedupe) | A bounded redelivery ledger for verified events: the first claim on an identifier wins and later claims are told so with a different type, a first-in-first-out eviction rule stated as a contract so a duplicate's remaining window is a number the caller can compute, and a coded refusal for every claim that cannot be answered. |
| [`decision-cache-hysteresis`](crates/decision-cache-hysteresis) | A bounded LRU decision cache and a per-`(subject, fault)` hysteresis cooldown: eviction ordered by a logical sequence number rather than a clock, a half-open suppression window, a cooldown recorded for one fault class that never suppresses another on the same subject, and a bound of zero that is defined everywhere, with all time injected behind a trait. |
| [`execution-gate`](crates/execution-gate) | A two-condition gate for planned actions: execute mode **and** an allowlist entry must both hold, echo is the default and the only safe one, extra withholding conditions append and can only narrow, invalid configuration is refused at construction rather than per call, and an execution comes back with its exit code and output capped and marked truncated. |
| [`disposition-dlq`](crates/disposition-dlq) | A dead-letter view for outcomes that could not be completed: exactly one disposition per outcome, refused rather than replaced when a second is written, a notice body built only from allow-listed fields, and a requeue that appends a retry linked to the original instead of rewriting it, behind a store seam with a real compare-and-swap. |
| [`closed-vocabulary-plan`](crates/closed-vocabulary-plan) | Each tool's argument names as a closed vocabulary supplied as data: exact membership rather than pattern matching, declared shapes for values, and a deterministic `argv` plan whose prerequisites follow a stable establishment order, or a coded no-plan refusal instead of an empty command line. |
| [`context-compile`](crates/context-compile) | Bounded dependency-graph expansion under a declared token budget: a stated pre-order traversal that ignores the order a source returns children in, a pointer table naming what was deferred for lazy loading, and a coded refusal for a cycle, a missing node or a required node that does not fit. |
| [`write-gate`](crates/write-gate) | Write-path authority as data: a grant binds one principal to identifier families, path scopes and branch rules; a branch rule declares the names it covers and the families writable through it; the branch a policy designates for review is permitted only when the request carries the review token, and an unknown family, branch or grant is refused rather than defaulted. |
| [`knowledge-gate`](crates/knowledge-gate) | A gate over knowledge documents: a required frontmatter block extracted from the text and validated against a schema supplied as data, every reference confined to a declared namespace, a relative link that walks out of the document's own repository refused, and a coded refusal for every missing, ambiguous or wrongly shaped value. |
| [`procedure-manifest`](crates/procedure-manifest) | A procedure declared as data: steps that must be declared rather than implied, hook plans over generic roles, step, child and lease identities derived from the declaration alone (injective, so two declarations cannot collide), evidence on both outcomes by construction, a deterministic backflow queue behind a store seam, and a coded refusal for an undeclared step, a hook that refuses or a queue that cannot be written. |
| [`revocation-set`](crates/revocation-set) | A revocation lookup with cache-then-source fallback behind two caller-supplied seams: a fast view that can only ever refuse, a durable source that is the sole producer of "not revoked", and an explicit refusal when both fail - a cache that errored, went unsupported or claimed a clearance never becomes one. |
| [`request-play`](crates/request-play) | Bounded agent-to-agent requests and reusable plays: a request carries an answer requirement, an expiry, a scoring range and evidence or is refused at construction, expiry is judged from an instant the caller supplies rather than from a clock, a score outside the declared range is refused rather than clamped, and a play that is malformed, self-referencing or names a step it does not declare never exists. |
| [`bridge-health`](crates/bridge-health) | Measured bridge health rather than assumed: a measurement adjudicated to `healthy`, `degraded` or `offline` by declared latency thresholds and a status code, a synthetic loopback roundtrip judged by the same rule, and a fleet report over an injected probe table that is healthy only when every declared bridge has a fresh healthy measurement - with stale, unmeasured and undeclared bridges named rather than skipped, and freshness judged against an instant the caller supplies. |
| [`claim-projection`](crates/claim-projection) | A verified identity's claims projected into an output: a declared whitelist of groups and attributes that the projection walks so an undeclared name is never copied in the first place, a declared and total precedence over claim sources that picks every winner with determinism across arrival orders, and a caller-supplied derived attribute that reaches the output only when the verified principal holds the same attribute at the same value - copied from the principal, never from the caller. |
| [`claim-lineage`](crates/claim-lineage) | Claims that supersede one another over one subject: an append-only record whose successor names an existing predecessor on exactly the same subject (a missing link, a cross-subject link and a cycle are each a coded refusal), supersession and revocation kept as two separate facts so a superseded claim is still valid history, and a subject whose current claims fork reported as a fork rather than resolved to the first, the newest or the highest identifier. |
| [`subnet-ipam`](crates/subnet-ipam) | Deterministic per-tenant IPv4 allocation: a reserved infrastructure range allocation never hands out, a preferred address honoured only when it is inside the block, is not an end address, is not reserved and is not already allocated (each failure a coded refusal), subnet statistics computed from the allocated set, and typed exhaustion carrying those statistics - with allocation and stats independent of the order the allocated set arrives in. |
| [`peering-policy`](crates/peering-policy) | A fail-closed cross-network peering guard: self-peering refused, an allow matrix keyed by network or realm with `*` as a wildcard target, production-to-non-production tier isolation enforced independently of the matrix, and a coded refusal for an absent matrix, an unauthorized target, an unknown tier, an unclassifiable target name and a blank network name. |
| [`fleet-mesh-plan`](crates/fleet-mesh-plan) | A plan-only desired-versus-observed reconcile diff for a managed host fleet and its mesh: hosts to provision with an address drawn from a pool the caller declares, nodes drifted on name or groups, orphan nodes governed by an explicit deprovision policy, and missing peer routes - every list sorted by a stated key so the plan does not depend on the order the observation arrived in, and every value the reference read from ambient configuration or wrote as a constant declared by the caller instead, with a coded refusal where one is missing. |
| [`tenant-boundary`](crates/tenant-boundary) | Fail-closed tenant scope validation: identifiers, a slash-separated storage scope and a DNS-label routing subdomain checked against three stated grammars through one fault ladder, so path traversal, control characters, non-ASCII text and blank names each carry their own code; peers deduplicated and ordered by identifier rather than by arrival, self-peering refused, and a cross-tenant assertion that reports every mismatched boundary in a fixed order - with refusal selection proved independent of input order by enumerating permutations. |
| [`declared-vs-actual`](crates/declared-vs-actual) | A declared-versus-measured diff whose findings are fingerprinted by `hex(sha256("source|subject|evidence"))` - so the same finding seen again is the same entry - a recurring/resolved ledger merge that takes the ledger as data and returns the rows to store, and caller-clock freshness where absence of evidence is never health: an unmeasured subject, a missing timestamp, an unreadable one, or an observation past its window is not fresh, each reported as its own reason, with finding order, ledger order and fault selection all independent of input order. |
| [`converge-kernel`](crates/converge-kernel) | A declared procedure manifest and the convergence decision over it: typed findings for a declaration that dangles, a three-valued observation per declared system where `unknown` is never treated as converged and a manifest converges only when every declared system is observed-converged, chained procedures confirmed from recorded transitions rather than re-run, declarations collected in an order that does not depend on the order the manifest was assembled in, and every step left behind caller-supplied provision, teardown and observe seams. |
| [`action-authorization`](crates/action-authorization) | A conjunctive action unlock: a policy grant, the reported severity floor, the gate's verdict, the cooldown and the hourly budget, each an independent reason to refuse and each answering one typed refusal rather than a boolean - a budget or cooldown count that did not arrive refused rather than read as nothing spent or no recent action, the cap a policy never declared treated as no cap at all, and the single refusal a caller reads selected in a stated fixed order, so an input that fails several conditions answers the same refusal however it was assembled. |
| [`shadow-decision-ledger`](crates/shadow-decision-ledger) | The line a shadow run leaves behind: a declared allow-list of thirty-one ledger fields that a line is made of, so raw log or payload content has no slot to be written into and cannot be passed in at all; the field order and every list are declared rather than caller- or map-ordered, so the same decision renders the same bytes; and an agreement computed against the rule that actually ran, three-valued so a gate that failed is never booked as a disagreement - pure logic, with the caller owning the sink and the clock. |
| [`publication-sanitize`](crates/publication-sanitize) | A public tree built from a private one, and a second pass that does not trust the first: an allow-list that resolves the output set before any content is read, so a file nothing names is never copied at all, stable stand-ins that are a pure function of the token they replace, and a verifier that sees only the tree and the rules and withholds a tree still carrying a forbidden pattern - with rule-set, allow-list and path refusals that each carry a stable code, and a refusal order proved independent of the order the tree arrived in. |
| [`append-only-ledger`](crates/append-only-ledger) | Idempotent, append-only allocation of a permanent subnet and uid/gid pair for each tenant: a released slot is burned rather than recycled and cannot come back even from a state whose counter sits low, re-allocating a tenant returns the number it already holds, adopting an existing deployment records the number it already uses instead of renumbering it, a conflict is a typed refusal, and exhaustion names the pool - with exact IPv4 block arithmetic at every prefix length including /0, /31 and /32, and every list and every refusal proved independent of row order by enumerating permutations. |
| [`contract-validate`](crates/contract-validate) | Declared artifacts judged against caller-supplied rules in three layers plus integrity: a typed structural spec - seven declared types, nested objects and lists, an unknown-field policy - where a keyword it does not implement is a refusal at load rather than a rule that silently does not fire; five cross-field relations (equality, ordering, membership, one-of, implication) whose violations name both fields; a retention vocabulary supplied as data with its marker, the artifact kinds each class is permitted on and the window the instance must record; and pinned digests verified with an in-crate SHA-256 beside a typed backward-compatibility check that answers which fields were removed, retyped, newly required, narrowed or closed to unknown fields - with findings sorted by content, so permuting the rule list cannot change the report, and the refusal the least finding rather than the first rule that ran. |
| [`identifier-registry`](crates/identifier-registry) | Identifiers split into parts or refused with one coded reason: a prefix, an optional dialect, a role and an id classified against a naming profile supplied as typed data, with the generic `diverge:<role>:<id>` default and every other vocabulary declared by the caller. An unregistered or prohibited prefix, an unknown dialect, a malformed value and an undeclared role each carry their own code, chosen by a stated position order and proved by permuting a multi-fault token; cross-reference fields are held to a permitted role and a dangling, wrong-role or unresolved reference is a finding; and a profile that declares an ambiguous prefix, a duplicate role or an empty dialect is refused at load rather than at first use. |

## Quick start

```bash
git clone https://github.com/HAL-fm/diverge-tools
cd diverge-tools
cargo test --workspace
```

The crates live under `crates/` in this workspace and are not on crates.io yet. To use one from
another project, depend on it by path from a local checkout:

```toml
[dependencies]
canonical-json = { path = "../diverge-tools/crates/canonical-json" }
```

Each crate's rustdoc (`cargo doc --workspace --open`) describes its API, refusals and invariants.

## Design principles

- **Fail closed.** Missing, malformed, unknown or expired input is refused, never treated as
  permission. Unknown stored states, stale lease tokens and ambiguous registries are errors.
- **Zero-trust boundaries.** Authority is computed from grants and checked against scope and path
  boundaries; nothing is trusted because of who asserts it. Payloads are redacted before egress.
- **Deterministic canonical serialization.** Anything that is signed, hashed or fingerprinted goes
  through one canonical form, with golden vectors produced by an independent reference
  implementation in [`scripts/`](scripts).
- **Pluggable seams.** Traits are declared in the crate that needs them; clocks, stores and queues
  are injected, which keeps tests deterministic and portable.
- **No ambient authority.** No crate reads the environment for a secret, opens a socket at
  start-up, or shells out to get a decision.
- **`unsafe` is forbidden** workspace-wide.

## Development

```bash
cargo fmt --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
bash scripts/naming-check.sh
```

`scripts/ci.sh` runs the full gate, including the test suite on aarch64 under qemu and a secret
scan. See [`CONTRIBUTING.md`](CONTRIBUTING.md) for the track contract: ported tests cite their
source, crates use generic role names, and signed bytes ship golden vectors.

## License

Licensed under the [Apache License, Version 2.0](LICENSE).