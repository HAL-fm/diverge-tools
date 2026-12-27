//! Why a call was refused.
//!
//! Every refusal is a variant with a stable [`code`](Error::code), so a caller can match on the
//! reason without parsing prose. Where the reference had a message, the message is kept to the
//! letter, because a deployment's operators have been reading it: an empty tenant or agent says
//! `tenantId and agentId are required` (L97), an unknown session says `session <id> not found`
//! (L164), and a heartbeat after the end says `session <id> is already <STATUS>` (L168).

use std::fmt;

use crate::session::SessionStatus;

/// Which measurement was not a finite number.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum NumericField {
    /// The frame rate.
    Fps,
    /// The duration, in seconds.
    DurationSeconds,
}

impl NumericField {
    /// The wire name, as the reference's JSON tag spells it.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Fps => "fps",
            Self::DurationSeconds => "durationSeconds",
        }
    }

    /// The stable refusal code for this field.
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::Fps => "fps_not_finite",
            Self::DurationSeconds => "duration_not_finite",
        }
    }
}

impl fmt::Display for NumericField {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// Anything a call can fail with. A refusal changes nothing: the ledger the caller passed in is
/// still the ledger it holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// A start with an empty tenant or agent (L96-98).
    ///
    /// Only the empty string is refused, which is the reference's test to the letter: a tenant that
    /// is nothing but whitespace is a tenant as far as this crate is concerned.
    TenantAndAgentRequired,
    /// A start with no session id.
    ///
    /// The reference minted one from the clock when it was missing (L101-103), which repeats every
    /// millisecond and is never checked for a collision. This crate has no clock and mints nothing.
    SessionIdRequired,
    /// A start whose session id is already in the ledger (L138).
    ///
    /// The reference overwrote the stored session without a word, across tenants and after a close.
    DuplicateSession {
        /// The id that is already there.
        session_id: String,
    },
    /// A call about a session this ledger does not hold (L163-165, L196-199, L238-241).
    NotFound {
        /// The id that was asked for.
        session_id: String,
    },
    /// A heartbeat on a session that already ended (L167-169).
    AlreadyEnded {
        /// The session.
        session_id: String,
        /// Where it ended.
        status: SessionStatus,
    },
    /// A measurement that is not a finite number.
    NotFinite {
        /// Which one.
        field: NumericField,
    },
    /// A dropped-frame count below zero.
    DroppedFramesNegative {
        /// The count that was supplied.
        dropped_frames: i64,
    },
    /// A sweep with a span of no time at all.
    ///
    /// The reference's watchdog turned a non-positive span into thirty seconds (L260-262) while its
    /// sweep, called directly, expired everything with a negative one; this crate has one sweep, and
    /// it refuses rather than choosing between those two answers.
    TtlNotPositive,
}

impl Error {
    /// The stable code for this refusal.
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::TenantAndAgentRequired => "tenant_and_agent_required",
            Self::SessionIdRequired => "session_id_required",
            Self::DuplicateSession { .. } => "duplicate_session",
            Self::NotFound { .. } => "session_not_found",
            Self::AlreadyEnded { .. } => "session_already_ended",
            Self::NotFinite { field } => field.code(),
            Self::DroppedFramesNegative { .. } => "dropped_frames_negative",
            Self::TtlNotPositive => "ttl_not_positive",
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TenantAndAgentRequired => f.write_str("tenantId and agentId are required"),
            Self::SessionIdRequired => {
                f.write_str("a session id is required: this crate does not mint one from a clock")
            }
            Self::DuplicateSession { session_id } => {
                write!(f, "session {session_id} already exists")
            }
            Self::NotFound { session_id } => write!(f, "session {session_id} not found"),
            Self::AlreadyEnded { session_id, status } => {
                write!(f, "session {session_id} is already {status}")
            }
            Self::NotFinite { field } => write!(f, "{field} must be a finite number"),
            Self::DroppedFramesNegative { dropped_frames } => {
                write!(
                    f,
                    "droppedFrames must not be negative, got {dropped_frames}"
                )
            }
            Self::TtlNotPositive => f.write_str("a ttl must be positive"),
        }
    }
}

impl std::error::Error for Error {}
