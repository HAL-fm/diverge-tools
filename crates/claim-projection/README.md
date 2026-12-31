# claim-projection

Copies the attributes a declaration allows, from the claim a declared precedence chose, and nothing
else. An identity arrives with claims from several sources; handing all of them to a consumer is how
a projection becomes a leak. The output is built by walking the whitelist, so a name the whitelist
does not declare is never read at all.

## Inputs and outputs

`Projector::new(whitelist: Whitelist, precedence: Precedence)` is the projector.

- `Whitelist::new(vec![GroupDeclaration::new(Group::parse("identity")?, vec![AttributeName::parse("role")?])])?`
  declares the groups and, within each, the attribute names the output may carry.
- `Precedence::new(vec![SourceId::parse("directory")?])?` is the ordered list of sources, strongest
  first. A claim from a source it does not rank refuses the projection rather than being ranked
  last.
- `Claim::new(source, group, vec![Attribute::new(name, value, Assertion::Derived)])?` with
  `Assertion` either `Asserted` or `Derived`.

`project(&SubjectId, &dyn PrincipalAttestation, &[Claim]) -> Result<Projection, Refusal>`.

`Projection::value(&Group, &AttributeName) -> Option<&Value>` and
`get(...) -> Option<&ProjectedAttribute>` read the output; `basis()` is `Basis::Asserted` (the
principal was not consulted) or `Basis::Backed` (the principal holds the same attribute at the same
value); `stripped() -> &[Qualifier]` names each derived attribute a principal did not back, so an
operator can see what was asked for and refused.

`ProjectedAttribute` and `Projection` have private fields and no public constructor, so there is no
value a caller can write down that carries an unbacked derived attribute.

## Refusal codes

| code | what it means |
|---|---|
| `malformed_name` | a group, attribute, source or segment name is not a segment of printable ASCII |
| `malformed_subject` | a subject identifier is empty, too long, not printable ASCII, or padded with `/` |
| `empty_claim` | a claim carried no attributes |
| `invalid_whitelist` | the whitelist declaration cannot be read unambiguously |
| `invalid_precedence` | the precedence is not a total order over distinct sources |
| `unranked_source` | a claim's source is not ranked, so no merge under it is total |
| `conflicting_values` | one source asserted two different values for one attribute |
| `contradictory_attestation` | the principal stated two different values for one attribute |
| `attestation_failed` | the principal could not be verified, so no output |

## Seams the caller supplies

- `PrincipalAttestation` - the verification seam. `held_attributes(&SubjectId)` returns the `Held`
  values the principal states, or an `AttestationError`.
- The whitelist, the precedence and the claims - values the caller builds.

No clock, no file, no socket, no environment. That is also why the same inputs give the same result
under an emulated target as on the host.

## Example

```rust
use claim_projection::{
    Assertion, AttestationError, Attribute, AttributeName, Basis, Claim, Group,
    GroupDeclaration, Held, Precedence, PrincipalAttestation, Projector, Qualifier, Refusal,
    SourceId, SubjectId, Value, Whitelist,
};
fn main() -> Result<(), Refusal> {
let identity = Group::parse("identity")?;
let role = AttributeName::parse("role")?;
let team = AttributeName::parse("team")?;

// What the output may carry: two attributes of one group, and nothing else.
let whitelist = Whitelist::new(vec![GroupDeclaration::new(
    identity.clone(),
    vec![role.clone(), team.clone()],
)])?;

// Strongest first. A claim from a source that is not here is refused.
let precedence = Precedence::new(vec![
    SourceId::parse("directory")?,
    SourceId::parse("agent")?,
])?;
let projector = Projector::new(whitelist, precedence);

// The verified principal: it holds `identity/role` as `admin`, and says nothing about `team`.
let held = vec![Held::new(
    Qualifier::new(identity.clone(), role.clone()),
    Value::text("admin"),
)];
struct Directory {
    held: Vec<Held>,
}
impl PrincipalAttestation for Directory {
    fn held_attributes(&self, _subject: &SubjectId) -> Result<Vec<Held>, AttestationError> {
        Ok(self.held.clone())
    }
}

// The caller's claims. `role` is derived and the principal backs it; `team` is derived and the
// principal does not, so it cannot reach the output no matter how the claim is written.
let claims = vec![Claim::new(
    SourceId::parse("agent")?,
    identity.clone(),
    vec![
        Attribute::new(role.clone(), Value::text("admin"), Assertion::Derived),
        Attribute::derived(team.clone(), Value::text("core")),
    ],
)?];

let subject = SubjectId::parse("urn:diverge:directory:subject:991")?;
let projection = projector.project(&subject, &Directory { held }, &claims)?;

assert_eq!(
    projection.value(&identity, &role).and_then(Value::as_text),
    Some("admin")
);
assert_eq!(projection.value(&identity, &team), None);
assert_eq!(
    projection.get(&identity, &role).map(|entry| entry.basis()),
    Some(Basis::Backed)
);
assert_eq!(projection.stripped().len(), 1);
Ok(())
}
```
