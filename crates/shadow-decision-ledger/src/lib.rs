//! `shadow-decision-ledger` - the line a shadow run leaves behind, and what it is allowed to say.
//!
//! A shadow run is a rule that decided without acting: the gate evaluated the event, produced a
//! verdict, and nothing happened because the verdict was recorded rather than obeyed. The record is the
//! evidence thresholds are later calibrated from - a rule that kept restarting things a gate would have
//! left alone is over-active, and a rule that kept leaving alone what a gate would have acted on is
//! missing incidents - so the format is deliberately boring, and everything interesting about it is a
//! restriction.
//!
//! # 1. The allow-list *is* the format
//!
//! [`Field`] declares every field a line may carry: thirty-one of them, named in [`Field::ALL`] in the
//! order a line carries them. A [`LedgerLine`] holds one slot per declared field, so a line carries
//! exactly those fields and nothing else - absent ones render as `null` rather than disappearing, so
//! two lines from the same deployment have the same shape and a reader can compare them column by
//! column.
//!
//! # 2. Raw content has nowhere to go
//!
//! This is the property the crate exists for, and it is structural rather than procedural. There is no
//! field for a message, a payload, a preview or a body - [`Field::ALL`] has no such name, so there is
//! no slot - and [`LedgerLine::build`] is the one function that produces a line, taking a
//! [`Decision`], a [`RuleOutcome`] and an [`Envelope`]. None of those three types has a place to keep
//! an event's content, and none of them accepts one: a caller holding a log line has no argument to
//! pass it as.
//!
//! This is different from filtering, and the difference is the whole point. A filter accepts the
//! payload and removes it, so the format's safety depends on the filter being right and staying right
//! as fields are added. Here the payload is never accepted: the type has no room for it, so there is
//! nothing to remove, and a field added in a later release has to be declared in [`Field`] - in public,
//! in the allow-list, where it is a change somebody reviews.
//!
//! What a line *can* say about reasoning is bounded prose written by the gate about itself
//! ([`Text`], at most [`MAX_TEXT_LEN`] bytes) and a pointer to the fuller reasoning the caller keeps
//! elsewhere ([`Field::ReasonDetailRef`]). A reference to content is not content: the ledger is
//! readable without opening a tenant's logs.
//!
//! # 3. Agreement names the rule that ran
//!
//! [`Agreement::between`] compares the gate's verdict with a [`RuleOutcome`] - the destinations the
//! router actually reached - and that outcome is a required argument of every line. There is no
//! builder that produces a line saying two things agreed without naming what they agreed with, and the
//! outcome is not re-derived from the decision: a verdict compared against itself always agrees, which
//! is the failure mode the ledger exists to detect.
//!
//! Whether the rule acted is *read from* the destinations it reported - a destination whose name
//! carries [`REMEDIATION_ACTION_PREFIX`] is an action - so an outcome cannot claim to have acted while
//! having dispatched nothing.
//!
//! The answer is three-valued, because a gate that failed is not a gate that decided nothing:
//!
//! | the gate | the rule | the line |
//! |---|---|---|
//! | would act | acted | `"agreement":true` |
//! | would withhold | idled | `"agreement":true` |
//! | would withhold | acted | `"agreement":false,"disagreement_type":"gate_withholds"` |
//! | would act | idled | `"agreement":false,"disagreement_type":"gate_would_act"` |
//! | no verdict | anything | `"agreement":null` |
//!
//! The last row is the one worth stating: booking a gate's failure as `gate_withholds` would put an
//! outage into the same bucket as over-activity, and a threshold calibrated from that bucket is
//! calibrated from a lie.
//!
//! # 4. Order is declared, and it is not the caller's
//!
//! Fields render in [`Field::ALL`] order - not an alphabet, not a map's iteration, not the order a
//! caller's struct happened to list them in. Every list in a line is held sorted and duplicate-free:
//! the order destinations were dispatched in, checks were evaluated in or answers arrived in is not
//! evidence, so "restart and page" and "page and restart" are one line. Two lines built from the same
//! decision are therefore byte-identical, including when the decision's parts were assembled in a
//! different order, and [`Agreement`] does not consult that order at all.
//!
//! # 5. No sink, no clock, no ambient authority
//!
//! Nothing here opens a file, a socket or an environment variable, and nothing here asks what time it
//! is: the instant a line records is supplied in the [`Envelope`]. Where a line is filed is resolved by
//! [`Archive::resolve`] into a prefix and an [`ArchiveSource`], and the caller writes the rendered line
//! wherever its own deployment requires. That is what lets this crate's tests run identically on an
//! emulated target with no network, and it is why a line's bytes are a function of its inputs alone.
//!
//! # Refusals
//!
//! Three, each with a stable code:
//!
//! | code | when |
//! |---|---|
//! | `malformed_value` | a token, text, timestamp, prefix, action label, confidence or threshold value is not the shape its slot requires |
//! | `duplicate_entry` | two answers name one question, or two thresholds name one threshold |
//! | `line_over_bound` | the rendered line would pass [`MAX_LINE_CHARS`] |
//!
//! A refusal is never a line with something missing from it, and a value that is refused is never
//! written approximately: a confidence of `1.4` is refused rather than clamped, and a threshold of
//! `NaN` never becomes a threshold.
//!
//! # Example
//!
//! ```
//! use shadow_decision_ledger::{
//!     Agreement, Archive, Decision, Disagreement, Envelope, LedgerLine, Refusal, RuleOutcome,
//!     Timestamp, Token, Verdict,
//! };
//! # fn main() -> Result<(), Refusal> {
//! // The rule that ran restarted the service; the gate would have withheld.
//! let rule = RuleOutcome::from_dispatched(["triggered_remediation_restart"])?;
//! let decision = Decision {
//!     verdict: Verdict::withhold(),
//!     reason_code: Some(Token::parse("restart_discards_state")?),
//!     ..Decision::default()
//! };
//! let envelope = Envelope::new(
//!     Timestamp::parse("2026-12-26T00:00:00Z")?,
//!     Token::parse("tenant-a")?,
//! )
//! .with_archive(Archive::resolve(Some("bucket-a/shadow/"), None)?);
//!
//! let line = LedgerLine::build(&decision, &rule, &envelope)?;
//! assert_eq!(line.agreement(), Agreement::Disagree(Disagreement::GateWithholds));
//! assert!(line.to_string().contains("\"agreement\":false"));
//! # Ok(())
//! # }
//! ```

#![deny(missing_docs)]

mod decision;
mod envelope;
mod field;
mod line;
mod refusal;
mod rule;
mod text;
mod value;

pub use decision::{Answer, Decision, Threshold, Usage, Verdict};
pub use envelope::{Archive, ArchiveSource, Envelope};
pub use field::Field;
pub use line::{LedgerLine, MAX_LINE_CHARS};
pub use refusal::Refusal;
pub use rule::{Agreement, Disagreement, REMEDIATION_ACTION_PREFIX, RuleOutcome};
pub use text::{
    Confidence, MAX_PREFIX_LEN, MAX_TEXT_LEN, MAX_TOKEN_LEN, Prefix, TIMESTAMP_LEN, Text,
    Timestamp, Token,
};
pub use value::Value;
