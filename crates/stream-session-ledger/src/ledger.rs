//! The ledger: the set of sessions, held as a value.
//!
//! Every operation takes `&self` and returns a new [`Ledger`] beside the session and the effects, so
//! the caller owns the authoritative set. There is no lock, no cell and no interior mutability: an
//! operation is a function of the ledger it was given, the request and the instant, and calling the
//! same three again gives the same result. That is what makes a lifecycle replayable and what lets
//! the caller put the set wherever it wants - a database, a file, another process.

use std::collections::BTreeMap;

use crate::effect::{AlertCause, AlertLevel, Effect};
use crate::error::Error;
use crate::instant::{Instant, Ttl};
use crate::session::{Session, SessionStatus};
use crate::telemetry::Telemetry;

/// What a caller asks for when it starts a session.
///
/// The session id is required and is not defaulted: the reference minted `sess-<UnixNano()%1e6>`
/// when it was missing (L101-103), an id that repeats every millisecond and is never checked for a
/// collision. An id is the caller's to choose, and an id generator, if one is wanted, stays on the
/// caller's side of the seam.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StartRequest {
    /// The session id. Required and unique.
    pub session_id: String,
    /// The tenant. Required.
    pub tenant_id: String,
    /// The agent. Required.
    pub agent_id: String,
    /// The resolution, when the caller knows it. Empty means [`DEFAULT_RESOLUTION`].
    ///
    /// [`DEFAULT_RESOLUTION`]: crate::session::DEFAULT_RESOLUTION
    pub resolution: String,
    /// Opaque pairs recorded with the session. Copied on the way in.
    pub metadata: BTreeMap<String, String>,
}

impl StartRequest {
    /// A start with an id, a tenant and an agent, and nothing else.
    #[must_use]
    pub fn new(session_id: &str, tenant_id: &str, agent_id: &str) -> Self {
        Self {
            session_id: session_id.to_owned(),
            tenant_id: tenant_id.to_owned(),
            agent_id: agent_id.to_owned(),
            resolution: String::new(),
            metadata: BTreeMap::new(),
        }
    }
}

/// What one call produced.
#[derive(Debug, Clone, PartialEq)]
pub struct Outcome {
    /// The session as it now stands. A copy: changing it changes nothing in the ledger.
    pub session: Session,
    /// What the caller should do, in the order the transition implies.
    pub effects: Vec<Effect>,
    /// The ledger after the call. The caller's old value is untouched.
    pub ledger: Ledger,
}

/// What one sweep produced.
#[derive(Debug, Clone, PartialEq)]
pub struct Swept {
    /// The sessions this sweep expired, ordered by session id.
    ///
    /// A sweep that expired nothing is the common answer: a session exactly at its span is not
    /// stale, because the reference's test was strictly `now - last > ttl` (L286).
    pub expired: Vec<Session>,
    /// What the caller should do for each expired session: a revoke then an alert, per session in
    /// the order of [`expired`](Self::expired).
    pub effects: Vec<Effect>,
    /// The ledger after the sweep.
    pub ledger: Ledger,
}

/// The sessions this deployment knows about.
///
/// Ordered by session id, always. The reference held them in a Go map and returned them in map
/// order (L245-256), which is to say in no order at all: two reads of the same set could differ, and
/// a caller's paging over them could skip a session. Here the set is a `BTreeMap`, so the order is
/// the ids' and no rendered string is ever used as a key or a tie-break.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Ledger {
    sessions: BTreeMap<String, Session>,
}

impl Ledger {
    /// An empty ledger.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            sessions: BTreeMap::new(),
        }
    }

    /// How many sessions the ledger holds.
    #[must_use]
    pub fn len(&self) -> usize {
        self.sessions.len()
    }

    /// Whether the ledger holds no sessions at all.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.sessions.is_empty()
    }

    /// The session with that id, as a copy.
    #[must_use]
    pub fn get(&self, session_id: &str) -> Option<Session> {
        self.sessions.get(session_id).cloned()
    }

    /// The sessions a tenant owns, ordered by session id; every session when the tenant is empty.
    ///
    /// An empty tenant meaning "all of them" is the reference's rule (L251). It is kept because a
    /// deployment's dashboards depend on it, and it is one reason a session's tenant is never
    /// allowed to be the empty string.
    #[must_use]
    pub fn list(&self, tenant_id: &str) -> Vec<Session> {
        self.sessions
            .values()
            .filter(|session| tenant_id.is_empty() || session.tenant_id == tenant_id)
            .cloned()
            .collect()
    }

    /// Start a session: `PROVISIONED`, with the clock's instant as both creation and last heartbeat.
    ///
    /// # Errors
    /// [`Error::TenantAndAgentRequired`] for an empty tenant or agent (L96-98),
    /// [`Error::SessionIdRequired`] for an empty id, and [`Error::DuplicateSession`] when the id is
    /// already in the ledger.
    pub fn start(&self, request: &StartRequest, now: Instant) -> Result<Outcome, Error> {
        if request.tenant_id.is_empty() || request.agent_id.is_empty() {
            return Err(Error::TenantAndAgentRequired);
        }
        if request.session_id.is_empty() {
            return Err(Error::SessionIdRequired);
        }
        if self.sessions.contains_key(&request.session_id) {
            return Err(Error::DuplicateSession {
                session_id: request.session_id.clone(),
            });
        }
        let session = Session::provisioned(request, now);
        let effects = vec![Effect::provision(&session), Effect::announce(&session)];
        Ok(self.record(session, effects))
    }

    /// Record a heartbeat: the session goes `LIVE`, or `DEGRADED` when the measurement says so.
    ///
    /// The stored instant is the one supplied, even if it is earlier than the last one: the
    /// reference assigned `time.Now()` the same way (L171), and a caller with a wrong clock is a
    /// caller with a wrong clock, not something this crate can detect.
    ///
    /// # Errors
    /// [`Error::NotFound`] for an unknown session (L162-165), [`Error::AlreadyEnded`] for one that
    /// already ended (L167-169), [`Error::NotFinite`] for a frame rate or duration that is not a
    /// finite number, and [`Error::DroppedFramesNegative`] for a negative dropped-frame count.
    pub fn heartbeat(
        &self,
        session_id: &str,
        telemetry: &Telemetry,
        now: Instant,
    ) -> Result<Outcome, Error> {
        let stored = self.stored(session_id)?;
        if stored.status.is_terminal() {
            return Err(Error::AlreadyEnded {
                session_id: session_id.to_owned(),
                status: stored.status,
            });
        }
        telemetry.validate()?;

        let mut session = stored.clone();
        session.last_heartbeat = now;
        session.metrics.bitrate_kbps = telemetry.bitrate_kbps;
        session.metrics.fps = telemetry.fps;
        session.metrics.dropped_frames = telemetry.dropped_frames;
        session.metrics.duration_seconds = telemetry.duration_seconds;
        if !telemetry.codec.is_empty() {
            session.metrics.codec = telemetry.codec.clone();
        }
        if !telemetry.resolution.is_empty() {
            session.metrics.resolution = telemetry.resolution.clone();
        }
        session.status = if telemetry.is_degraded() {
            SessionStatus::Degraded
        } else {
            SessionStatus::Live
        };
        Ok(self.record(session, Vec::new()))
    }

    /// End a session: `CLOSED`, with the recording location the caller named.
    ///
    /// Ending does not touch the last heartbeat (L201-206): the reference did not either, and the
    /// instant a session ended is not in its record.
    ///
    /// # Errors
    /// [`Error::NotFound`] for an unknown session (L194-199).
    pub fn end(&self, session_id: &str, recording_uri: &str) -> Result<Outcome, Error> {
        let stored = self.stored(session_id)?;
        let mut session = stored.clone();
        session.status = SessionStatus::Closed;
        session.recording_uri = if recording_uri.is_empty() {
            None
        } else {
            Some(recording_uri.to_owned())
        };
        let effects = vec![
            Effect::archive(&session),
            Effect::revoke(&session),
            Effect::alert(&session, AlertLevel::Info, AlertCause::SessionEnded),
        ];
        Ok(self.record(session, effects))
    }

    /// Expire every provisioned, live or degraded session whose last heartbeat is older than `ttl`.
    ///
    /// The test is strictly older, so a session exactly at its span is left alone and one
    /// nanosecond past it is expired (L286). Sessions are visited in session-id order, and each
    /// expired session contributes a revoke then an alert.
    ///
    /// A closed or expired session is never touched: expiry is terminal in the reference too (L285
    /// lists only the three live statuses), so there is nothing here to re-expire.
    ///
    /// # Errors
    /// [`Error::TtlNotPositive`] for a span of zero.
    pub fn sweep(&self, now: Instant, ttl: Ttl) -> Result<Swept, Error> {
        if !ttl.is_positive() {
            return Err(Error::TtlNotPositive);
        }
        let span = i128::from(ttl.nanos());
        let mut ledger = self.clone();
        let mut expired = Vec::new();
        let mut effects = Vec::new();
        for (session_id, session) in &self.sessions {
            if !session.status.is_sweepable() {
                continue;
            }
            if now.nanos_since(session.last_heartbeat) > span {
                let mut stale = session.clone();
                stale.status = SessionStatus::Expired;
                effects.push(Effect::revoke(&stale));
                effects.push(Effect::alert(
                    &stale,
                    AlertLevel::Warning,
                    AlertCause::SessionExpired,
                ));
                ledger.sessions.insert(session_id.clone(), stale.clone());
                expired.push(stale);
            }
        }
        Ok(Swept {
            expired,
            effects,
            ledger,
        })
    }

    /// The stored session, or the refusal every caller about an unknown id shares.
    fn stored(&self, session_id: &str) -> Result<&Session, Error> {
        self.sessions
            .get(session_id)
            .ok_or_else(|| Error::NotFound {
                session_id: session_id.to_owned(),
            })
    }

    /// The ledger with `session` written in, beside the effects of having done so.
    fn record(&self, session: Session, effects: Vec<Effect>) -> Outcome {
        let mut ledger = self.clone();
        ledger
            .sessions
            .insert(session.session_id.clone(), session.clone());
        Outcome {
            session,
            effects,
            ledger,
        }
    }
}
