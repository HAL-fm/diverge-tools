# placement-check

Placement invariants a per-record schema cannot express. It takes both record collections, already
parsed, plus the identifier grammar and the root a lan intranet is expected to declare, and returns
a sorted list of findings. It reads no file, opens no socket, reads no clock and no environment, and
mutates neither collection.

## Inputs and outputs

`check(&[IntranetRecord], &[HostRecord], Rules) -> Findings`.

- `IntranetRecord::default().with_id("net:intranet:a").with_kind("lan").with_root("home.arpa.")`.
- `HostRecord::default().with_id("net:host:h1").with_intranet("net:intranet:a").with_addresses(...)`.
  `Addresses` is `Absent`, `NotAMap` or `Planes(BTreeMap<String, Allocation>)`, so a record that
  could not be read is expressible instead of fatal.
- `Rules::new(&Grammar::neutral())`, and `.with_root("home.arpa.")` to expect another root.

`Findings` answers `rows() -> &[Finding]`, `codes() -> Vec<&'static str>`, `len()` and `is_empty()`.
Findings are ordered by variant and then by field, and every collection inside one is sorted, so the
same records in any order answer the same list. Each finding carries its fields, never a sentence to
be parsed.

## Refusal codes

| code | what it means |
|---|---|
| `unknown_intranet` | a host's `intranet` is no intranet record's `id` |
| `duplicate_address` | `(intranet, plane, address)` is held by more than one host |
| `root_not_standard` | a kind `lan` intranet does not declare the expected root |
| `non_canonical_identifier` | an identifier does not match the grammar over the whole of its text |
| `duplicate_identifier` | one id appears in both collections, whose uniqueness set is shared |
| `role_mismatch` | an identifier carries the other collection's role |
| `no_intranet_records` | no intranet record is registered at all |
| `malformed_record` | a record could not be read: a field absent, or `addresses` not a map |

A `Grammar` that cannot be read is refused when it is built, with `empty_segment`, `not_printable`,
`has_separator` or `roles_collide`. A malformed identifier is not a refusal: `non_canonical_identifier`
carries an `IdFault` of `prefix`, `role` or `name` inside the finding.

## Seams the caller supplies

- `Grammar` - the prefix and both role spellings. `Grammar::neutral()` is `net:intranet:<name>` and
  `net:host:<name>`.
- The expected root. `DEFAULT_ROOT` is `home.arpa.`, a name reserved for a home network rather than a
  deployment's, and `Rules::with_root` replaces it.
- Both collections, built field by field with absence kept as absence. There is no loader and no
  file format here.

## Example

```rust
use placement_check::{
    Addresses, Allocation, Grammar, HostRecord, IntranetRecord, Rules, check,
};
use std::collections::BTreeMap;

let intranets = [
    IntranetRecord::default()
        .with_id("net:intranet:a")
        .with_kind("lan")
        .with_root("home.arpa."),
    IntranetRecord::default().with_id("net:intranet:b").with_kind("cloud"),
];
let hosts = [
    HostRecord::default()
        .with_id("net:host:h1")
        .with_intranet("net:intranet:a")
        .with_addresses(Addresses::planes(BTreeMap::from([(
            String::from("overlay"),
            Allocation::new("198.51.100.1"),
        )]))),
    HostRecord::default()
        .with_id("net:host:h2")
        .with_intranet("net:intranet:missing")
        .with_addresses(Addresses::planes(BTreeMap::new())),
];

let grammar = Grammar::neutral();
let findings = check(&intranets, &hosts, Rules::new(&grammar));

assert_eq!(findings.codes(), ["unknown_intranet"]);
assert_eq!(
    findings.rows(),
    [placement_check::Finding::UnknownIntranet {
        host: String::from("net:host:h2"),
        intranet: String::from("net:intranet:missing"),
    }]
);
```
