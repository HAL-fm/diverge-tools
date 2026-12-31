# naming-profile

Identifier classification against a registry supplied as data, plus the layer that keeps one
deployment's vocabulary out of the crate. A `Registry` takes a JSON document and classifies tokens
against the prefixes it declares; a `Profile` maps generic roles to prefixes, with the default profile
minting `diverge:<role>:<id>` for records and `urn:diverge:<platform>:<kind>:<id>` for the subject
identifiers themselves.

## Inputs and outputs

- `Registry::from_json(text) -> Result<Registry, Error>` and `Registry::from_value(&Json)` compile a
  registry. Prefixes are held longest first, so a nested prefix is never shadowed by its parent.
- `Registry::classify(&str) -> Verdict`. `Verdict::Ok { prefix, role }` means the token is an instance
  of a registered prefix. `Verdict::Info { code, detail }` means it is a prefix mention or a namespace
  declaration rather than an instance. `Verdict::Denied { code, detail }` is a coded refusal.
  `is_ok()` and `code()` read a verdict; `code()` is `None` only for an accepted instance.
- `Registry::in_scope(&str)`, `match_prefix(&str)`, `watch_list()` read the registry without deciding.
- `Profile::default_profile()` is the generic profile. `Profile::default_profile_for_estate("acme")`
  is the same shape under the caller's own name, and refuses a name that is not
  `[a-z0-9][a-z0-9-]{0,30}`. `Profile::from_registry(&Registry)` derives a profile from the `class`
  of each prefix, refusing a class two prefixes both carry.
- `Profile::prefix_for(role)`, `resolve_role(name)`, and `Profile::to_role_registry() -> Result<Registry,
  Error>`, which renders a role-only registry. `role_of(&Registry, token) -> Option<String>` is the
  one-line form of "which role does this token carry".

`Profile::to_role_registry` enforces strictly less than the registry a profile was derived from: a
role binding has nowhere to put a prohibited prefix, a declaration pattern, a kind grammar, a
`platforms` list or a `subject_prefix`, so no dialect check runs. Use it to classify role-shaped
identifiers, never as a substitute for a verifier's registry.

## Refusal codes

The codes are the reference classifier's, returned on `Verdict::code()`:

| code | verdict | what it means |
|---|---|---|
| `DECLARATION` | info | the token names a registered prefix or declares a namespace root, so it is not an instance |
| `I6/PATTERN` | denied | the prefix is registered but the token does not match its declared pattern, or any declared kind sub-grammar |
| `I6/UNREGISTERED` | denied | no registered prefix covers the token; registration precedes use |
| `I6/UNREGISTERED-DIALECT` | denied | the platform dialect in a subject identifier is not in that prefix's declared `platforms` vocabulary |
| `PROHIBITED` | denied | the token starts with a prefix declared prohibited; the detail names the replacement |

A registry or profile that cannot be compiled returns `Error`, which carries a rendered message and no
code: a registry that half-loads is a registry whose vocabulary nobody knows, so there is no partial
load to route.

## Seams the caller supplies

There is no trait, and one injected value: the registry document. It arrives as text or as parsed JSON
that the caller read from its own storage, so an operator who parses JSON keeps their parser and the
crate opens no file, reads no environment variable and consults no clock. Regex compilation is the
crate's, because a pattern is part of the vocabulary rather than part of the caller's environment.

That is safe because loading fails closed on the one ambiguity that matters: if several prefixes
declare a `platforms` vocabulary and no `subject_prefix` names the subject root, the load is refused
rather than guessing which vocabulary to check. A profile that cannot be derived from a registry,
because one `class` is carried by two prefixes, is refused for the same reason.

## Example

This is the crate's own doctest, verbatim.

```rust
use naming_profile::{Profile, role_of};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // The default profile maps generic roles to prefixes; it declares no estate vocabulary.
    let profile = Profile::default_profile();
    assert_eq!(profile.prefix_for("participant"), Some("diverge:participant:"));

    // A profile renders as a role-only registry, so the classifier reads it as data.
    let registry = profile.to_role_registry()?;
    let verdict = registry.classify("diverge:participant:alpha");
    assert!(verdict.is_ok());
    assert_eq!(
        role_of(&registry, "diverge:participant:alpha").as_deref(),
        Some("participant")
    );

    // A token no registered prefix covers is refused with the reference's code.
    assert_eq!(
        registry.classify("urn:other:thing:1:2").code(),
        Some("I6/UNREGISTERED")
    );
    Ok(())
}
```
