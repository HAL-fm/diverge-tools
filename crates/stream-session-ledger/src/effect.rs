//! What the caller owes the outside world after a transition.
//!
//! The reference performed its side effects inline and threw the failures away: `_, _ =` at L142,
//! `_ =` at L211 and L217, and notifications on bare goroutines at L147-150 and L222-228, whose
//! errors nobody ever sees. This crate performs none of them. Each transition returns the effects it
//! implies, in a fixed order, and the caller carries them out, records them, and can fail loudly.
//!
//! Every effect carries the tenant, the agent and the session as three separate strings. Nothing
//! here is a URL, a channel key or a title: an effect says *what* happened, and rendering an
//! endpoint, an archive path or a message from it is the adapter's business.

use std::fmt;

use crate::session::Session;

/// How loudly an alert should be delivered.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum AlertLevel {
    /// Something concluded as expected.
    Info,
    /// Something was taken away because it stopped answering.
    Warning,
}

impl AlertLevel {
    /// The wire form.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Info => "INFO",
            Self::Warning => "WARNING",
        }
    }
}

impl fmt::Display for AlertLevel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Why an alert was raised.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum AlertCause {
    /// The session was ended by its caller (L222-228).
    SessionEnded,
    /// A sweep expired the session (L303-309).
    SessionExpired,
}

impl AlertCause {
    /// The stable code for this cause.
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::SessionEnded => "session_ended",
            Self::SessionExpired => "session_expired",
        }
    }
}

/// One thing the caller should do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Effect {
    /// Register the session's ingest with the deployment's media side (L140-143).
    Provision {
        /// The tenant.
        tenant_id: String,
        /// The agent.
        agent_id: String,
        /// The session.
        session_id: String,
    },
    /// Announce that the session is streaming (L145-150).
    Announce {
        /// The tenant.
        tenant_id: String,
        /// The agent.
        agent_id: String,
        /// The session.
        session_id: String,
    },
    /// Write the session's recording where it belongs (L209-212).
    Archive {
        /// The tenant.
        tenant_id: String,
        /// The agent.
        agent_id: String,
        /// The session.
        session_id: String,
        /// Where the recording is, when the close named one. `None` means no location was supplied
        /// and the caller renders one, because this crate holds no media host (L204-206).
        recording_uri: Option<String>,
    },
    /// Release the session's ingest and deregister it (L214-218, L298-301).
    Revoke {
        /// The tenant.
        tenant_id: String,
        /// The agent.
        agent_id: String,
        /// The session.
        session_id: String,
    },
    /// Tell a human (L220-228, L302-309).
    Alert {
        /// The tenant.
        tenant_id: String,
        /// The agent.
        agent_id: String,
        /// The session.
        session_id: String,
        /// How loudly.
        level: AlertLevel,
        /// Why.
        cause: AlertCause,
    },
}

impl Effect {
    /// The stable name of this effect, for a caller's log or metrics.
    #[must_use]
    pub const fn kind(&self) -> &'static str {
        match self {
            Self::Provision { .. } => "provision",
            Self::Announce { .. } => "announce",
            Self::Archive { .. } => "archive",
            Self::Revoke { .. } => "revoke",
            Self::Alert { .. } => "alert",
        }
    }

    /// The tenant this effect is about.
    #[must_use]
    pub fn tenant_id(&self) -> &str {
        match self {
            Self::Provision { tenant_id, .. }
            | Self::Announce { tenant_id, .. }
            | Self::Archive { tenant_id, .. }
            | Self::Revoke { tenant_id, .. }
            | Self::Alert { tenant_id, .. } => tenant_id,
        }
    }

    /// The agent this effect is about.
    #[must_use]
    pub fn agent_id(&self) -> &str {
        match self {
            Self::Provision { agent_id, .. }
            | Self::Announce { agent_id, .. }
            | Self::Archive { agent_id, .. }
            | Self::Revoke { agent_id, .. }
            | Self::Alert { agent_id, .. } => agent_id,
        }
    }

    /// The session this effect is about.
    #[must_use]
    pub fn session_id(&self) -> &str {
        match self {
            Self::Provision { session_id, .. }
            | Self::Announce { session_id, .. }
            | Self::Archive { session_id, .. }
            | Self::Revoke { session_id, .. }
            | Self::Alert { session_id, .. } => session_id,
        }
    }

    /// Register a session's ingest.
    pub(crate) fn provision(session: &Session) -> Self {
        Self::Provision {
            tenant_id: session.tenant_id.clone(),
            agent_id: session.agent_id.clone(),
            session_id: session.session_id.clone(),
        }
    }

    /// Announce a session's stream.
    pub(crate) fn announce(session: &Session) -> Self {
        Self::Announce {
            tenant_id: session.tenant_id.clone(),
            agent_id: session.agent_id.clone(),
            session_id: session.session_id.clone(),
        }
    }

    /// Write a session's recording.
    pub(crate) fn archive(session: &Session) -> Self {
        Self::Archive {
            tenant_id: session.tenant_id.clone(),
            agent_id: session.agent_id.clone(),
            session_id: session.session_id.clone(),
            recording_uri: session.recording_uri.clone(),
        }
    }

    /// Release a session's ingest.
    pub(crate) fn revoke(session: &Session) -> Self {
        Self::Revoke {
            tenant_id: session.tenant_id.clone(),
            agent_id: session.agent_id.clone(),
            session_id: session.session_id.clone(),
        }
    }

    /// Alert a human.
    pub(crate) fn alert(session: &Session, level: AlertLevel, cause: AlertCause) -> Self {
        Self::Alert {
            tenant_id: session.tenant_id.clone(),
            agent_id: session.agent_id.clone(),
            session_id: session.session_id.clone(),
            level,
            cause,
        }
    }
}

impl fmt::Display for Effect {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} for session {}", self.kind(), self.session_id())
    }
}
