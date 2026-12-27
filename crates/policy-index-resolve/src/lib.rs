//! Policies indexed by the id each one declares, with an ambiguous index refused as a whole and a
//! fallback that reports itself as a fallback.
//!
//! A policy is addressed by the id written inside it, not by the name of the file it arrived in. An
//! index built that way is the only one that can tell a hand-authored policy from a runtime-written
//! one that declares the same id: both are in the index, and two policies for one id is not a
//! choice to make silently but a decision to refuse.
//!
//! ```text
//! sources: [(name, parsed document)] --declared ids--> index --request--> (document, resolved)
//! ```
//!
//! # The seam
//!
//! The policy source stays with the caller. This crate takes the parsed documents, the fallback id
//! and - per call - the strict flag. It reads no environment variable, opens no path, keeps no
//! cache and looks at no clock, so the same inputs give the same answer on every host and a test
//! needs no temporary directory. Documents arrive already parsed as a [`Value`]: there is no YAML
//! parser here, and a list root or a scalar root is a value the caller can build.
//!
//! # Which sources are read
//!
//! A source name is read when it is top level and ends in exactly `.yaml`. Every other name is
//! reported as [`Finding::IgnoredSource`], with [`IgnoredReason::NotTopLevel`] for a name carrying
//! a directory component and [`IgnoredReason::NotYaml`] for any other extension - `.yml` and
//! `.YAML` were skipped, not selected case-insensitively. The *directory* a name came from is still
//! the caller's: this rule only reproduces the source selection the index was built against, and
//! makes a skipped source visible instead of letting it quietly turn a real policy into a fallback.
//!
//! A policy whose declared id does not match `<id>.yaml` is indexed under its declared id, as it
//! was, and reported as [`Finding::FilenameMismatch`]. The reference wrote this to a log line the
//! caller of the index never saw; a finding is part of the answer.
//!
//! # The index
//!
//! [`build`] reads every selected document in sorted source order and keys the index by the id each
//! one declares. Two documents declaring one id, a document declaring no id, and a document whose
//! id is not text are each a [`Refusal`]: an ambiguous index returns no entries at all. Entries are
//! ordered by id byte-wise and findings by their own fields, so the order the documents arrived in
//! reaches neither.
//!
//! # Resolution, strictness, and the flag
//!
//! [`PolicyIndex::resolve`] answers with a [`Resolution`], which carries the requested id, the
//! designated fallback id, the policy in force and `resolved`. A declared id gives `resolved = true`
//! and its own source; an id nobody declares gives the fallback and `resolved = false`. The flag and
//! the requested id travel beside the document because the fallback's document contains its own
//! declared id: a caller holding only the document cannot tell that the id it asked for was
//! unknown. Recording only the document is how a fallback becomes invisible.
//!
//! [`PolicyIndex::load`] adds the strict flag as a call argument. In strict mode a resolution that
//! would have fallen back is [`Refusal::StrictFallback`] instead; the index itself is not changed,
//! so one index answers both modes and no process-wide strict setting can outlive a call.
//!
//! # Three ways a document declares no usable id
//!
//! | code | what arrived | the reference's answer |
//! |---|---|---|
//! | `id_missing` | no `tenant_id` field, or a root that is falsy and therefore an empty document | raised, "declares no tenant_id" |
//! | `id_empty` | `tenant_id` is empty text | raised, "declares no tenant_id" |
//! | `id_not_text` | `tenant_id` is null, a boolean, an integer, a sequence or a mapping | indexed under that value, or raised for an unhashable one |
//!
//! All three refuse the index; they are separate codes because one is an omission, one is an empty
//! declaration, and one is a value of the wrong type, and a reviewer fixes each differently. The
//! third is a **deliberate deviation**: the reference accepted an integer or boolean id and keyed
//! the index by that value, so a text request for `"7"` never found the policy declaring `7`, and a
//! sequence id raised from inside the index. Here an id must be text, and any other type is
//! refused with its type named.
//!
//! A non-empty text id is used exactly as written: it is not trimmed, so `" "` is a declared id,
//! and comparison is case-sensitive, so `Alpha` and `alpha` are different ids. Null is reported as
//! `id_not_text` rather than `id_missing` because the field is present and its value has a type;
//! the reference treated it as falsy, and the refusal is identical either way.
//!
//! # Root shapes
//!
//! A root that is falsy - null, `false`, `0`, empty text, an empty sequence, an empty mapping - is
//! read as an empty document, which is what the reference's `or {}` did; it then declares no id and
//! is `id_missing`. Any other root that is not a mapping is [`Refusal::DocumentNotMapping`], naming
//! the source. The reference raised `AttributeError` on a list root and its parser's own error on a
//! multi-document file; both are shapes rather than crashes here. A multi-document file never
//! reaches this crate at all - the caller's parser refuses it while reading - which is stated so a
//! reader does not look for a variant for it.
//!
//! A `tenant_id` key repeated inside one document is read as its **last** value, which is what the
//! parsers keep and what [`Value::get`] implements.
//!
//! # No cache, and no default document
//!
//! The reference cached its index process-wide and did not key the cache by the directory, so
//! pointing it at different policies and asking again returned the old index until it was forced to
//! rebuild. There is no cache here: [`build`] is a function of its arguments, and two builds over
//! different documents cannot see each other.
//!
//! The reference's loader also replaced an empty policy with a literal default document. No such
//! default exists here. A document that reached the index declared a non-empty text id, so the
//! branch was unreachable while the file was unchanged; a document with no id is an error at the
//! index, and a document that declares only its id loads as itself.
//!
//! # Refusal codes
//!
//! | code | rank | what happened |
//! |---|---|---|
//! | `document_not_mapping` | 0 | a non-falsy root that is not a mapping |
//! | `source_unnamed` | 1 | a source name is empty |
//! | `fallback_unnamed` | 2 | the fallback id is empty |
//! | `duplicate_source` | 3 | one source name was supplied twice |
//! | `id_missing` | 4 | a document declares no id |
//! | `id_empty` | 5 | a document declares an empty id |
//! | `id_not_text` | 6 | a document declares an id that is not text |
//! | `duplicate_id` | 7 | two documents declare one id |
//! | `no_policy_and_no_fallback` | 8 | the id is undeclared and the fallback is missing |
//! | `strict_fallback` | 9 | strict mode refused to fall back |
//!
//! When several faults are present, [`Refusal::least`] reports the lowest rank, and a tie is broken
//! by the variant's own fields - never by a rendered string.
//!
//! # Finding codes
//!
//! | code | what it says |
//! |---|---|
//! | `filename_mismatch` | the declared id does not match `<id>.yaml` |
//! | `ignored_source` | a source name was not read; the reason carries `source_not_top_level` or `source_not_yaml` |
//!
//! # Determinism
//!
//! Sources are read in sorted name order. Duplicate ids name their two sources in that order, so
//! `a.yaml` is always `first` and `z.yaml` always `second` for the same pair, whichever order they
//! arrived in. Entries are a [`BTreeMap`](std::collections::BTreeMap) keyed by id, and findings are
//! sorted by variant and fields. No index, sequence number, insertion counter or rendered string
//! decides an order.
//!
//! # Deviations from the reference
//!
//! 1. **No files, no environment, no cache.** The source directory was an environment variable
//!    read at import and the index was cached process-wide. Here documents, fallback id and strict
//!    flag are arguments. Reason: a crate that re-reads ambient state cannot be replayed and a
//!    cache that is not keyed by its inputs answers a question nobody asked.
//! 2. **An id must be text.** The reference accepted an integer or boolean id and made the index
//!    unaddressable by the text a request carries. Reason: an id a text lookup cannot find is not
//!    an id.
//! 3. **Falsy ids carry distinct codes.** One refusal, as before, but `id_missing`, `id_empty` and
//!    `id_not_text` say which fault it is.
//! 4. **A malformed document is a typed refusal naming its source.** The reference raised the
//!    parser's error or `AttributeError` depending on the shape. Reason: a caller cannot branch on
//!    an exception it did not choose, and an error without a source cannot be fixed.
//! 5. **A filename mismatch is a finding, not a log line.** The index result carries it.
//! 6. **Ignored sources are reported.** A `.yml` file or a nested source is named instead of
//!    disappearing, because a skipped file can turn a real policy into a fallback.
//! 7. **No default document.** The reference substituted one for an empty policy. Reason: a policy
//!    nobody wrote is not a policy, and the branch was unreachable while the index held.
//! 8. **Strictness is a parameter.** It was a keyword argument already, and it stays one instead of
//!    becoming module state.
//!
//! # Example
//!
//! ```
//! use policy_index_resolve::{PolicyDocument, Value, build};
//!
//! # fn main() -> Result<(), policy_index_resolve::Refusal> {
//! let documents = vec![
//!     PolicyDocument::new("alpha.yaml", Value::mapping([("tenant_id", Value::text("alpha"))])),
//!     PolicyDocument::new("gamma.yaml", Value::mapping([("tenant_id", Value::text("gamma"))])),
//! ];
//! let index = build(&documents, "gamma")?;
//! assert_eq!(index.ids(), ["alpha", "gamma"]);
//!
//! let hit = index.resolve("alpha")?;
//! assert!(hit.resolved());
//! assert_eq!(hit.source(), "alpha.yaml");
//!
//! let miss = index.load("nobody", false)?;
//! assert!(!miss.resolved());
//! assert_eq!(miss.requested(), "nobody");
//! assert_eq!(miss.id(), "gamma");
//! # Ok(())
//! # }
//! ```

#![deny(missing_docs)]

mod document;
mod error;
mod finding;
mod index;
mod value;

pub use document::{IgnoredReason, PolicyDocument};
pub use error::Refusal;
pub use finding::Finding;
pub use index::{PolicyEntry, PolicyIndex, Resolution, build};
pub use value::Value;
