# tenant-boundary

Fail-closed tenant scope validation. A tenant is described by the identity scope its principals are
authenticated in, the storage scope its records live under, the routing subdomain it answers on, its own
network identifier, and the peers it may reach. This crate checks every one of them against a stated
grammar and returns a `TenantContext`, a value that cannot be constructed any other way, or a refusal
with a stable code.

## Inputs and outputs

- `Declaration::new(realm, scope, subdomain, network)` is the four required values as text;
  `.peering_with(&["net-shared-02", "net-shared-01"])` declares the peers. The declaration is borrowed
  text, not owned.
- `TenantContext::validate(&Declaration) -> Result<TenantContext, Refusal>` checks in a fixed order:
  realm, scope, subdomain, network, then every peer, then self-peering.
- `TenantContext::realm()`, `scope()`, `subdomain()`, `network()`, `peers()` and `tenant_id()` read the
  validated context. `Peers` is deduplicated on the normalised identifier and ordered by it, and
  `names()`, `as_slice()`, `len()`, `is_empty()` and `contains(network)` read it.
- `TenantContext::assert_same_tenant(&other) -> Result<(), Refusal>` compares the identity scope and
  the storage scope only, and reports every boundary that differs in `realm`-then-`scope` order.
- Each field can also be validated on its own through `Realm::validate`, `Scope::validate`,
  `Subdomain::validate`, `Network::validate` and `PeerNetwork::validate`, which return the typed
  identifier or a refusal.

The three grammars are exported so a caller can check a value it did not hand to a declaration:
`IDENTIFIER_PATTERN` with `IDENTIFIER_MAX`, `SCOPE_PATTERN` with `SCOPE_MAX`, and `SUBDOMAIN_PATTERN`
with `SUBDOMAIN_MAX`.

## Refusal codes

| code | what it means |
|---|---|
| `blank_name` | a value carries nothing but ASCII space, or nothing at all |
| `control_character` | a value carries an ASCII control character: NUL, a tab, a newline |
| `non_ascii_name` | a value carries a non-ASCII character |
| `path_traversal` | a value carries `..`, or a separator a single-segment field cannot hold |
| `name_too_long` | a value is longer than its field's bound |
| `invalid_grammar` | a value does not match its field's pattern |
| `self_peering` | the tenant's own network is among its peers |
| `cross_tenant` | two contexts disagree on the identity or the storage scope |

Every value runs the same fault ladder before its grammar is applied: blank, then control character,
then non-ASCII, then path traversal, then the bound, then the grammar. A refusal names the field it is
about and quotes the refused text with escape sequences, so a value carrying a newline cannot split the
log line it is reported on. When several things are wrong the refusal is chosen by the rule order and,
within peers, by the faulty peer whose declared text sorts lowest.

## Seams the caller supplies

None: the crate owns no seam because it owns nothing to inject. The declaration is text the caller
already has, and the result is a value. No environment, file, socket, process, clock or `unsafe` is
touched, and there are no panicking assertions in `src/`.

That is safe because the type is the boundary: a `TenantContext` cannot exist without having passed
every check, so a caller that holds one is holding the proof. Nothing is defaulted to get there, and
the free-form metadata bag the reference carried is deliberately absent, because an untyped map is a
way for unchecked configuration to reach a type whose point is that its values were checked.

## Example

This is the crate's own doctest, with the hidden `main` wrapper written out.

```rust
use tenant_boundary::{Declaration, Refusal, TenantContext};

fn main() -> Result<(), Refusal> {
    let context = TenantContext::validate(
        &Declaration::new("alpha-corp", "tenants/alpha", "alpha-fleet", "net-alpha")
            .peering_with(&["net-shared-02", "net-shared-01"]),
    )?;

    assert_eq!(context.tenant_id().to_string(), "alpha-corp::alpha-fleet");
    assert_eq!(context.peers().to_string(), "[net-shared-01, net-shared-02]");
    Ok(())
}
```
