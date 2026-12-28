//! The write plan, and the outcome a caller reports after carrying it out.
//!
//! The reference does three things in one function (`shim.py`, lines 56-64): it makes two
//! directories, takes a name from the clock, writes the text to `tmp/`, and renames it into
//! `new/`. Only the middle of that is a decision: what bytes to write and what to call them. This
//! crate returns that decision as a [`Plan`], and the caller keeps the directories, the file, the
//! rename and the clock.
//!
//! # Why a plan is not an outcome
//!
//! A plan says what the caller should do. It is not evidence that anything happened, and the
//! crate cannot know whether the write or the rename succeeded: those are the caller's steps. So
//! the two are separate types, and the only way to reach [`Outcome::Accepted`] is through
//! [`Plan::staged`] and [`Staged::renamed`], the step after the rename returned success. This is
//! [gotcha 3](crate#gotchas): the reference answers `{"action": "accept"}` whether the message was
//! written or not (`shim.py`, lines 73-77), so a sender that reads the body is told a lost message
//! was delivered.

use std::fmt;

use crate::name::NameParts;
use crate::payload::Payload;
use crate::refusal::Refusal;

/// What to write, where, and under which name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    parts: NameParts,
    bytes: Vec<u8>,
}

/// A message serialised, named and checked, or a refusal saying why nothing should be written.
///
/// The checks run in one order, and the first failure is the one reported:
///
/// 1. the size, so an oversized body is refused before a name is even rendered;
/// 2. the destination name, against the names the caller found;
/// 3. the staging name, against the same set, because a leftover staging file is a name that is
///    already there too.
///
/// `existing` is every name the caller found in both directories. A caller that passes only the
/// destination directory's names gets the check it asked for and no more; passing the union is
/// what refuses a stale staging file as well, which is why the two checks are documented as one
/// set rather than two.
///
/// # Errors
///
/// - [`Refusal::PayloadTooLarge`] when the serialised message is larger than `max_bytes`.
///   [Gotcha 5](crate#gotchas): the reference has no limit, because the server in front of it read
///   a body of any size and handed it over.
/// - [`Refusal::NameCollision`] when either name is already present. [Gotcha 1](crate#gotchas): the
///   reference renames over whatever is there, so the second message in a microsecond replaces the
///   first.
///
/// A refusal produces no plan, so there are no bytes to write and no outcome but
/// [`Outcome::Failed`].
pub fn plan(
    payload: &Payload,
    parts: NameParts,
    max_bytes: usize,
    existing: &[String],
) -> Result<Plan, Refusal> {
    let bytes = payload.bytes();
    let size = bytes.len();
    if size > max_bytes {
        return Err(Refusal::PayloadTooLarge {
            limit: max_bytes,
            size,
        });
    }
    for name in [parts.render(), parts.staging()] {
        if existing.iter().any(|present| present == &name) {
            return Err(Refusal::NameCollision { name });
        }
    }
    Ok(Plan { parts, bytes })
}

impl Plan {
    /// The name parts, for a caller that wants to log or compare them separately.
    #[must_use]
    pub fn parts(&self) -> &NameParts {
        &self.parts
    }

    /// The name to rename to, inside the directory a watcher reads.
    #[must_use]
    pub fn destination_name(&self) -> String {
        self.parts.render()
    }

    /// The name to write first, inside the caller's staging directory.
    ///
    /// Never equal to [`destination_name`](Self::destination_name).
    #[must_use]
    pub fn staging_name(&self) -> String {
        self.parts.staging()
    }

    /// The bytes to write.
    #[must_use]
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    /// How many bytes the caller writes, which is how many bytes it renames into place.
    #[must_use]
    pub fn byte_len(&self) -> usize {
        self.bytes.len()
    }

    /// The staging write returned success.
    ///
    /// This is the step where nothing is delivered yet: the message exists under the staging name
    /// and no watcher can see it. Reporting [`Outcome::Accepted`] here is the reference's mistake,
    /// which is why this returns a [`Staged`] rather than an outcome.
    #[must_use]
    pub fn staged(self) -> Staged {
        Staged {
            destination: self.parts.render(),
            staging: self.parts.staging(),
            bytes: self.bytes.len(),
        }
    }

    /// The staging write failed, so nothing was handed off.
    #[must_use]
    pub fn write_failed(self, detail: impl Into<String>) -> Outcome {
        Outcome::Failed(Failure::Write {
            detail: detail.into(),
        })
    }
}

/// A message that exists under its staging name and has not been handed off.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Staged {
    destination: String,
    staging: String,
    bytes: usize,
}

impl Staged {
    /// The name the caller writes, for a message about a file it has to clean up.
    #[must_use]
    pub fn staging_name(&self) -> &str {
        &self.staging
    }

    /// The name the caller renames to.
    #[must_use]
    pub fn destination_name(&self) -> &str {
        &self.destination
    }

    /// How many bytes were written.
    #[must_use]
    pub fn byte_len(&self) -> usize {
        self.bytes
    }

    /// The rename returned success: the message is in the directory a watcher reads.
    #[must_use]
    pub fn renamed(self) -> Outcome {
        Outcome::Accepted {
            name: self.destination,
            bytes: self.bytes,
        }
    }

    /// The rename failed, so the message is not in the watched directory.
    ///
    /// The staging name travels with the failure because the file is still there and the caller
    /// owns it: leaving it behind is a name that will collide with the next message that renders
    /// the same parts.
    #[must_use]
    pub fn rename_failed(self, detail: impl Into<String>) -> Outcome {
        Outcome::Failed(Failure::Rename {
            detail: detail.into(),
            staging: self.staging,
        })
    }
}

/// What the caller reports to whoever sent the message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// The message is in the directory a watcher reads.
    Accepted {
        /// The name it is in there under.
        name: String,
        /// How many bytes were written.
        bytes: usize,
    },
    /// Nothing was handed off.
    Failed(Failure),
}

impl Outcome {
    /// A refusal, which is never an acceptance.
    #[must_use]
    pub const fn refused(refusal: Refusal) -> Self {
        Self::Failed(Failure::Refused(refusal))
    }

    /// Whether the message reached the directory a watcher reads.
    #[must_use]
    pub const fn is_accepted(&self) -> bool {
        matches!(self, Self::Accepted { .. })
    }

    /// A stable code for this outcome.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::Accepted { .. } => "accepted",
            Self::Failed(failure) => failure.code(),
        }
    }

    /// The failure, when there was one.
    #[must_use]
    pub const fn failure(&self) -> Option<&Failure> {
        match self {
            Self::Accepted { .. } => None,
            Self::Failed(failure) => Some(failure),
        }
    }
}

/// Why nothing was handed off.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Failure {
    /// No plan existed: the payload, the size or the name was refused.
    Refused(Refusal),
    /// The staging write failed. Nothing was handed off and no watcher saw anything.
    Write {
        /// What the caller's write reported.
        detail: String,
    },
    /// The rename failed. The message is not in the watched directory, and the staging file is
    /// still there.
    Rename {
        /// What the caller's rename reported.
        detail: String,
        /// The staging name the file is under.
        staging: String,
    },
}

impl Failure {
    /// A stable code for this failure.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::Refused(refusal) => refusal.code(),
            Self::Write { .. } => "write_failed",
            Self::Rename { .. } => "rename_failed",
        }
    }
}

impl fmt::Display for Failure {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Refused(refusal) => write!(formatter, "refused: {refusal}"),
            Self::Write { detail } => write!(
                formatter,
                "the staging write failed, so nothing was handed off: {detail}"
            ),
            Self::Rename { detail, staging } => write!(
                formatter,
                "the rename of {staging} failed, so the message is not in the watched directory \
                 and the staging file is still there: {detail}"
            ),
        }
    }
}

impl fmt::Display for Outcome {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Accepted { name, bytes } => {
                write!(formatter, "accepted as {name} ({bytes} bytes)")
            }
            Self::Failed(failure) => failure.fmt(formatter),
        }
    }
}
