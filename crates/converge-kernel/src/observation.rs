//! What an observation is, and the seam that produces one.
//!
//! An observation has three values and no fourth: the system is [`Observation::Present`] with the
//! identifiers it reported, it is [`Observation::Absent`], or the source could not say and it is
//! [`Observation::Unknown`]. The third value is the whole point. A source that cannot reach a system
//! must be able to say so without saying "gone", because a caller that reads "gone" re-provisions,
//! and re-provisioning a system that is merely unreachable is how a duplicate is made.
//!
//! [`Observation::Unknown`] is never converged. Neither is a system the seam errored on: [`decide`](crate::decide)
//! turns an `Err` from [`Observe`] into an unknown verdict carrying the fault, so an erroring
//! observation cannot be mistaken for either answer.

use std::fmt;

use crate::{Refusal, check_name};

use crate::manifest::Identifiers;

/// Why an observation, a provision or a teardown could not be completed, as the seam reported it.
///
/// A code and an optional detail, like every refusal in this workspace: the code is what a routing
/// table and a metric are written against, and the detail is the sentence a person needs. Nothing
/// here invents a code - a seam that cannot name its fault cannot be routed on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fault {
    code: String,
    detail: Option<String>,
}

impl Fault {
    /// A fault with a coded reason and no detail.
    ///
    /// # Errors
    ///
    /// [`Refusal::EmptyField`] when the code is empty or whitespace only, or [`Refusal::InvalidName`]
    /// when it is not a lowercase slug.
    pub fn new(code: impl Into<String>) -> Result<Self, Refusal> {
        let code = code.into();
        check_name("fault code", &code)?;
        Ok(Self { code, detail: None })
    }

    /// A fault with a coded reason and a detail.
    ///
    /// # Errors
    ///
    /// As [`Fault::new`], plus [`Refusal::EmptyField`] when the detail is empty or whitespace only.
    pub fn detailed(code: impl Into<String>, detail: impl Into<String>) -> Result<Self, Refusal> {
        let mut fault = Self::new(code)?;
        let detail = detail.into();
        if detail.trim().is_empty() {
            return Err(Refusal::EmptyField("fault detail".to_owned()));
        }
        fault.detail = Some(detail);
        Ok(fault)
    }

    /// A fault whose code this crate itself defines, so it cannot be malformed.
    pub(crate) fn internal(code: &'static str) -> Self {
        Self {
            code: code.to_owned(),
            detail: None,
        }
    }

    /// The coded reason.
    #[must_use]
    pub fn code(&self) -> &str {
        &self.code
    }

    /// The detail, when the seam supplied one.
    #[must_use]
    pub fn detail(&self) -> Option<&str> {
        self.detail.as_deref()
    }
}

impl fmt::Display for Fault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.detail {
            Some(detail) => write!(f, "{}: {detail}", self.code),
            None => f.write_str(&self.code),
        }
    }
}

impl std::error::Error for Fault {}

/// What one system was observed to be.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Observation {
    /// The system is there, reporting these identifiers.
    Present(Identifiers),
    /// The system was observed and it is not there.
    Absent,
    /// The source could not say. Not absent, and never converged.
    #[default]
    Unknown,
}

impl Observation {
    /// The system is there, reporting `identifiers`.
    #[must_use]
    pub fn present(identifiers: Identifiers) -> Self {
        Self::Present(identifiers)
    }

    /// The system is not there.
    #[must_use]
    pub const fn absent() -> Self {
        Self::Absent
    }

    /// The source could not say.
    #[must_use]
    pub const fn unknown() -> Self {
        Self::Unknown
    }

    /// The identifiers the system reported, when it reported any.
    ///
    /// An absent or unknown observation answers `None`: there is nothing to read, and an empty map
    /// would be a claim that the system reported nothing rather than that nobody looked.
    #[must_use]
    pub fn identifiers(&self) -> Option<&Identifiers> {
        match self {
            Self::Present(identifiers) => Some(identifiers),
            Self::Absent | Self::Unknown => None,
        }
    }

    /// Whether the system was observed to be there.
    #[must_use]
    pub const fn is_present(&self) -> bool {
        matches!(self, Self::Present(_))
    }

    /// Whether the system was observed and found missing.
    #[must_use]
    pub const fn is_absent(&self) -> bool {
        matches!(self, Self::Absent)
    }

    /// Whether the source could not say.
    #[must_use]
    pub const fn is_unknown(&self) -> bool {
        matches!(self, Self::Unknown)
    }

    /// The contract spelling, for a record or a log line.
    #[must_use]
    pub const fn as_str(&self) -> &'static str {
        match self {
            Self::Present(_) => "present",
            Self::Absent => "absent",
            Self::Unknown => "unknown",
        }
    }
}

impl fmt::Display for Observation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// The caller's read-only view of a system.
///
/// The only thing the crate asks of an observer is an answer for a system it was told to declare.
/// The implementation may talk to anything it likes; the crate never does, which is why the same
/// tests run with no network.
///
/// An implementation that cannot reach the system must answer [`Observation::Unknown`] rather than
/// an error if it *knows* it could not check, and may answer `Err` if the attempt failed: both
/// become an unknown verdict, so neither can be read as gone or as converged.
pub trait Observe {
    /// Observe the system named `system`.
    ///
    /// # Errors
    ///
    /// A [`Fault`] when the attempt itself failed. The caller decides what a fault means; the
    /// decision turns it into an unknown verdict.
    fn observe(&self, system: &str) -> Result<Observation, Fault>;
}
