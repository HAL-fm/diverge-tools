//! One agent stream session's lifecycle, as a state machine with no side effects.
//!
//! A session is an agent's stream, from the moment someone asks for it to the moment it stops
//! answering. This crate is the record of that life and the handful of rules that move it. Nothing
//! else about a stream is here: no endpoint, no media registration, no archive write, no
//! notification, no clock and no goroutine.
//!
//! ```text
//! start(request, now)                -> PROVISIONED, created_at = last_heartbeat = now
//! heartbeat(id, telemetry, now)      -> LIVE, or DEGRADED when the measurement is below the line
//! end(id, recording_uri)             -> CLOSED, and the location the caller named
//! sweep(now, ttl)                    -> EXPIRED for anything stale, terminal states untouched
//! ```
//!
//! | from | to | when |
//! |---|---|---|
//! | (nothing) | [`SessionStatus::Provisioned`] | a start |
//! | `PROVISIONED`, `LIVE`, `DEGRADED` | [`SessionStatus::Live`] | a heartbeat with `fps >= 10` and `dropped <= 120` |
//! | `PROVISIONED`, `LIVE`, `DEGRADED` | [`SessionStatus::Degraded`] | a heartbeat with `fps < 10` or `dropped > 120` |
//! | `PROVISIONED`, `LIVE`, `DEGRADED` | [`SessionStatus::Closed`] | an end |
//! | `PROVISIONED`, `LIVE`, `DEGRADED` | [`SessionStatus::Expired`] | a sweep, once the last heartbeat is older than the span |
//! | `EXPIRED` | [`SessionStatus::Closed`] | an end: expiry is not final for the caller |
//! | `CLOSED` | `CLOSED` | an end again, which replaces the recording location |
//!
//! A heartbeat on a terminal session is refused. Everything else in the table is a transition, and
//! every transition returns the new session plus the effects it implies.
//!
//! # The ledger is a value
//!
//! [`Ledger`] holds the sessions, and every operation takes `&self` and returns a new `Ledger` in
//! the result ([`Outcome`] or [`Swept`]). The caller keeps the authoritative set and decides where
//! it lives. There is no `Mutex`, no `RefCell` and no global: an operation is a function of the
//! ledger, the request and the instant, so the same three give the same session every time, and a
//! sweep can be re-run at the instant it was recorded. Sessions and their metadata come back as
//! copies, so a caller cannot move a stored status without a transition and a refusal.
//!
//! # The effects are returned, not performed
//!
//! Each transition answers with a `Vec<Effect>`: the caller should provision the ingest, announce
//! the stream, write the archive, revoke the channel, alert a human. The reference did all of this
//! inline and discarded every failure (`_, _ =` at L142, `_ =` at L211 and L217) and ran the
//! notifications on bare goroutines whose errors nobody could see (L147-150, L222-228). Here an
//! effect is a value in a list: it can be delivered, retried, recorded, or refused, and a failure is
//! the caller's to see.
//!
//! The list order is fixed per transition: a start is provision then announce, an end is archive
//! then revoke then alert, and a sweep emits revoke then alert for each expired session in
//! session-id order. Effects carry the tenant, the agent and the session as three separate strings;
//! no effect is a URL, a channel key or a sentence.
//!
//! # The seams that stay with the caller
//!
//! | the seam | why it is not here |
//! |---|---|
//! | the clock | every operation takes the instant of the call as an [`Instant`] |
//! | the id generator | the session id is required on the start request |
//! | endpoint rendering | ids are separate; joining them with `-` loses where one ends (L108) |
//! | media provisioning, revocation | an [`Effect`] the caller carries out |
//! | archive writing | an [`Effect`] carrying the location, when one was named |
//! | notifications | an [`Effect::Alert`] with a level and a cause |
//! | the sweep's timer | [`Ledger::sweep`] takes the instant; a ticker is the caller's |
//!
//! # What is deliberately not like the reference
//!
//! Every change below is a gotcha the story named, and the reason is beside it.
//!
//! 1. **A duplicate session id is refused, never overwritten.** `c.sessions[sessionID] = session`
//!    (L138) has no existence check, so starting an id that is already stored replaces the record -
//!    across tenants, and after it was closed - returns success, and destroys the earlier status,
//!    history and recording location without a signal. Here that start is
//!    [`Error::DuplicateSession`] and the ledger is unchanged.
//! 2. **Nothing is performed.** See above: every transition returns [`Effect`]s instead of calling
//!    out, so no failure is swallowed by a `_, _ =` and none happens on a goroutine nobody joins.
//! 3. **The id is the caller's.** A missing id became `sess-<UnixNano()%1000000>` (L101-103), which
//!    repeats every millisecond and is never checked, so two starts inside the same millisecond
//!    collided and one silently overwrote the other. A start with no id is
//!    [`Error::SessionIdRequired`]; the crate reads no clock, so it cannot mint one.
//! 4. **Measurements must be numbers.** A NaN frame rate read as healthy, because `NaN < 10.0` and
//!    `NaN > 120` are both false in Go (L184), so a stream reporting nothing was recorded as live.
//!    A non-finite frame rate or duration is [`Error::NotFinite`], and a negative dropped-frame
//!    count is [`Error::DroppedFramesNegative`]: it can never cross the threshold, so it would read
//!    as healthy however bad the stream was. The negative count is refused rather than kept, since
//!    keeping it would preserve exactly the blind spot the NaN fix removes.
//! 5. **A session is a value.** The reference returned the stored pointer from every read and
//!    transition (L155, L190, L231, L242, L252) and stored the caller's own metadata map (L131), so
//!    a caller could set a status or edit metadata with no transition and no record. Every returned
//!    session is an owned copy, and metadata is copied on the way in.
//! 6. **A second end is still allowed, and expiry is still not final.** Ending a closed session
//!    succeeds again and replaces the recording location; ending an expired one turns it `CLOSED`.
//!    Both are kept, because an operator ending a stream that already stopped is the ordinary case
//!    and refusing it would leave the archive unwritten. What is not kept is the reference's
//!    silence: each end is a fresh [`Effect`] list, so the caller sees a second archive write.
//! 7. **The sweep refuses a span of zero.** The watchdog substituted thirty seconds for any
//!    non-positive span (L260-262) while its own sweep, called directly, expired a session of age
//!    zero when handed a negative span. This crate has one sweep and no timer: it takes the instant
//!    and refuses [`Error::TtlNotPositive`]. [`Ttl::DEFAULT`] is the reference's thirty seconds, for
//!    a caller that wants that policy and applies it itself.
//! 8. **No endpoint is built.** `agent-<tenant>-<agent>-<session>` (L108) joins three ids with a
//!    delimiter any of them may contain, so tenant `a-b` with agent `c` and tenant `a` with agent
//!    `b-c` render the same key. Ids stay separate on [`Effect`] and on [`Session`].
//! 9. **No estate defaults.** An empty media host became a fixed LAN address and a missing
//!    resolution became `1920x1080` (L83-85, L134-136). There is no host here at all. The
//!    resolution is [`DEFAULT_RESOLUTION`], a documented constant of the record shape with no
//!    deployment meaning.
//!
//! # Determinism
//!
//! Sessions are held in a `BTreeMap`, so [`Ledger::list`] is ordered by session id and not by
//! insertion, and a sweep visits sessions in the same order. No string is rendered to compare or
//! identify anything, no id is joined with a delimiter, and no float is formatted into a decision.
//! Time arithmetic is in `i128` nanoseconds, so no pair of instants can overflow a comparison.
//!
//! # Example
//!
//! ```rust
//! use stream_session_ledger::{Instant, Ledger, SessionStatus, StartRequest, Telemetry, Ttl};
//!
//! let ledger = Ledger::new();
//! let started = ledger
//!     .start(
//!         &StartRequest::new("session-1", "tenant-a", "agent-1"),
//!         Instant::from_secs(1_000),
//!     )
//!     .expect("a start with an id, a tenant and an agent");
//! assert_eq!(started.session.status, SessionStatus::Provisioned);
//! assert_eq!(
//!     started.effects.iter().map(|effect| effect.kind()).collect::<Vec<_>>(),
//!     ["provision", "announce"]
//! );
//!
//! let live = started
//!     .ledger
//!     .heartbeat(
//!         "session-1",
//!         &Telemetry::new(30.0, 4),
//!         Instant::from_secs(1_005),
//!     )
//!     .expect("a heartbeat on a session that has not ended");
//! assert_eq!(live.session.status, SessionStatus::Live);
//!
//! let ended = live
//!     .ledger
//!     .end("session-1", "artifact://example/session-1")
//!     .expect("an end");
//! assert_eq!(ended.session.status, SessionStatus::Closed);
//! assert_eq!(ended.effects.len(), 3);
//!
//! // A heartbeat on a terminal session is refused, and the refusal names the status.
//! let late = ended
//!     .ledger
//!     .heartbeat(
//!         "session-1",
//!         &Telemetry::new(30.0, 0),
//!         Instant::from_secs(1_010),
//!     )
//!     .expect_err("a session that ended does not heartbeat");
//! assert_eq!(late.code(), "session_already_ended");
//!
//! // A sweep leaves terminal sessions alone, and a span of no time is refused.
//! let swept = ended
//!     .ledger
//!     .sweep(Instant::from_secs(9_000), Ttl::from_secs(30))
//!     .expect("a sweep");
//! assert!(swept.expired.is_empty());
//! assert_eq!(swept.ledger.len(), 1);
//! assert_eq!(
//!     ended
//!         .ledger
//!         .sweep(Instant::from_secs(9_000), Ttl::from_secs(0))
//!         .expect_err("a ttl must be positive")
//!         .code(),
//!     "ttl_not_positive"
//! );
//! ```

pub mod effect;
pub mod error;
pub mod instant;
pub mod ledger;
pub mod session;
pub mod telemetry;

pub use effect::{AlertCause, AlertLevel, Effect};
pub use error::{Error, NumericField};
pub use instant::{Instant, NANOS_PER_SECOND, Ttl};
pub use ledger::{Ledger, Outcome, StartRequest, Swept};
pub use session::{DEFAULT_RESOLUTION, Session, SessionStatus};
pub use telemetry::{MAX_DROPPED_FRAMES, MIN_FPS, Telemetry};
