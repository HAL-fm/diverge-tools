//! `hyperdex-search` - search over a knowledge corpus merged from several stores.
//!
//! Four things live here, and nothing else does:
//!
//! * the **merge** ([`Broker`]): providers are consulted in the order the caller declared them,
//!   the first provider that holds a key is that key's authority, a provider that fails or answers
//!   with the wrong shape contributes nothing and is reported as failed, and the merged corpus is
//!   cached for a TTL measured from an instant the caller supplies;
//! * the **ranking** ([`tokens`], [`score`], [`rank`]): a query is tokenised, each entry's question
//!   matches count three and its answer matches count one, and the order is descending by
//!   `(score, key)` with score zero dropped - a total order, so the answer does not depend on the
//!   order entries were inserted in;
//! * the **walk** ([`retrieve`]): the three best-scoring entries are level 1, each entry's declared
//!   links are followed while the level is under the depth, and the walk stops at the limit;
//! * the **extraction** ([`ingest_document`]): one markdown document becomes one entry - its title,
//!   its opening prose paragraph, the urn dependencies it declares, a citation and its provenance.
//!
//! # The seams
//!
//! Everything with a side effect stays with the caller. A store arrives as a [`Provider`]
//! implementation, so credentials, HTTP, files and git are inside it and never inside this crate.
//! A provider's entries arrive already decoded as [`Row`]s or [`StateEvent`]s, with the fields the
//! caller could not read marked [`Decoded::Unreadable`]. A document arrives as text, its path and
//! its provenance strings. The instant arrives as milliseconds, the TTL as milliseconds, and the
//! reply leaves through whatever transport the caller has. There is no clock here, no file, no
//! socket, no environment variable, no process id and no randomness.
//!
//! # The vocabulary is data
//!
//! Every word this crate would otherwise hardcode is a field of [`Profile`]: the key root, the
//! default domain, the stop-word list, the subject-urn prefix and its kind table, the folder table
//! that names a domain from a path, the node event kind, the command prefix and the command words.
//! [`Profile::default`] is neutral - `entry` as the key root, `diverge:<role>:<id>` as the node event
//! kind, `urn:diverge:<kind>:<id>` as a subject urn - and a deployment supplies its own at
//! start-up. Nothing in the source names an estate.
//!
//! # The gotchas, as resolved
//!
//! Each of these was measured against the reference before it was decided; each has a test in
//! `tests/gotchas.rs` that records the reference's answer beside this crate's.
//!
//! **1. A provider that answers with the wrong shape fails alone.** The reference's guard covered
//! only a raising `load`, so a `None` answer raised `TypeError` and a list raised `AttributeError`
//! *after* the guard and took the whole merge with it (measured). The shape is a value here
//! ([`ProviderResult::WrongShape`]) and it is treated exactly as a failure: that provider
//! contributes nothing, is reported with `wrong_shape`, and every other provider still answers.
//! The regression test was shown red against an implementation that aborted the merge the way the
//! reference did.
//!
//! **2. A malformed state event is skipped and counted.** A node event with content but no address
//! raised `KeyError` out of the provider and lost every good entry beside it (measured). It is
//! skipped and counted in [`Projection::skipped`], so the loss is visible without the corpus being
//! lost. An event of another kind, and a cleared event, are not malformed: they are simply not
//! entries.
//!
//! **3. A dependency field that is not a list fails its provider.** The reference iterated a string
//! into one-letter links - `notalist` became nine links of one character (measured) - which is a
//! silent corruption of the edge list a depth walk depends on. It is refused with
//! `dependencies_not_a_list` and the provider is reported failed, which leaves the other stores
//! answering under rule 1.
//!
//! **4. A cached entry cannot be edited by a caller.** The reference copied the dict and shared the
//! bodies, and `get` returned the stored body, so a caller could change a cached answer in place.
//! Every accessor returns owned copies ([`Entry`] is `Clone` and every field is owned).
//!
//! **5. A legacy reference without a key is skipped, not fatal.** The reference raised `KeyError`
//! in `fields` for a nested `entries` item that had no `key` (measured). Such an item is skipped
//! and counted in [`Entry::skipped_refs`], and the rest of the entry's links survive.
//!
//! **6. An empty scope keeps the whole command.** `!find story:` drops its empty remainder and
//! searches for the word `story`, so it ranks the story entries rather than naming a domain and
//! searching nothing (measured). This is kept: it is useful and harmless.
//!
//! **7. A body without the prefix is refused.** The reference sliced the prefix's length off
//! whatever it was given, so `lease` searched for `se` and answered nothing (measured, and it did
//! not raise). It is [`AnswerError::MissingPrefix`] here. The prefix itself is compared
//! case-insensitively, as the reference's transport gate compared it, so the remainder is always
//! taken after the prefix and never at a fixed offset.
//!
//! **8. An empty frontmatter block is not a block.** `---` immediately followed by `---` is left in
//! the body (measured), because the closing delimiter must be preceded by a newline inside the
//! block. Kept, and pinned.
//!
//! **9. The fallback paragraph must be prose too.** The reference's fallback ignored the prose
//! thresholds, so a badge URL or a 24-character line became an answer and only
//! [`MIN_ANSWER_CHARS`] could stop it (measured). The fallback is kept and the same thresholds are
//! applied to it, so a document with no prose is skipped rather than quoted as a URL.
//!
//! **10. An underscore inside a word survives cleaning.** The reference removed it with the
//! emphasis, so `snake_case_name` became `snakecasename` while [`tokens`] kept the underscores
//! (measured) and a query for the visible word matched nothing. Underscores between two letters are
//! now kept; emphasis markers are still removed.
//!
//! **11. A total failure keeps the last good corpus and marks it stale.** The reference cached the
//! empty merge for a full TTL (measured), so one bad instant denied every answer for a minute. Here
//! the last good corpus is returned with [`Snapshot::stale`] set, the cache is not refreshed, and
//! the next call asks the stores again.
//!
//! **12. The clock, the files and the stores are the caller's.** The instant, the TTL, the
//! documents and every store answer arrive as arguments.
//!
//! **13. The vocabulary is profile data.** See above; the reference's estate words, its key root,
//! its urn prefix, its folder table and its command prefix are all [`Profile`] fields here.
//!
//! # Determinism
//!
//! The same inputs produce the same ranking, the same walk and the same rendered views, whatever
//! order the corpus was assembled in. The corpus is a `BTreeMap`, the ranking is the total order
//! `(score, key)`, and the walk is breadth-first with roots in rank order and links in declared
//! order - an order a caller shows, which is why it is not sorted. No rendered string is ever used
//! as an identity or as a tie-break.
//!
//! # No panics
//!
//! There is no `unwrap`, `expect`, `panic!`, `unreachable!`, `todo!`, no indexing and no slicing
//! outside `#[cfg(test)]`. Text is walked by character with `get` at every step, arithmetic that
//! could overflow is `checked` or `saturating`, no caller value is narrowed by a truncating cast,
//! and every malformed input the reference raised on is a typed value here
//! ([`ProviderError`], [`AnswerError`], [`IngestSkip`], [`Decoded::Unreadable`]). The walk's limit
//! is clamped at [`MAX_RETRIEVE_LIMIT`] and `clip` allocates no more than the text it was given.
//!
//! # Example
//!
//! ```
//! use hyperdex_search::{retrieve, tokens, Corpus, Entry, Profile};
//!
//! let mut corpus = Corpus::new();
//! corpus.insert(
//!     "lease".to_owned(),
//!     Entry::new("how long is a lease held", "for one session")
//!         .with_links(vec!["renewal".to_owned()]),
//! );
//! corpus.insert(
//!     "renewal".to_owned(),
//!     Entry::new("how is another attempt recorded", "the loop writes a new row"),
//! );
//!
//! let profile = Profile::default();
//! assert_eq!(tokens("lease held", &profile).len(), 2);
//!
//! // Depth one shows the matching entry; depth two follows its declared link.
//! let rows = retrieve(&corpus, "lease held", 2, 6, &profile);
//! assert_eq!(rows[0].key, "lease");
//! assert_eq!(rows[0].level, 1);
//! assert_eq!(rows[1].key, "renewal");
//! assert_eq!(rows[1].level, 2);
//! assert_eq!(retrieve(&corpus, "lease held", 1, 6, &profile).len(), 1);
//! ```

#![deny(missing_docs)]

mod answer;
mod broker;
mod entry;
mod ingest;
mod profile;
mod projection;
mod search;

pub use answer::{AnswerError, Reply, answer, help};
pub use broker::{Broker, Provider, ProviderLoad, ProviderResult, Shape, Snapshot, Status};
pub use entry::{Corpus, Entry};
pub use ingest::{
    DEFAULT_CLIP_LIMIT, Document, FALLBACK_LIMIT, Frontmatter, FrontmatterValue, IngestSkip,
    Ingested, MIN_ANSWER_CHARS, MIN_PROSE_ALPHA, MIN_PROSE_CHARS, clip, dependency_key, domain_for,
    ingest_document, opening_paragraph, slug_for, split_frontmatter,
};
pub use profile::{Commands, Profile};
pub use projection::{
    Decoded, Projection, ProviderError, Row, StateEvent, project_events, project_rows,
};
pub use search::{
    DEFAULT_RETRIEVE_LIMIT, MAX_RETRIEVE_LIMIT, ROOT_LIMIT, Retrieved, best, rank, retrieve, score,
    search_reply, tokens,
};
