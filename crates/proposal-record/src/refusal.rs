//! Why a part of a record could not be built, with a code a later reader can match on.
//!
//! A refusal is a result, never a panic: every malformed input to this crate comes back as a
//! [`Refusal`] whose [`Code`] is stable and whose detail names the value that was refused.

use std::error::Error;
use std::fmt;

/// A stable, matchable reason.
///
/// [`Code::as_str`] is the wire form: it appears in logs and in a caller's error report, so the
/// strings are fixed and never reworded.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Code {
    /// The run mode is not one of the two modes a record can name.
    UnknownRunMode,
    /// The supplied instant does not have RFC 3339 shape.
    TimestampNotInstant,
    /// The supplied instant is longer than the crate accepts.
    TimestampTooLong,
    /// A source label was supplied but is empty.
    SourceEmpty,
    /// A source label carries a character a label may not carry.
    SourceNotPrintable,
    /// The elapsed time is a NaN or an infinity.
    ElapsedNotFinite,
    /// The elapsed time is negative.
    ElapsedNegative,
    /// The elapsed time is larger than the crate represents.
    ElapsedOutOfRange,
    /// The model result's `results` is neither absent, null nor an array.
    ResultsNotArray,
    /// A call already carries the reserved field the derived outcome is written to.
    ReservedCallField,
    /// More `results` entries arrived than a count can hold.
    ResultCountOverflow,
}

impl Code {
    /// The stable string form.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Code::UnknownRunMode => "unknown_run_mode",
            Code::TimestampNotInstant => "timestamp_not_instant",
            Code::TimestampTooLong => "timestamp_too_long",
            Code::SourceEmpty => "source_empty",
            Code::SourceNotPrintable => "source_not_printable",
            Code::ElapsedNotFinite => "elapsed_not_finite",
            Code::ElapsedNegative => "elapsed_negative",
            Code::ElapsedOutOfRange => "elapsed_out_of_range",
            Code::ResultsNotArray => "results_not_array",
            Code::ReservedCallField => "reserved_call_field",
            Code::ResultCountOverflow => "result_count_overflow",
        }
    }
}

impl fmt::Display for Code {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// A refusal: a stable [`Code`] and a human-readable detail that names the offending value.
///
/// The detail is for a reader; the code is for a program. Nothing here depends on the detail's
/// wording, so the wording may improve without breaking a match.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refusal {
    code: Code,
    detail: String,
}

impl Refusal {
    /// Build a refusal.
    #[must_use]
    pub fn new(code: Code, detail: impl Into<String>) -> Self {
        Self {
            code,
            detail: detail.into(),
        }
    }

    /// The stable reason.
    #[must_use]
    pub fn code(&self) -> Code {
        self.code
    }

    /// The readable detail.
    #[must_use]
    pub fn detail(&self) -> &str {
        &self.detail
    }
}

impl fmt::Display for Refusal {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}: {}", self.code.as_str(), self.detail)
    }
}

impl Error for Refusal {}
