# identifier-registry

Splits an identifier into prefix, optional dialect, role and id, or refuses it with one typed
reason, against a naming profile the caller supplies. Which prefixes exist, which dialects each
admits, which roles exist and what a reference field may point at are profile data. The crate ships
one generic profile - `diverge:<role>:<id>` with the roles `store`, `reader` and `gate` - and knows
nothing else.

## Inputs and outputs

- `Profile::default_profile()`, or `Profile::builder()` with `.prefix(PrefixDecl::new("lane:").dialects(&["cold"]))`,
  `.role("store")`, `.prohibit(ProhibitedDecl::new("legacy:", "retired scheme").replacing("dock:"))`,
  `.rule(CrossReferenceRule::new("owner", &["store"]))` and `.build()?`.
- `classify(&str) -> Result<Classified, Refusal>`. `Classified` is `Identifier`, `Declaration` (a
  bare prefix mention or a namespace root) or a refusal; `identifier()` and `declaration()` read it.
  Three outcomes rather than two, so a caller scanning prose does not have to treat a document's own
  statement of its namespace as a malformed identifier.
- `Identifier::prefix()`, `dialect()`, `role()`, `id()`, and `Display` as the token that classified.
- `check_references(&ReferenceDoc) -> Vec<Finding>` checks presence, shape and role of declared
  fields; `check_references_against(&ReferenceDoc, &[Identifier])` also resolves each one against
  declared targets. `ReferenceDoc::new().with_field("owner", &["dock:reader:b7"])` builds one.

## Refusal codes

Token refusals, from `classify`. The leftmost fault is the one reported, so a multi-fault token
always answers the same code.

| code | when |
|---|---|
| `empty` | the token is empty |
| `control_character` | the token carries an ASCII control character |
| `non_ascii` | the token carries a non-ASCII character |
| `name_too_long` | the token exceeds the grammar's maximum token length |
| `prohibited_prefix` | the token starts with a prefix the profile prohibits |
| `unregistered_prefix` | no prefix in the profile matches |
| `malformed` | a segment is empty, too long, has an illegal or wrong first character, is missing, or is one too many |
| `unknown_role` | the role segment is well formed and the profile does not declare it |
| `unknown_dialect` | the dialect segment is well formed and the prefix does not declare it |

Profile refusals, from building a profile. A profile that loaded is one whose every declaration can
be read one way.

| code | when |
|---|---|
| `no_prefixes` | nothing is registered, so nothing could be accepted |
| `no_roles` | no role is declared, so every identifier would be refused |
| `invalid_grammar` | the separator is not ASCII punctuation, or a bound is zero or inverted |
| `invalid_estate` | the estate name is not a lower-case token |
| `empty_prefix` | a registered or prohibited prefix is empty |
| `prefix_without_separator` | a prefix does not end with the separator, so its boundary is ambiguous |
| `duplicate_prefix` | the same prefix is declared twice |
| `ambiguous_prefix` | two prefixes overlap, or a registered and a prohibited prefix overlap |
| `invalid_role_name` | a declared role is not a role segment |
| `duplicate_role` | the same role is declared twice |
| `empty_dialect` | a prefix declares a dialect with no name |
| `invalid_dialect_name` | a declared dialect is not a name segment |
| `duplicate_dialect` | the same dialect is declared twice under one prefix |
| `empty_reason` | a prohibition carries no reason, so a refusal could not say why |
| `empty_field` | a cross-reference rule names no field |
| `empty_rule_roles` | a rule permits no role, so every value it saw would be a wrong role |
| `unknown_rule_role` | a rule permits a role the profile does not declare |
| `duplicate_rule` | two rules name the same field |

Reference findings are reported rather than refused, sorted by field, then value, then code:
`bare_slug` (a bare name with no prefix), `dangling` (no identifier of this profile at all),
`wrong_role` (an identifier of a role the rule does not permit) and `unresolved` (a permitted
identifier that names no declared target).

## Seams the caller supplies

- The profile: grammar, prefixes, dialects, roles, prohibitions and cross-reference rules, all
  typed data validated when the profile is built.
- The reference document: which fields are cross-reference fields, and the targets they may name.
- Nothing else. No JSON parser, no pattern language, no environment, no socket, no clock, so a
  caller with a registry in a file parses the file with its own parser and hands the result here.

## Example

```rust
use identifier_registry::{Classified, Identifier, Profile, Refusal};

fn main() -> Result<(), Box<dyn std::error::Error>> {
let profile = Profile::default_profile();
let classified = profile.classify("diverge:store:a1")?;
let identifier: &Identifier = match &classified {
    Classified::Identifier(identifier) => identifier,
    Classified::Declaration(_) => return Err("a declaration, not an identifier".into()),
};
assert_eq!(identifier.prefix().as_str(), "diverge:");
assert_eq!(identifier.dialect(), None);
assert_eq!(identifier.role().as_str(), "store");
assert_eq!(identifier.id().as_str(), "a1");
assert_eq!(identifier.to_string(), "diverge:store:a1");

let refusal: Refusal = match profile.classify("diverge:audit:a1") {
    Err(refusal) => refusal,
    Ok(_) => return Err("expected a refusal".into()),
};
assert_eq!(refusal.code(), "unknown_role");
Ok(())
}
```
