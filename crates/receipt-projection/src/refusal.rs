//! Why a record could not be built, with a code a later reader can match on and the paths that
//! failed.
//!
//! A refusal is a result, never a panic: every malformed input comes back as a [`Refusal`] whose
//! [`Code`] is stable. A record that fails the contract carries every [`Violation`] found, sorted
//! by path, so the first line of an error names the shallowest field that is wrong and a caller
//! reading the whole list sees the field's own order rather than the order the checks ran in.
//!
//! The path is compared as fields -- a sequence of keys and indexes, presence included -- and never
//! as rendered text, so two paths sort the same way in every locale and on every platform.

use std::error::Error;
use std::fmt;

/// A stable, matchable reason a record was refused.
///
/// [`Code::as_str`] is the wire form: it appears in logs and in a caller's report, so the strings
/// are fixed and never reworded.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Code {
    /// A subject kind cannot appear in an identifier.
    KindNotRepresentable,
    /// A subject name cannot appear in an identifier, and escaping cannot make it.
    NameNotRepresentable,
    /// The profile or the deployment is missing a name the records are built from.
    NamingIncomplete,
    /// The profile or the deployment has a name that is not shaped for the field it fills.
    NamingNotShaped,
    /// A failed outcome carries no error message, so no rejection could be emitted for it.
    FailureWithoutError,
    /// A successful dry run was asked for an apply activity; a plan is carried by an offer.
    DryRunIsNotAnApply,
    /// A successful apply was asked for an acceptance with no receipt to carry.
    ReceiptMissing,
    /// A record does not satisfy its contract; [`Refusal::violations`] says where.
    ContractViolation,
}

impl Code {
    /// The stable string form.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Code::KindNotRepresentable => "kind_not_representable",
            Code::NameNotRepresentable => "name_not_representable",
            Code::NamingIncomplete => "naming_incomplete",
            Code::NamingNotShaped => "naming_not_shaped",
            Code::FailureWithoutError => "failure_without_error",
            Code::DryRunIsNotAnApply => "dry_run_is_not_an_apply",
            Code::ReceiptMissing => "receipt_missing",
            Code::ContractViolation => "contract_violation",
        }
    }
}

impl fmt::Display for Code {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// One step into a record: an object key or an array index.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum PathSegment {
    /// An object key, in the contract's spelling.
    Key(String),
    /// An array index, in the order the array holds.
    Index(usize),
}

/// Where in a record a violation was found.
///
/// Rendered as `desired.payload` or `receipts[0].at` for a reader; compared as segments for sorting.
#[derive(Debug, Clone, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Path(Vec<PathSegment>);

impl Path {
    /// The record itself.
    #[must_use]
    pub fn root() -> Self {
        Self(Vec::new())
    }

    /// This path, one key deeper.
    #[must_use]
    pub fn with_key(mut self, key: &str) -> Self {
        self.0.push(PathSegment::Key(key.to_owned()));
        self
    }

    /// This path, one array element deeper.
    #[must_use]
    pub fn with_index(mut self, index: usize) -> Self {
        self.0.push(PathSegment::Index(index));
        self
    }

    /// The segments, in order.
    #[must_use]
    pub fn segments(&self) -> &[PathSegment] {
        &self.0
    }
}

impl fmt::Display for Path {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.0.is_empty() {
            return formatter.write_str("(record)");
        }
        for (index, segment) in self.0.iter().enumerate() {
            match segment {
                PathSegment::Key(key) => {
                    if index > 0 {
                        formatter.write_str(".")?;
                    }
                    formatter.write_str(key)?;
                }
                PathSegment::Index(number) => {
                    let _ = write!(formatter, "[{number}]");
                }
            }
        }
        Ok(())
    }
}

/// A single contract failure: where it is, and what is wrong with what is there.
///
/// The message is for a reader and may be reworded; [`Violation::path`] is what a program matches
/// on, and it is compared field by field.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Violation {
    path: Path,
    message: String,
}

impl Violation {
    /// A violation at `path`.
    #[must_use]
    pub fn new(path: Path, message: impl Into<String>) -> Self {
        Self {
            path,
            message: message.into(),
        }
    }

    /// Where it is.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// What is wrong.
    #[must_use]
    pub fn message(&self) -> &str {
        &self.message
    }
}

impl fmt::Display for Violation {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}: {}", self.path, self.message)
    }
}

/// A refusal: a stable [`Code`], a detail for a reader, and the violations behind it.
///
/// The detail never decides anything; [`Refusal::code`] and [`Refusal::violations`] do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refusal {
    code: Code,
    detail: String,
    violations: Vec<Violation>,
}

impl Refusal {
    /// A refusal with no violations behind it, for an input that never became a record.
    #[must_use]
    pub fn new(code: Code, detail: impl Into<String>) -> Self {
        Self {
            code,
            detail: detail.into(),
            violations: Vec::new(),
        }
    }

    /// A contract violation, with every failure found, sorted by path.
    ///
    /// A caller in this crate only builds one from a non-empty list; an empty list still produces a
    /// refusal rather than an empty message.
    #[must_use]
    pub fn contract(mut violations: Vec<Violation>) -> Self {
        violations.sort();
        let detail = if violations.is_empty() {
            "the record does not satisfy its contract".to_owned()
        } else {
            let joined = violations
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join("; ");
            format!("the record does not satisfy its contract: {joined}")
        };
        Self {
            code: Code::ContractViolation,
            detail,
            violations,
        }
    }

    /// The stable reason.
    #[must_use]
    pub fn code(&self) -> Code {
        self.code
    }

    /// The detail, for a reader.
    #[must_use]
    pub fn detail(&self) -> &str {
        &self.detail
    }

    /// Every contract violation found, sorted by path. Empty unless the code is
    /// [`Code::ContractViolation`].
    #[must_use]
    pub fn violations(&self) -> &[Violation] {
        &self.violations
    }
}

impl fmt::Display for Refusal {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}: {}", self.code, self.detail)
    }
}

impl Error for Refusal {}
