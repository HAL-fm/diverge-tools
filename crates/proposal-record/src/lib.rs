//! `proposal-record` -- one auditable record per proposal.
//!
//! A message arrives, something asks a model what to do about it, and the model answers with calls.
//! This crate turns that moment into a single [`Record`]: when it happened, who sent it, what was
//! asked, which run mode was in force, the model's confidence and reasoning as **advisory** fields,
//! and every call with an outcome that can be read from the call itself.
//!
//! Nothing else is here. Reading the message, invoking the model, reading the clock and writing the
//! file stay with the caller; the crate takes what the caller measured and returns the record (see
//! [Seams](#seams)).
//!
//! # The record
//!
//! | field | meaning |
//! |---|---|
//! | `at` | the instant the caller supplies, checked for RFC 3339 shape |
//! | `event` | always `tool_call` |
//! | `from`, `subject` | from the parsed message |
//! | `query` | the body, else the subject, else `(empty)` |
//! | `run_mode` | the mode in force, one of `echo-only` or `execute` |
//! | `confidence`, `reasoning`, `function_calls` | copied from the model result, `null` when absent |
//! | `calls` | each call's own fields, in the model's order, plus a derived `outcome` |
//! | `elapsed_s` | the elapsed time the caller measured, rounded to two decimals |
//! | `malformed_results` | how many entries of the model's `results` were not objects |
//! | `outcome` | `no_proposal`, or one outcome per call in call order |
//! | `source` | the caller's label, present only when the caller supplied one |
//!
//! Keys serialise sorted, so two records built from the same inputs are byte-identical.
//!
//! # The outcome is read from the call, never from the model's confidence
//!
//! [`CallOutcome`] has four values, and every one of them is a function of the call's own fields:
//!
//! * [`CallOutcome::Refused`] -- the call carries a non-null `refused`;
//! * [`CallOutcome::Executed`] -- `executed` is true and `rc` reads as zero;
//! * [`CallOutcome::Failed`] -- `executed` is true and `rc` is non-zero, absent or not an integer;
//! * [`CallOutcome::Echo`] -- not executed, and the call carries a `command` or an `echo`.
//!
//! A call that matches none of those is [`CallOutcome::Refused`]: the reference's log falls through
//! to "refused" for exactly this shape (`process`, lines 139-145), and a record that never claims an
//! execution or an echo it cannot see is the only safe reading. Refusal is checked first, so a call
//! that carries both an execution and a refusal is a refusal rather than a success.
//!
//! `confidence` is never consulted. A record's [`RecordOutcome`] is [`RecordOutcome::NoProposal`]
//! when there are no calls and otherwise the calls' outcomes in call order.
//!
//! # The gotchas this crate fixes
//!
//! 1. **The stored record and the emitted record differed.** The reference writes the file at lines
//!    134-136 and *then* calls `emit` (line 137), which adds `source` (lines 51-53), so the file on
//!    disk has no `source` and the log line does. Here one [`Record`] is built once and both
//!    serialisations come from it ([`Record::to_json`], [`Record::to_json_pretty`]); a supplied
//!    source is in both, and nothing is added after the fact.
//! 2. **No explicit outcome.** The reference leaves a reader to inspect each call (lines 139-145).
//!    [`Call::outcome`] and [`Record::outcome`] are derived and serialised, and the call's original
//!    fields are kept.
//! 3. **`results: null` raised `TypeError`.** [`ModelResult::from_object`] treats a missing or null
//!    `results` as no results, and refuses any other non-array value to a stable code instead of
//!    iterating whatever arrived.
//! 4. **Non-dict results vanished.** The reference filters them out (line 119), so a malformed
//!    proposal is indistinguishable from no proposal. This crate drops them from `calls` and records
//!    their count in `malformed_results`, so "nothing proposed" and "nothing readable" are different
//!    records.
//! 5. **Folded headers are lost.** A continuation line is ignored, as in the reference
//!    (`parse_rfc822`, lines 61-64); a continuation that itself contains a colon is read as a new
//!    header. Both are documented in [`Message::parse`] rather than fixed, because the pinned
//!    vectors ask for that behaviour.
//! 6. **The mode was not validated.** Any string was recorded. [`RunMode`] accepts only
//!    `echo-only` and `execute` and refuses anything else, so a record always says a mode that
//!    exists.
//! 7. **Confidence was advisory but untyped.** It stays opaque here: any JSON value is carried
//!    through unchanged, a string is copied as a string, and nothing reads it. A record's outcome
//!    is proved identical at confidence 0.0 and 1.0 in the tests.
//! 8. **The clock and the file name came from the machine.** `at` is a caller-supplied
//!    [`Timestamp`] and no file name is produced anywhere.
//! 9. **The default source was the reference's own product name.** [`Source`] has no default and no
//!    value here; when the caller supplies none the key is absent.
//!
//! # Seams
//!
//! No ambient authority: nothing in this crate reads the environment, opens a socket, touches a
//! file, spawns a process, reads a clock, draws randomness or contacts a model. A [`Proposal`] is
//! plain data assembled by the caller -- a [`Timestamp`], a [`Message`], a [`RunMode`], a
//! [`ModelResult`], an [`Elapsed`] and an optional [`Source`] -- and [`Record::new`] cannot fail,
//! because each part was already validated when it was built.
//!
//! # Determinism, and the one place order is meaning
//!
//! `calls` keeps the order the model produced, because the order is part of what the model said;
//! it is never sorted, and two records are compared by fields -- presence included -- never by a
//! rendered string. Everything else is either fixed or supplied by the caller, so
//! [`Record::to_json`] on the same inputs returns the same bytes.
//!
//! # No panics
//!
//! No function in this crate panics on caller input. Every malformed input is a [`Refusal`] with a
//! stable [`Code`], and the parsers take every slice through a checked accessor.
//!
//! # Example
//!
//! ```rust
//! use proposal_record::{
//!     CallOutcome, Code, Elapsed, Map, Message, ModelResult, Proposal, Record, RunMode, Source,
//!     Timestamp, Value,
//! };
//!
//! let at = Timestamp::parse("2026-12-30T12:00:00Z").expect("an instant");
//! let message = Message::from_parts(
//!     "diverge:participant:ada",
//!     "deploy the change",
//!     "please deploy the change",
//! );
//! let mode = RunMode::parse("execute").expect("a mode that exists");
//!
//! let mut fields = Map::new();
//! fields.insert("tool".to_owned(), Value::from("shell"));
//! fields.insert("command".to_owned(), Value::from("deploy --check"));
//! fields.insert("executed".to_owned(), Value::from(true));
//! fields.insert("rc".to_owned(), Value::from(0_i64));
//!
//! // The confidence is carried, and never consulted.
//! let model = ModelResult::empty()
//!     .with_call(fields)
//!     .expect("a call that carries no derived outcome field")
//!     .with_confidence(Value::from("0.9"));
//!
//! let proposal = Proposal::new(
//!     at,
//!     message,
//!     mode,
//!     model,
//!     Elapsed::from_seconds(1.25).expect("a measured elapsed"),
//! )
//! .with_source(Source::parse("run-1").expect("a label"));
//! let record = Record::new(&proposal);
//!
//! assert_eq!(record.event(), "tool_call");
//! assert_eq!(record.run_mode(), RunMode::Execute);
//! assert_eq!(record.query(), "please deploy the change");
//! assert_eq!(record.calls().len(), 1);
//! assert_eq!(record.calls()[0].outcome(), CallOutcome::Executed);
//! assert_eq!(record.outcome().outcomes().len(), 1);
//! assert!(record.to_json().contains("\"outcome\":\"executed\""));
//!
//! // A mode that does not exist is a code, not a recorded string.
//! let unknown = RunMode::parse("pretend").expect_err("there is no such mode");
//! assert_eq!(unknown.code(), Code::UnknownRunMode);
//! ```

#![deny(missing_docs)]

pub mod call;
pub mod elapsed;
pub mod message;
pub mod mode;
pub mod model;
pub mod record;
pub mod refusal;
pub mod source;
pub mod time;
pub mod value;

pub use call::{Call, CallOutcome};
pub use elapsed::Elapsed;
pub use message::{Message, UNKNOWN_SENDER};
pub use mode::RunMode;
pub use model::ModelResult;
pub use record::{EMPTY_QUERY, EVENT, Proposal, Record, RecordOutcome};
pub use refusal::{Code, Refusal};
pub use source::Source;
pub use time::Timestamp;
pub use value::{Decimal, Float, Map, Value};
