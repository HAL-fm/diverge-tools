//! `anecdote-render` -- one telemetry event turned into a short human narrative.
//!
//! [`synthesize`] takes one event, one template table and, optionally, a typed fault class and a
//! typed decision, and returns an [`Anecdote`]: an identifier, a headline, a narrative, a preview
//! the caller has already sanitized, the impact and the guidance, the bulletins, a log link and
//! `action_required`.
//!
//! Everything that is not logic arrives as data or as an argument: the template text, the marker
//! lists that name a deployment's own vocabulary, the preview, the instant that stands in for a
//! missing timestamp. The crate opens no socket, reads no file, reads no environment variable and
//! **never reads a clock**, so two runs over the same request produce the same bytes.
//!
//! # The selection order is the contract
//!
//! 1. An explicit fault class, when it names a class, selects that class's template
//!    ([`Selector::ExplicitClass`]).
//! 2. Otherwise the decision's fault class, when it names one ([`Selector::DecisionClass`]).
//! 3. The literal `unclassified` selects the unrecognised template ([`Selector::Unclassified`]),
//!    even when the message would have matched a class marker.
//! 4. Otherwise the first class whose markers appear in the message, in the declared class order
//!    ([`Selector::Pattern`]).
//! 5. Nothing matched: the generic template ([`Selector::Generic`]), whose severity is `HIGH` at or
//!    above status 500 and `MEDIUM` below it.
//!
//! The order of [`FaultClass::ALL`] *is* the first-match order, and it decides ambiguous messages:
//! `could not connect to server: token signature invalid` is a database fault because the database
//! class is declared before the authentication class. [`Anecdote::selector`] says which of the five
//! steps chose the template, so a misspelt fault class is visible as a fall through to step 4 or 5
//! rather than as a silent substitution.
//!
//! # What the caller supplies
//!
//! * the event ([`Event`]) -- the raw message, the tenant, the container, the host, the timestamp,
//!   the status code and the bridge protocol, each as a [`Field`], because the reference rendered
//!   whatever shape it found and this crate has to tell text from everything else;
//! * the templates ([`Templates`]) -- the six class templates, the unclassified and generic text,
//!   the log-link template and the marker lists, all as data;
//! * the sanitized preview ([`Request::preview`]) -- the raw message already put through the
//!   caller's sanitizer, capped here at [`MAX_PREVIEW_CHARS`];
//! * the instant that stands in for a missing timestamp ([`Request::now`]), as the same ISO-8601
//!   text the event carries.
//!
//! Event ingestion, sanitization, the clock and delivery stay with the caller.
//!
//! # Deviations from the reference, and why
//!
//! Every one of these is a gotcha the story named. The reference's answer is recorded beside this
//! crate's in `tests/gotchas.rs`, so a reader can tell a decision from a drift.
//!
//! 1. **A missing timestamp no longer reads the clock.** The reference fell back to the wall clock,
//!    so the same event rendered differently on every call. Here [`Request::now`] supplies the
//!    instant, and when it is absent the fixed marker `just now` is rendered. The crate has no way
//!    to read a clock at all.
//! 2. **An offset is converted to UTC.** The reference parsed `2026-10-31T01:02:03-05:00` and
//!    labelled the local wall clock `UTC`, which was wrong by the offset. Here the offset moves the
//!    reading: that value renders `06:02:03 UTC`. A value with no offset, `Z`, or `+00:00` is
//!    unchanged.
//! 3. **An unknown fault class is reported, not hidden.** The reference let an unknown explicit
//!    class fall through to the marker scan *and* discarded a known decision class on the way
//!    (measured). The fall through is kept for parity, and [`Anecdote::selector`] names the step
//!    that actually chose the template.
//! 4. **Malformed input is a typed error.** See [`RenderError`]: a field that is not text, a status
//!    that is not an integer, a score that is not a number, an answer that is not an object, a
//!    score that is not finite or not in `0.0..=1.0`, and a template placeholder the crate does not
//!    know each carry a stable code. The reference raised on most of them and silently accepted the
//!    rest.
//! 5. **The sanitizer is the caller's, not a second implementation here.** The preview is handed in
//!    already sanitized and is only capped here. Redaction is one implementation in the crate that
//!    owns it; a Wave 1 crate that ported a copy would be a second answer to the same question.
//! 6. **A template is filled exactly once.** The reference's generic template was an f-string and
//!    then went through `format` a second time, so a container named `{status_code}` was expanded
//!    on the generic path and left alone on every other path. Here every template is data and is
//!    filled in one pass: a substituted value is never scanned again, so `{container}` in a
//!    container name stays `{container}` on every path.
//! 7. **The deployment's vocabulary is the caller's.** The reference's text named a log viewer, a
//!    chat protocol, two bridge framework families, four messaging products, a classifier field and
//!    a placeholder host. None of that is in this crate: the text is neutral, the marker lists are
//!    [`Templates::with_marker`], and the log link is [`Templates::with_log_url`].
//! 8. **A field that is not text is refused, not rendered.** The reference interpolated Python's
//!    rendering of whatever it found -- a numeric bridge field became `5`, a boolean `True`, a null
//!    tenant `None`. A number where a name belongs is a malformed payload here, so it is refused
//!    with `field_not_text` rather than printed into a customer-facing sentence.
//!
//! Two reference behaviours are kept, quirks included, because they are observable and a caller
//! comparing the two implementations should see them: marker matching is a **substring** test, so
//! `oom` matches inside `boom`, and the **class order** decides an ambiguous message.
//!
//! # Refusals are ordered
//!
//! When several fields are malformed the first one in this order is refused, so the same payload
//! always answers the same code: the tenant, the raw message, the container, the host, the status
//! code, the bridge protocol, the templates, then the decision's scores.
//!
//! # No panics, no ambient authority
//!
//! There is no `unwrap`, `expect`, `panic!`, indexing or slicing outside `#[cfg(test)]`. Text is
//! walked with a byte cursor that returns `Option` at every step, arithmetic that could overflow is
//! `checked`, no integer is produced by a truncating cast, and the timestamp parser validates every
//! field before it is used. One consequence is worth stating: a score that is not finite or not in
//! `0.0..=1.0` is refused rather than compared, because `NaN` would make the comparison answer
//! `false` for a reason no caller could see.
//!
//! # Example
//!
//! ```
//! use anecdote_render::{synthesize, Event, FaultClass, Request, Selector, Severity, Templates};
//!
//! fn main() -> Result<(), anecdote_render::RenderError> {
//!     // Every field is a `Field`, so the render can tell text from a number.
//!     let event = Event::new("could not connect to server: connection refused")
//!         .with_tenant("tenant:acme")
//!         .with_container("checkout-api")
//!         .with_hostname("node-1")
//!         .with_timestamp("2026-05-04T12:00:00Z")
//!         .with_status(503);
//!
//!     // The neutral table names no deployment. A caller adds its own words here.
//!     let templates = Templates::neutral();
//!     let request = Request::new(&event, &templates, "connection refused by the pool");
//!     let anecdote = synthesize(&request)?;
//!
//!     // The marker scan matched the database class first, and says so.
//!     assert_eq!(
//!         anecdote.selector,
//!         Selector::Pattern(FaultClass::DbConnectionExhaustion)
//!     );
//!     assert_eq!(anecdote.anecdote_id, "DB_CONNECTION_EXHAUSTION");
//!     assert_eq!(anecdote.severity, Severity::High);
//!     assert!(anecdote.headline.contains("Database Connection Congestion"));
//!     assert_eq!(anecdote.sanitized_preview, "connection refused by the pool");
//!     Ok(())
//! }
//! ```

#![deny(missing_docs)]

mod decision;
mod event;
mod narrative;
mod templates;
mod timestamp;

pub use decision::{Answer, Decision};
pub use event::{Event, Field};
pub use narrative::{
    Anecdote, MAX_PREVIEW_CHARS, RenderError, Request, Selector, Verbosity, synthesize,
};
pub use templates::{
    ClassTemplate, FaultClass, GENERIC_ID, GenericTemplate, Severity, Templates, UNCLASSIFIED_ID,
};
