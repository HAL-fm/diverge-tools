# hyperdex-search

Search over a knowledge corpus merged from several stores. A `Broker` consults providers in the
order the caller declared them, treats the first provider that holds a key as that key's authority,
and reports a provider that fails or answers with the wrong shape as failed rather than losing the
whole merge. Ranking is descending by `(score, key)` with score zero dropped; a question match counts
three and an answer match counts one. A walk follows declared links from the best matches, bounded by
a depth and a limit. One markdown document becomes one entry through `ingest_document`.

## Inputs and outputs

`tokens(&str, &Profile)` returns a `BTreeSet<String>`; `score`, `rank` and `best` work over a
`Corpus` (a `BTreeMap<String, Entry>`); `retrieve(&Corpus, query, depth, limit, &Profile)` returns
`Vec<Retrieved>` - each row a key, an `Entry` and the level it was reached at. `answer(body, &Corpus,
&Profile)` returns a `Reply` for a command body. `Broker::snapshot(now_ms, force)` returns a
`Snapshot { entries, statuses, stale }`, and `ingest_document(&Document, &Profile)` returns an
`Ingested { key, entry }`.

## Refusal codes

| code | meaning |
|---|---|
| `missing_prefix` | `answer` was given a body with no command prefix, so there is no command to route |
| `reserved` | the command belongs to the caller, which has the store or message history it needs |
| `dependencies_not_a_list` | a row's dependency field is not a list, so the edge list would be corrupt |
| `wrong_shape` | a provider answered with something that does not hold entries; reported per provider |
| `no_prose` | a document has no opening paragraph to quote, so it produces no entry |

A store that fails reports its own code unchanged, as `<code>: <detail>`, in the provider's `Status`.

## Seams the caller supplies

`Provider` is the seam a store arrives through, so credentials, HTTP, files and version control stay
inside the caller's implementation. Provider answers arrive already decoded as `Row`s or
`StateEvent`s, with fields the caller could not read marked `Decoded::Unreadable`. A document arrives
as text plus a path and provenance strings. The cache is measured from an instant the caller passes
in milliseconds, and the TTL is the caller's. `Profile` carries every word the crate would otherwise
hardcode: key root, default domain, stop words, subject urn prefix and kind table, folder table,
event kind and command words.

## Example

```rust
use hyperdex_search::{retrieve, tokens, Corpus, Entry, Profile};

let mut corpus = Corpus::new();
corpus.insert(
    "lease".to_owned(),
    Entry::new("how long is a lease held", "for one session")
        .with_links(vec!["renewal".to_owned()]),
);
corpus.insert(
    "renewal".to_owned(),
    Entry::new("how is another attempt recorded", "the loop writes a new row"),
);

let profile = Profile::default();
assert_eq!(tokens("lease held", &profile).len(), 2);

// Depth one shows the matching entry; depth two follows its declared link.
let rows = retrieve(&corpus, "lease held", 2, 6, &profile);
assert_eq!(rows[0].key, "lease");
assert_eq!(rows[0].level, 1);
assert_eq!(rows[1].key, "renewal");
assert_eq!(rows[1].level, 2);
assert_eq!(retrieve(&corpus, "lease held", 1, 6, &profile).len(), 1);
```
