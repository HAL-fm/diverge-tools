//! The session record and its statuses.
//!
//! The five statuses and their wire strings are the reference's (L18-24). The record carries no
//! endpoint of any kind: the reference built four of them by joining a tenant, an agent and a
//! session id with `-` (L108-114), which renders the same string for tenant `a-b` with agent `c` as
//! for tenant `a` with agent `b-c`. Ids stay separate here, and a caller that renders an endpoint
//! knows where its own fields end.

use std::collections::BTreeMap;
use std::fmt;

use crate::instant::Instant;
use crate::ledger::StartRequest;
use crate::telemetry::Telemetry;

/// The resolution a session is provisioned with when the start supplies none (L134-136).
///
/// This is a constant of the record shape, not of any deployment: it is the resolution the
/// reference fell back to, and a caller that cares supplies its own on every start.
pub const DEFAULT_RESOLUTION: &str = "1920x1080";

/// Where a session is in its life.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SessionStatus {
    /// Started, no heartbeat yet: the media side has been asked for, nothing has arrived.
    Provisioned,
    /// A heartbeat says the stream is healthy.
    Live,
    /// A heartbeat says the frame rate or the dropped-frame count is below the line.
    Degraded,
    /// Ended by the caller, whether or not it had ever gone live.
    Closed,
    /// A sweep found no heartbeat within the span.
    Expired,
}

impl SessionStatus {
    /// Every status, in the reference's order (L19-23).
    pub const ALL: [Self; 5] = [
        Self::Provisioned,
        Self::Live,
        Self::Degraded,
        Self::Closed,
        Self::Expired,
    ];

    /// The wire form, which is also what a refusal prints.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Provisioned => "PROVISIONED",
            Self::Live => "LIVE",
            Self::Degraded => "DEGRADED",
            Self::Closed => "CLOSED",
            Self::Expired => "EXPIRED",
        }
    }

    /// Parse the wire form.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|status| status.as_str() == text)
    }

    /// Whether this status ends the session: no heartbeat is accepted and no sweep can move it.
    #[must_use]
    pub const fn is_terminal(self) -> bool {
        matches!(self, Self::Closed | Self::Expired)
    }

    /// Whether a sweep may expire a session in this status (L285).
    ///
    /// The reference listed the three live statuses positively; this says the same thing as the
    /// negation of terminal, so a status added later cannot quietly become sweepable.
    #[must_use]
    pub const fn is_sweepable(self) -> bool {
        !self.is_terminal()
    }
}

impl fmt::Display for SessionStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// One stream session.
///
/// The record is a value. A ledger hands out copies, so changing a status on one of these changes
/// the copy and nothing else: in the reference every read and every transition returned the stored
/// pointer (L155, L190, L231, L242, L252), so a caller could move a stored session's status without
/// a transition, an effect or a refusal.
#[derive(Debug, Clone, PartialEq)]
pub struct Session {
    /// The session id the caller supplied.
    pub session_id: String,
    /// The tenant it belongs to.
    pub tenant_id: String,
    /// The agent that owns the stream.
    pub agent_id: String,
    /// Where it is in its life.
    pub status: SessionStatus,
    /// When it was started.
    pub created_at: Instant,
    /// When the last heartbeat landed. Equal to [`created_at`](Self::created_at) until one does.
    pub last_heartbeat: Instant,
    /// The last measurements the session was given.
    pub metrics: Telemetry,
    /// Opaque key-value pairs the caller supplied at start. Copied on the way in.
    pub metadata: BTreeMap<String, String>,
    /// Where the recording is, when one was named.
    ///
    /// The reference built a default location from its media host whenever a close supplied none
    /// (L204-206). This crate holds no host, so an unnamed location stays `None` and the archive
    /// effect says the caller owes one.
    pub recording_uri: Option<String>,
}

impl Session {
    /// The record a start creates.
    pub(crate) fn provisioned(request: &StartRequest, now: Instant) -> Self {
        let resolution = if request.resolution.is_empty() {
            DEFAULT_RESOLUTION.to_owned()
        } else {
            request.resolution.clone()
        };
        Self {
            session_id: request.session_id.clone(),
            tenant_id: request.tenant_id.clone(),
            agent_id: request.agent_id.clone(),
            status: SessionStatus::Provisioned,
            created_at: now,
            last_heartbeat: now,
            metrics: Telemetry {
                resolution,
                ..Telemetry::ZERO
            },
            metadata: request.metadata.clone(),
            recording_uri: None,
        }
    }

    /// Whether the session has ended.
    #[must_use]
    pub const fn is_terminal(&self) -> bool {
        self.status.is_terminal()
    }
}
