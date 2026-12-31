# config-render

Rendering for three surfaces of one installation - a resolver configuration, an identity plane and a
proxy configuration - each built from typed records rather than edited by hand, plus a drift gate per
surface and one fallback resolver. Every surface is a projection of records, so the same records
produce the same bytes whatever order they arrive in.

## Inputs and outputs

- `dns::render(&DnsDeployment, &Profile, &[HostRecord], &[AliasGroup])` returns `DnsRender { text,
  findings }`; `identity::render(&IdentityDeployment, &Profile, &[AgentRecord], &[PurposeRecord])`
  returns `IdentityRender { well_known, zone, entries, findings }`; `proxy::render(&ProxyDeployment,
  &Profile, &Purpose)` returns `ProxyRender` with one `RenderedFile` per document.
- `drift::dns_drift`, `identity_drift::identity_drift` and `proxy_drift::proxy_drift` return a
  `DriftReport`, whose `verdict()` is `Verdict::InSync` or `Verdict::Drift` and whose `text()` is a
  readable difference.
- `resolve::resolve(&ResolveRequest, &IdentityDeployment, &Profile)` returns a `Resolution` naming
  the `Source` that answered a name, its `attempts()`, and an optional `CacheEntry`.

## Refusal codes

| code | meaning |
|---|---|
| `unsafe-field` | a field carries a quote, whitespace, carriage return, line feed or `#` |
| `empty-field` | a field that reaches the output is empty |
| `invalid-name` | a value that has to be a DNS name is not one |
| `invalid-address` | a value that has to be an IP address is not one |
| `scoped-address` | an address carries a zone scope suffix |
| `invalid-network` | a value that has to be a network block is not one |
| `negative-number` | a numeric field is negative |
| `out-of-range` | a numeric field is outside the range it has to fit |
| `missing-field` | a part of a deployment that a renderer needs is absent |
| `duplicate-host-id` | a host record id appears twice |
| `name-collision` | one name would resolve to two addresses in one view |
| `missing-address` | a host publishes in a view and carries no address for it |
| `lan-name-without-zone` | a LAN-style name has no zone, so an alias inherits none |
| `duplicate-alias-group` | two alias groups name the same host |
| `duplicate-resource` | two resources of one kind carry one name |
| `multiple-transport-keys` | an agent carries more than one transport key for the plane |
| `invalid-public-key` | a public key is not 32 bytes written as 64 hexadecimal characters |
| `relay-mismatch` | a transport key names a relay that is not the deployment's |
| `community-mismatch` | a transport key names a community that is not the deployment's |
| `missing-purpose` | a published agent has no purpose record and the deployment requires one |
| `no-plane-entry` | a purpose record declares no entry for the plane |
| `wrong-role` | a purpose record gives the plane a role other than the one that may speak on it |
| `blank-purpose` | a purpose record carries no purpose text |
| `duplicate-agent-id` | an agent record id appears twice |
| `duplicate-agent-name` | an agent name appears twice, compared case-folded |
| `purpose-without-subject` | a purpose record carries no subject |
| `duplicate-purpose` | two purpose records name one subject |
| `agent-outside-prefix` | an agent id does not carry the profile's subject prefix |
| `invalid-identity-name` | an identity name is not a single DNS label |
| `no-ingress` | a purpose record carries no ingress block to render |
| `unsupported-middleware` | a middleware names a type the renderer does not know |
| `unknown-default-certificate` | the default certificate names one no record declares |
| `unsafe-path` | an output path is absolute, empty, or climbs out of its root |
| `txt-not-versioned` | a TXT record carries a protocol version the resolver does not accept |
| `missing-txt-field` | a TXT record is missing a field the resolver requires |
| `repeated-txt-field` | a TXT record carries one field twice |
| `invalid-key` | a key is neither 64 hexadecimal characters nor base64 of 32 bytes |
| `invalid-base64` | a base64 value is not strict base64 |
| `json-parse` | a document is not JSON, or not the JSON shape it has to be |
| `missing-document-field` | a document is missing a field the reader requires |
| `identity-not-published` | the published document carries no identity with this name |
| `unreadable` | a source the caller read and could not use; the detail is the caller's message |

Two facts are findings rather than refusals, because neither changes what a name resolves to:
`alias-unknown-host` and `duplicate-name`.

## Seams the caller supplies

`Profile` carries the vocabulary - zones, view names, which views are local-network views, header
comments, plane and role labels, default TTL, port and verbosity, output paths - with neutral
defaults that name no product. Records arrive typed; nothing here parses a document it is given as
text. The live surface, the DNS answer, the cache and the current instant are caller arguments, and
the crate has no clock, filesystem, socket or subprocess: applying, reloading, probing and storing
the cache stay with the caller.

## Example

```rust
use std::collections::BTreeMap;

use config_render::{
    dns, dns_drift, DnsDeployment, HostRecord, Profile, Scope, ServerWiring, Verdict,
};

fn main() -> Result<(), config_render::Error> {
    let mut addresses = BTreeMap::new();
    addresses.insert("lan".to_owned(), "192.0.2.10".to_owned());
    let mut scopes = BTreeMap::new();
    scopes.insert(
        "lan".to_owned(),
        Scope {
            publish: true,
            ptr: None,
        },
    );
    let host = HostRecord {
        id: "host-a".to_owned(),
        fqdn: "host-a.example.com".to_owned(),
        lan_name: Some("host-a.example.com".to_owned()),
        zone: "example.com".to_owned(),
        addresses,
        scopes,
    };
    let deployment = DnsDeployment {
        server: ServerWiring {
            interfaces: vec!["192.0.2.53".to_owned()],
            ..ServerWiring::default()
        },
        views: vec!["lan".to_owned()],
        local_zones: vec!["example.com".to_owned()],
        ..DnsDeployment::default()
    };

    let render = dns::render(&deployment, &Profile::default(), &[host], &[])?;
    assert!(render.text.contains("local-data: \"host-a.example.com 300 IN A 192.0.2.10\""));
    assert!(render.findings.is_empty());

    // The gate compares the surface it renders with the surface the caller read.
    let report = dns_drift(&render.text, &render.text);
    assert_eq!(report.verdict(), Verdict::InSync);
    let drift = dns_drift(&render.text.replace("192.0.2.10", "192.0.2.11"), &render.text);
    assert!(drift.is_drift());
    Ok(())
}
```
