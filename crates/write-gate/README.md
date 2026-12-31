# write-gate

Write-path authority as data. A write arrives as a request and leaves as a verdict: a route naming
the bindings that permitted it, or a coded refusal. Four bindings must all hold and all be declared -
the principal is the principal the claimed grant was issued to, the identifier sits under a declared
family prefix the grant names, the path sits inside one of the grant's scopes, and the branch matches
a declared branch rule the grant names and that declares the family writable. The branch a policy
designates for review is permitted only when the request carries the policy's review token, and there
is no third path to `Allowed`: a route to a protected branch is never permitted because of what it is,
only because the token it requires was carried.

## Inputs and outputs

- `PolicyData { families, branches, grants, review_token }` is the whole policy as data;
  `Policy::new(PolicyData) -> Result<Policy, ConfigError>` validates it once.
- `Family::new(name, prefix)`, `BranchRule::new(name, patterns, families, Protection)`,
  `Grant::new(id, principal, families, branch_rules, scopes)`. `Protection` is `Open` or `Protected`;
  a scope is parsed segment by segment, so `src/gen` covers `src/gen/main.rs` and not
  `src/generator.rs`.
- `WriteRequest::new(principal, grant, identifier, branch, path)` with `with_review_token(token)`.
- `Policy::evaluate(&WriteRequest) -> Verdict`. `Verdict::Allowed(Route)` or
  `Verdict::Refused(Refusal)`, with `allowed()`, `label()`, `code()`, `refusal()` and `route()`.
  `Route` names the grant, family, branch rule and path that permitted the write.
- `Policy::allows(&WriteRequest) -> bool` is the same answer without the detail, and the accessors
  `families()`, `branches()`, `grants()`, `family_for(identifier)`, `branch_for(branch)` and
  `grant(id)` expose the validated policy.

## Refusal codes

`Refusal::code()` - answered per request. An unknown family, branch or grant is a refusal rather than
a default, because a default is how a write gets permitted that nobody declared.

| code | means |
|---|---|
| `empty_field` | A field of the request is empty or whitespace only. |
| `unknown_branch` | No branch rule matches the branch the request names. |
| `unknown_family` | No family prefix covers the identifier. |
| `unknown_grant` | The policy carries no grant by that id. |
| `principal_not_grantee` | The grant exists and was issued to someone else. |
| `family_not_granted` | The grant does not name the family the identifier resolved to. |
| `branch_not_granted` | The grant does not name the branch rule the branch resolved to. |
| `family_not_writable` | The branch rule does not declare the family writable through it. |
| `path_out_of_scope` | The path sits outside every scope of the grant. |
| `review_token_missing` | The branch rule is protected and the request carries no token. |
| `review_token_invalid` | The branch rule is protected and the request carries a different token. |

`ConfigError::code()` - construction only. A policy is either whole or absent, so none of these is
reachable from a request.

| code | means |
|---|---|
| `empty_field` | A required name, prefix, path or token is empty. |
| `padded_field` | A required name carries leading or trailing whitespace. |
| `invalid_prefix` | A family prefix contains whitespace. |
| `invalid_name` | A branch pattern, path scope or branch name is not a well formed name. |
| `invalid_pattern` | A branch pattern has an empty, traversing or partial-wildcard segment. |
| `empty_list` | A list that must carry at least one entry is empty. |
| `duplicate_list_entry` | The same entry appears twice in one list. |
| `duplicate_family` | Two families declare the same prefix, so longest-prefix match has no unique answer. |
| `duplicate_branch_rule` | Two branch rules carry the same name. |
| `duplicate_grant` | Two grants carry the same id. |
| `overlapping_branch_rules` | Two rules would match the same branch, so the later would be silently shadowed. |
| `unknown_family_reference` | A branch rule or grant names a family the policy does not declare. |
| `unknown_branch_reference` | A grant names a branch rule the policy does not declare. |
| `protected_without_token` | A rule is protected and the policy carries no token a request could use. |
| `empty_policy` | The policy declares no family or no branch rule. |

## Seams the caller supplies

None, and that is what makes the crate usable as a decision rather than as a service. The policy is
data an operator supplies and the crate validates once; the decision is a pure function of the policy
and the request. There is no clock, environment, filesystem, socket, process or naming-profile
dependency, no list has a wildcard entry, and no path in this crate panics on caller input: every way
a write can fail is a `Refusal` with a stable code and every way a policy can be wrong is a
`ConfigError` with one.

The vocabulary is the caller's too. A family is a prefix and a name, which is exactly the pair a
naming profile calls a role bound to a prefix, so the deployment keeps its own words and this crate
carries none.

## Example

The block is the crate's own doctest, reproduced verbatim: the lines beginning with `#` are
rustdoc's hidden wrapper, so the whole block runs as written under `cargo test --doc`.

```rust
use write_gate::{
    BranchRule, Family, Grant, Policy, PolicyData, Protection, Refusal, Verdict, WriteRequest,
};

let policy = Policy::new(PolicyData {
    families: vec![Family::new("participant", "acme:participant:")?],
    branches: vec![
        BranchRule::new("work", &["feature/*"], &["participant"], Protection::Open)?,
        BranchRule::new("landing", &["trunk"], &["participant"], Protection::Protected)?,
    ],
    grants: vec![Grant::new(
        "agent-writes",
        "agent-7",
        &["participant"],
        &["work", "landing"],
        &["records"],
    )?],
    review_token: Some("review-token".to_owned()),
})?;

// A write on a work branch needs nothing beyond the grant.
let work = WriteRequest::new(
    "agent-7",
    "agent-writes",
    "acme:participant:px-1",
    "feature/px-1",
    "records/px-1.json",
);
assert!(policy.evaluate(&work).allowed());

// The same write aimed at the protected branch is refused without the token.
let landing = WriteRequest::new(
    "agent-7",
    "agent-writes",
    "acme:participant:px-1",
    "trunk",
    "records/px-1.json",
);
assert_eq!(
    policy.evaluate(&landing).refusal().map(Refusal::code),
    Some("review_token_missing")
);
assert_eq!(
    policy
        .evaluate(&landing.clone().with_review_token("review-token"))
        .allowed(),
    true
);
# Ok::<(), write_gate::ConfigError>(())
```
