# rar-authority

What a principal may do, computed from its grants rather than asserted. Four things live here, and
each is evaluated instead of trusted: scope, as a total order of bands parsed fail closed; grants,
where a participant may assign at most what it holds; a compiled bundle, where held roles and standing
produce a scope ceiling and an effective scope behind a vitality circuit-breaker; and an access
decision for one path and one capability, with the tenant rail, custom roles, datatype coverage and
the exhausted-read-only rule. A band this build does not know is refused rather than mapped to the
highest or the lowest one, and a grantor whose role does not resolve denies the grant rather than
inheriting a scope.

## Inputs and outputs

- `ScopeBand::parse(&str) -> Result<ScopeBand, AuthorityError>`, `index()`, `as_str()`,
  `ScopeBand::highest(bands)`. The order is `Member`, `Operator`, `Custodian`, `System`, and it is
  the rule.
- `RoleCatalog::new()`, `declare(name, RoleEntry::new(band, datatypes, privileges))`,
  `get(name)`, `names()`. `Vocabulary::new(catalog)` and
  `Vocabulary::resolve(&Registry, name) -> Resolution`, where `Resolution` is `Role { name, entry }`,
  `Unknown`, `NoRole` or `Denied` with the naming layer's own code.
- `check_grant(&Vocabulary, &Registry, Grantor, &[String]) -> Result<Grant, AuthorityError>` returns
  the granted roles and the highest band they carry. `Grantor` is `Platform` - spelled out, holding
  every band - or `Roles(&[String])`.
- `compile(&Vocabulary, &Registry, &LevelThresholds, &CompileRequest) -> Result<AuthorityBundle,
  AuthorityError>` produces `subject`, `scope_ceiling`, `effective_scope`, `vitality`, `roles`,
  `datatypes`, `privileges` and the standing it was compiled from.
- `evaluate_acl(&AuthorityBundle, &AclRequest) -> AclDecision` answers one path and one capability;
  `AclDecision` carries `allowed`, `reason`, `path` and `capability`. `capabilities(&AuthorityBundle)`
  lists what the bundle conferred.
- `PlatformProfile::evaluate(&AuthorityBundle, Option<&Standing>) -> BTreeMap<String, Field>` scales
  entitlements per platform by rules the caller declares, with
  `ScalingRule::linear(field, attribute, base, multiplier)` as the built-in shape.
- `sanitize_metadata_value` and `validate_metadata` are the boundary helpers for metadata an operator
  forwards.

## Refusal codes

`AuthorityError` is a typed deny. There are no string codes: the variants are the contract, and they
are kept apart because an operator acts differently on a misconfiguration than on an attack.

| variant | means |
|---|---|
| `UnknownBand(String)` | A scope band this build does not know. |
| `Denied { name, code, detail }` | The naming profile refused the name outright; `code` is the profile's own. |
| `NoRole { name, detail }` | The profile accepted the name, but it names no role. |
| `UnknownRole(String)` | The profile accepted the name and the catalog does not declare it. |
| `UnknownGrantorRole(String)` | A grantor role that does not resolve; the grant is refused, never widened. |
| `Escalation { role, band, grantor }` | A role whose band exceeds the grantor's. |

## Seams the caller supplies

- `naming_profile::Registry` - how a role name that carries a `:` is classified. A bare name skips
  the profile and is looked up in the catalog by name, which is deliberate: most deployments spell a
  role `operator`, not `diverge:role:operator`, and the cost is that the profile cannot refuse a typo
  in the bare form.
- `RoleCatalog` - the deployment's roles, their bands, datatypes and privileges. Nothing is compiled
  in.
- `Standing` - the level, hit points and attributes a standing source reports, plus whether it is
  tethered at all. `LevelThresholds` and its `critical_hp` are fields rather than constants.
- `Grantor` - explicit, because a missing grantor in the reference meant the platform acting as
  itself. Here that is spelled out, so an absent grantor is a type error rather than a privilege.
- `CustomRoleSpec` and `AclRequest` - the deployment's custom-governed paths, the rail, the role a
  principal logged into and the capability asked about.

There is no clock, file, socket, environment or JSON dependency in the crate; entitlements are fields
and decisions are types, and a caller that wants JSON renders it.

## Example

```rust
use rar_authority::{
    AuthorityError, Grantor, RoleCatalog, RoleEntry, ScopeBand, Vocabulary, check_grant,
};
use naming_profile::Registry;

let mut catalog = RoleCatalog::new();
catalog.declare("member", RoleEntry::new(ScopeBand::Member, &[], &["read"]));
catalog.declare(
    "operator",
    RoleEntry::new(ScopeBand::Operator, &[], &["read", "restart"]),
);
catalog.declare(
    "custodian",
    RoleEntry::new(ScopeBand::Custodian, &[], &["read", "restart", "rebind"]),
);
let vocabulary = Vocabulary::new(catalog);
let registry = Registry::from_json("{}").expect("a registry with no prefixes");

// A grantor may confer at most what it holds.
let held = vec!["operator".to_owned()];
let grant = check_grant(
    &vocabulary,
    &registry,
    Grantor::Roles(&held),
    &["operator".to_owned()],
)
.expect("a grant inside the grantor's band");
assert_eq!(grant.band, ScopeBand::Operator);

// A custodian role is above an operator, so the same grantor cannot confer it.
let refused = check_grant(
    &vocabulary,
    &registry,
    Grantor::Roles(&held),
    &["custodian".to_owned()],
)
.expect_err("an escalation is refused");
assert!(matches!(refused, AuthorityError::Escalation { .. }));

// A band this build does not know is not a band.
assert!(ScopeBand::parse("superuser").is_err());
```
