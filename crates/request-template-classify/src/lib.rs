//! `request-template-classify` -- an offline classifier for requests seen at a web edge.
//!
//! Two pure functions, and nothing else:
//!
//! * [`normalise`] turns a raw request path into a **template**: the query is dropped, the path is
//!   percent-decoded once, long hex runs, long tokens and digit runs become placeholders, repeated
//!   slashes collapse, and an empty result becomes `/`.
//! * [`classify`] assigns a template a class from a fixed vocabulary, with a reason and a
//!   confidence.
//!
//! Reading the corpus and writing the table stay with the caller. This crate opens no socket, reads
//! no file, consults no clock and reads no environment variable, so two runs over the same records
//! produce the same rows and a test cannot flake on a second boundary.
//!
//! # The vocabulary
//!
//! `access` (ordinary traffic for the site's purpose), `error` (the edge or origin failed), `recon`
//! (probing for files and panels that are not there), `injection` (the request carries a payload),
//! `auth_probe` (an authentication or admin surface), `tooling` (an automated client that is not
//! attacking), `noise` (our own or known-benign automation), `unknown` (cannot tell from the
//! template).
//!
//! **`unknown` is an answer.** It is the ninth step of [`classify`], it carries confidence `0.0`, and
//! it is returned as a [`Class`] rather than as an error or an absent row. A table that drops its
//! `unknown` rows hides exactly the novelty it was built to surface, so nothing here can turn a
//! `unknown` into a refusal: only a malformed input returns an error.
//!
//! # The order, and why it is the contract
//!
//! First match wins. A sensitive path beats an auth surface, an auth surface beats a scanner user
//! agent, and a 5xx-only status set beats the routine paths -- so `/` under nothing but 500s is an
//! `error`, not an `access`. [`classify`] lists all nine steps in order.
//!
//! # What the caller supplies
//!
//! The reference hardcoded four lists that describe one deployment: the path its own automation
//! uses, the user agents of the scanners it watches, and the path prefixes and file suffixes it
//! considers worth probing -- several of which name other people's products. A reusable crate
//! cannot carry those, so they are data here ([`Rules`]), with a neutral default that names no
//! product and no estate: the generic auth vocabulary, generic file names, and **empty** scanner and
//! own-automation lists, because "which scanner matters here" and "which path is ours" are facts
//! about a deployment.
//!
//! The structural patterns -- hex runs, tokens, digits, slashes, traversal markers, injection
//! markers -- are not configuration: they are what a URL is, and they are compiled in.
//!
//! # Delegating a record group
//!
//! A caller grouping many records into one template per path passes the **whole set** of user
//! agents it saw ([`UserAgents`]), not the first one. A scanner wins if any observed agent is one,
//! so the verdict does not depend on the order the records arrived in. See [`UserAgents`].
//!
//! # Deviations from the reference, and why
//!
//! Every one of these is a gotcha the story named; the behaviour the reference had is recorded in
//! `tests/gotchas.rs` next to the behaviour here, so the divergence is a decision on the record
//! rather than a drift.
//!
//! 1. **The user agent is a set, not the first seen.** The reference kept the first record's user
//!    agent for a template and dropped the rest, so the same traffic in a different order could be
//!    `tooling` or `unknown`. [`UserAgents`] takes every observed agent and a scanner wins if any
//!    of them is one. This is the one difference that changes a verdict on a real corpus.
//! 2. **A negative status count is refused.** `{500: 1, 200: -1}` summed to zero, became one, and
//!    the 5xx count of one equalled it, so the reference called a malformed corpus `error`.
//!    [`Statuses::insert`] refuses the count with `negative_count` instead of letting it cancel a
//!    real one out.
//! 3. **A malformed input is a typed error, not an exception.** See [`ClassifyError`], and the note
//!    below on which malformed shapes the types make unrepresentable.
//!
//! # What is kept, quirks included
//!
//! Reproducing the reference matters more than tidying it, so these are kept and pinned:
//!
//! * **Normalisation erases some injection markers before classification.** Digit runs become
//!   `{n}`, so `/or 1=1` normalises to `/or {n}={n}` and no longer matches the `or ... 1=1` marker:
//!   it classifies as `unknown`. This is the reference's answer and it is kept, not fixed --
//!   classifying the decoded path before the replacements would change every template, and the
//!   template is the edge's lookup key. Both steps are pinned.
//! * **The query string is discarded**, so an injection carried only in the query is classified
//!   from the path alone: `/x?q=union+select` normalises to `/x` and is `unknown`. Classifying
//!   queries would be a new signal, not a port, so it is documented rather than added.
//! * **Traversal detection needs the marker.** `/x/..`, `/..`, `%5C`-style backslash forms and a
//!   decoded NUL are all `unknown`: the reference looked for `../`, `%2e%2e`, `%252e`,
//!   `/etc/passwd` and `%00`, and after one decode the NUL is a NUL byte, not the text `%00`.
//! * **`method` is ignored.** The reference took a `method` parameter, never read it, and always
//!   passed `GET`. Here there is no such parameter, so a method cannot change a class.
//! * **Status keys are matched by prefix.** `"5"` counts as a 5xx; `"0500"` does not.
//!
//! # The empty template
//!
//! [`normalise`] maps an empty result to `/`, which is the reference baker's rule. The edge-side
//! pass that consumes the same table does not: it looks up the empty string and misses. A caller
//! comparing this crate against a table the edge baked itself should expect exactly that one
//! disagreement, and should not read it as a bug in either side. See [`normalise`].
//!
//! # Malformed inputs
//!
//! The reference raised on five shapes. Four of them cannot be spelled here, which is the typed
//! answer rather than a runtime check:
//!
//! | the reference raised on | this crate |
//! |---|---|
//! | a path that is not a string | [`normalise`] and [`classify`] take `&str`; there is no other shape |
//! | `statuses=None` | [`Statuses::new`] is the empty set, which classifies as the reference did for an empty dictionary |
//! | a `None` count | [`Statuses::insert`] takes an `i64`, so a missing count is a compile error |
//! | an integer status key | [`Statuses::insert`] takes a `&str` key, because keys are matched by prefix |
//! | a string count | [`Statuses::insert_parsed`] parses the text a log line carries and refuses it with `count_not_an_integer` |
//!
//! What remains a runtime refusal is a negative count ([`ClassifyError::NegativeCount`]) and a total
//! that no longer fits in a `u64` ([`ClassifyError::TotalOverflow`]).
//!
//! # No panics, no ambient authority
//!
//! There is no `unwrap`, `expect`, `panic!`, indexing or slicing outside `#[cfg(test)]`: every run
//! of characters is walked with an iterator, every option is matched, and every sum is checked. The
//! decimal-digit predicate is hand-written and proved against `\p{Nd}` in `tests/unicode_digits.rs`
//! rather than depending on a pattern engine that can fail to compile at run time.
//!
//! # Example
//!
//! ```
//! use request_template_classify::{
//!     classify, normalise, Class, Reason, Rules, Statuses, UserAgents,
//! };
//!
//! fn main() -> Result<(), request_template_classify::ClassifyError> {
//!     // The query is dropped and digit runs become `{n}`.
//!     let template = normalise("/reports/2026/42?sort=asc");
//!     assert_eq!(template, "/reports/{n}/{n}");
//!
//!     let mut statuses = Statuses::new();
//!     statuses.insert("2", 40)?;
//!     let agents = UserAgents::of(["a-real-browser/1.0"]);
//!     let rules = Rules::neutral();
//!
//!     let verdict = classify(&template, &statuses, &agents, &rules)?;
//!     assert_eq!(verdict.class, Class::Unknown);
//!
//!     // The default auth vocabulary classifies a login surface without any deployment data.
//!     let login = normalise("/login?next=/settings");
//!     assert_eq!(login, "/login");
//!     let verdict = classify(&login, &statuses, &agents, &rules)?;
//!     assert_eq!(verdict.class, Class::AuthProbe);
//!     assert_eq!(verdict.reason, Reason::AuthEndpoint);
//!     Ok(())
//! }
//! ```

#![deny(missing_docs)]

pub mod classify;
pub mod normalise;
pub mod rules;
pub mod unicode;

pub use classify::{
    Class, ClassifyError, Confidence, Reason, Statuses, UserAgents, Verdict, classify,
};
pub use normalise::normalise;
pub use rules::{AuthRule, Rules};

/// The version of the rule set a verdict was made under.
///
/// Carried in the table beside every row so an edge can say which judgement set it is running.
pub const RULES_VERSION: &str = "rules-1";
