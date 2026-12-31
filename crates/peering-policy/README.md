# peering-policy

A cross-network peering decision, answered allow or refused with a code. A request names a
source network, a target network, the realm that owns the source, the deployment tier the
source runs in and whether the caller is offering a cross-tier override. A guard holds an
allowlist and answers with a verdict: an allowance carrying what admitted the pair, or a
refusal with a stable code. Unknown is never the permissive answer - an unstated tier, an
unknown network and an empty allowlist are all refusals.

## Inputs and outputs

`Guard::check(&Request) -> Verdict`.

- `Request::new(source, target)`, then `.for_realm(realm)`, `.in_environment(tier)` and
  `.allowing_cross_tier()`. The environment is an `Option`, because an absent tier is a fact
  the crate refuses to decide without, and the override is a `bool`, so a string cannot reach
  it.
- `Guard::new(AllowMatrix)` refuses an empty one, and `Guard::from_pairs([(key, [targets])])`
  builds one in a call.
- A `Verdict` answers `is_allowed()`, `code()` (`"allow"` or the refusal's code),
  `allowance()` and `refusal()`. An `Allowance` carries the `Match` that admitted the pair:
  `Network`, `Realm`, `Both` or `Wildcard`.

The rules run in one order: blank names, self-peering, the allowlist, then tier isolation.
The allowlist is keyed by source network or by tenant realm, and for one request both keys are
read and their target lists unioned; `"*"` as a target value admits every target. Tier
isolation is independent of it: a production source may not reach a non-production target
without the explicit override, and an allowlist entry naming that target does not make the pair
legal.

## Refusal codes

| code | means |
|---|---|
| `invalid_network` | a source or target network name is blank |
| `self_peering` | a network was asked to peer with itself |
| `empty_allow_matrix` | the guard was built with no allowlist at all |
| `invalid_allow_matrix` | an allowlist entry is blank, as a key or as a target |
| `target_not_allowed` | the allowlist does not name the target for this source or realm; the union is carried |
| `unknown_source_tier` | the request carries no environment, a blank one, or one that names no tier |
| `unknown_target_tier` | the target's name carries no tier, so a production source cannot decide about it |
| `cross_tier_blocked` | a production source asked for a non-production target without the override |

## Seams the caller supplies

The allowlist is the whole configuration: `AllowMatrix::new()` then `insert(key, targets)`,
or `from_pairs`. There is no global switch to turn the tier rule off and no empty allowlist that means allow,
so a guard that admits everything cannot be built. Tiers are matched by
substring against the environment string the caller supplies and the target network name, and
the reference's reading is kept: `preproduction` and `prod-eu` are production, and a target
name carrying a non-production word is non-production. The request is the whole input - no
clock, environment lookup, file or socket is consulted, and construction touches nothing
outside its arguments.

## Example

This is the crate's doctest, so it runs under `cargo test -p peering-policy --doc`.

```rust
use peering_policy::{AllowMatrix, Guard, Match, Request};

let guard = Guard::from_pairs([
    ("net-prod-a", vec!["net-prod-b", "net-dev"]),
    ("tenant-example", vec!["net-prod-c"]),
])
.expect("a guard with an entry in it");

let allowed = guard.check(
    &Request::new("net-prod-a", "net-prod-b")
        .for_realm("tenant-example")
        .in_environment("production"),
);
assert!(allowed.is_allowed());
assert_eq!(allowed.code(), "allow");
assert_eq!(allowed.allowance().expect("an allowance").matched(), Match::Network);

// The allowlist admits the pair; tier isolation still refuses it.
let cross_tier = guard.check(&Request::new("net-prod-a", "net-dev").in_environment("production"));
assert_eq!(cross_tier.code(), "cross_tier_blocked");

// The override is a bool on the request, and it relaxes nothing else.
let overridden = guard.check(
    &Request::new("net-prod-a", "net-dev")
        .in_environment("production")
        .allowing_cross_tier(),
);
assert!(overridden.is_allowed());

// There is no "no allowlist" state to fall into.
let empty = Guard::new(AllowMatrix::new()).expect_err("an empty allowlist is not a guard");
assert_eq!(empty.code(), "empty_allow_matrix");
```
