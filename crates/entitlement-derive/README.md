# entitlement-derive

Which lanes a participant record is entitled to, and the plan that turns those entitlements
into per-lane allowlists. A participant record is the source of truth for who may use which
lane: for each active record this crate answers the lanes that record is entitled to and the
rule that decided it, and given a registry of lanes with their current allowlists it answers
one lane plan per registry lane, the participants it could not entitle, and everything about
the input a reviewer should see. It mutates nothing: a plan is a value, and the caller writes
it back.

## Inputs and outputs

`derive(&[Record], &Policy, Coverage) -> Result<Derivation, Refusal>` and
`plan(&Registry, &Derivation, prune: bool) -> Result<Plan, Refusal>`, or both in one call with
`plan_records(&Registry, &[Record], &Policy, Coverage, prune)`.

- A `Record::new(identifier)` narrows with `.with_status`, `.with_roles`, `.with_grants`,
  `.with_profiles`, `.with_runtime` and `.with_kind`. `Record::anonymous()` is the record with
  no identifier. `Coverage` says whether the caller declares the record set complete or
  partial.
- `Policy::new(LaneVocabulary, reviewer_role, GrantGrammar)` declares the vocabulary, the role
  that alone admits the reviewer lane and what a grant text looks like, then `.with_identity`,
  `.with_runtime_markers`, `.with_local_alias_prefix` and `.with_reviewer_alias`. Every one of
  those is deployment vocabulary and none of it is built in.
- A `Registry` is `LaneEntry::new(name, allowlist)` values, each lane holding its current
  allowlist.
- A `Derivation` answers `entitlements()`, `gaps()`, `findings()`, `coverage()` and
  `entitlement(participant)`. A `Plan` answers `lanes()`, `changes()`, `entitlements()`,
  `gaps()`, `findings()` and `updated_registry()`, and each `LanePlan` has `lane()`,
  `before()` and `after()`.

Four rules decide one record, in order and the first that answers wins: explicit profiles, a
grant matching the declared grammar, the reviewer role, and nothing. `prune` replaces an
allowlist; without it the plan unions, which can only add. Findings are the usable-but-worth-
seeing half: `duplicate_participant`, `unidentifiable_record`, `lane_not_in_registry` and
`duplicate_allowlist_entry`.

## Refusal codes

| code | means |
|---|---|
| `empty_field` | a required string was empty or whitespace only; the field is named |
| `duplicate_lane` | one list of lane names held the same name twice |
| `lane_without_contract` | a registry lane entry carried no contract, so it has nowhere to hold an allowlist |
| `unknown_lane` | a lane name was not one the policy vocabulary holds |
| `incomplete_records` | a prune was asked for over a record set the caller declared partial |

## Seams the caller supplies

The record source, the registry store and the write-back are all the caller's: this crate
takes parsed records and current allowlists as arguments and answers a value. The vocabulary
is the other seam - lane names, the reviewer role, the grant head and gateway spelling, the
identity rule, the runtime markers and both alias rules arrive through `Policy`, so no model
name, host, pool or gateway name is compiled in and there is no `Default` that would smuggle
one in. No environment, file, socket, clock, process or randomness is read.

## Example

This is the crate's doctest, so it runs under `cargo test -p entitlement-derive --doc`.

```rust
use entitlement_derive::{
    Coverage, GrantGrammar, LaneEntry, LaneVocabulary, Policy, Record, Registry, derive, plan,
};

let vocabulary = LaneVocabulary::new(
    vec!["lane-a".to_owned(), "lane-b".to_owned()],
    vec!["lane-a".to_owned(), "lane-b".to_owned(), "lane-c".to_owned()],
    "lane-r".to_owned(),
    "lane-a".to_owned(),
    "lane-b".to_owned(),
)
.expect("a vocabulary whose local and primary lanes it holds");
let grammar = GrantGrammar::new("inference:urn:example:gateway", "gateway").expect("a grammar");
let policy = Policy::new(vocabulary, "example:role:reviewer", grammar).expect("a policy");

let records = vec![
    Record::new("alice")
        .with_grants(["inference:urn:example:gateway:model:alias-x".to_owned()]),
    Record::new("dave").with_roles(["example:role:reviewer"]),
];
let derivation = derive(&records, &policy, Coverage::Complete).expect("a derivation");
assert_eq!(derivation.entitlements().len(), 2);

let registry = Registry::new([
    LaneEntry::new("lane-a", Vec::<&str>::new()).expect("a lane name"),
    LaneEntry::new("lane-b", Vec::<&str>::new()).expect("a lane name"),
    LaneEntry::new("lane-r", Vec::<&str>::new()).expect("a lane name"),
])
.expect("a registry");

// A plan is a value: reading it does not apply it.
let lands = plan(&registry, &derivation, false).expect("a plan");
let lane_a = lands
    .lanes()
    .iter()
    .find(|lane| lane.lane() == "lane-a")
    .expect("the registry holds lane-a");
assert_eq!(lane_a.after().to_vec(), ["alice".to_owned()]);
let lane_r = lands
    .lanes()
    .iter()
    .find(|lane| lane.lane() == "lane-r")
    .expect("the registry holds lane-r");
assert_eq!(lane_r.after().to_vec(), ["dave".to_owned()]);

// Prune over a record set the caller declared incomplete is refused.
let incomplete = derive(&records, &policy, Coverage::Partial).expect("a derivation");
let refused = plan(&registry, &incomplete, true).expect_err("prune over an incomplete set");
assert_eq!(refused.code(), "incomplete_records");
```
