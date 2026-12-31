//! `story-session-lease` — the story loop's execution state machine.
//!
//! A port of the estate's `loop_state` module: the four calls and one sweep that give a story one
//! owner at a time, a lease that expires when the owner dies, and a closure that cannot be silent.
//!
//! ```text
//! enqueue(story, agent)            idempotent; one session per story
//! claim(story, owner, ttl)         atomic; writes a lease with a deadline
//! start(story, note)               claimed -> running
//! heartbeat(story, ttl)            extends the lease while work is alive
//! close(story, state, reason)      terminal states require a reason, and emit a receipt
//! tick()                           expires dead leases; returns them to pending
//! ```
//!
//! plus `redirect`, `reopen`, and the outbox the loop delivers receipts through.
//!
//! # Why this exists at all
//!
//! The loop kept breaking for one reason that was never a bug in any single gate: there was no state
//! machine. Ownership was a comment, the reaper's clock lived in a blob that silently reset, and a
//! story could sit in Assigned forever because "not finished" was a legal resting state. This crate
//! is the shape that fixes it, and the reason it is a crate rather than a module is that nothing else
//! may keep its own idea of who owns what.
//!
//! # The seam: `LeaseStore`
//!
//! Every read and write goes through [`LeaseStore`]. The atomic claim is specified on the trait
//! itself — *conditional on the row still being pending* — because that condition is the whole
//! invariant and a store that gets it wrong cannot be repaired above the seam. [`MemoryStore`] is the
//! test double and the single-process default; [`SqliteStore`] is the one that survives a restart,
//! which is the property an in-memory map cannot have and the reason a loop that died keeps working.
//!
//! # What is deliberately not like the reference
//!
//! * **Side effects on the story record are behind [`StoryQueue`].** The reference writes
//!   `Task.workflow_state` directly from `tick`, `redirect` and `reopen`; a crate with no ambient
//!   authority returns the decisions and takes the write through a trait. [`NullQueue`] is the
//!   deployment where the loop owns the story row and nothing else, and it is what the ported tests
//!   use unless they are about the story moving.
//! * **A closure emits a canonical receipt.** The reference stores free prose in `receipt`. Here the
//!   receipt is a canonical JSON document — session, story, state, reason, closure time, attempt,
//!   transition count, note — plus its SHA-256, computed with `canonical-json`, so two deployments can
//!   agree on whether they closed the same turn the same way. Reconciliation inside `tick` emits one
//!   too, which the reference does not do at all: a reconciliation that closed a session without a
//!   receipt was the one path where a turn ended with nothing to check.
//! * **Session identifiers are minted from the story id**, not from a database sequence: the profile's
//!   `procedure` prefix plus a slug and eight hex digits of the story id's digest. Enqueueing twice
//!   then yields the same identifier without asking the store, which is what "idempotent" has to mean
//!   when two processes enqueue the same story at once.
//! * **The request's session user and the record layer** do not exist here. The
//!   acting identity is a field on the engine ([`LeaseEngine::actor`]) and defaults to `"unknown"`,
//!   exactly where the reference fell back to the same string.
//!
//! # Not yet ported, and named rather than implied
//!
//! `set_checkpoint` / `checkpoint`, `reset`, `finish`, `to_review`, `inventory` and the doctype
//! permissions around them. `to_review` and `finish` are story-record transitions rather than session
//! ones and belong with [`StoryQueue`]; `set_checkpoint` needs a column this port carries but no
//! command writes yet (`Session::checkpoint_sha` exists so the row shape does not change later).
//!
//! # Example
//!
//! ```
//! use naming_profile::Profile;
//! use story_session_lease::{
//!     CloseRequest, LeaseEngine, ManualClock, MemoryStore, NullQueue, SessionState, Timestamp,
//! };
//!
//! fn main() -> Result<(), story_session_lease::Error> {
//!     let store = MemoryStore::new();
//!     let clock = ManualClock::at(Timestamp::from_seconds(1_767_225_600));
//!     let profile = Profile::default_profile();
//!     let engine = LeaseEngine::new(&store, &clock, &profile, &NullQueue, "diverge:participant:ana");
//!
//!     // Enqueueing the same story twice yields one session.
//!     let first = engine.enqueue("story-a", "worker/loop@abc123", "task-1", "probe")?;
//!     assert!(first.created);
//!     assert_eq!(first.state, SessionState::Pending);
//!     assert!(!engine.enqueue("story-a", "worker/loop@abc123", "task-1", "probe")?.created);
//!
//!     // The claim is the fence: only its token may start, extend or close the turn.
//!     let claimed = engine.claim("story-a", "worker-1", 30)?;
//!     assert_eq!(claimed.attempt, 1);
//!     let running = engine.start("story-a", &claimed.token, "picked up")?;
//!     assert_eq!(running.state, SessionState::Running);
//!
//!     // A closure needs a reason and emits a canonical receipt.
//!     let closed = engine.close(&CloseRequest {
//!         story_id: "story-a",
//!         state: "done",
//!         reason: "work landed",
//!         external_ref: "",
//!         target: "",
//!         note: "",
//!         token: Some(&claimed.token),
//!     })?;
//!     assert_eq!(closed.state, SessionState::Done);
//!     assert!(!closed.receipt.is_empty());
//!     Ok(())
//! }
//! ```

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use naming_profile::Profile;

pub mod clock;
pub mod memory;
pub mod sqlite;

pub use clock::{Clock, ManualClock, SystemClock};
pub use memory::MemoryStore;
pub use sqlite::SqliteStore;

/// The profile role session identifiers are minted under.
///
/// A session is a running instance of the loop's procedure, and `procedure` is the role the default
/// profile already carries for exactly that. The crate refuses to mint without it rather than
/// inventing a prefix an operator did not configure.
pub const SESSION_ROLE: &str = "procedure";

/// The profile role transition identifiers would be minted under, if one were minted.
pub const TRANSITION_ROLE: &str = "event";

/// The states a session may be in. The strings are the wire form: they are what the reference's
/// columns hold and what an operator's dashboards count.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SessionState {
    /// Enqueued, nobody's.
    Pending,
    /// Leased to one owner until `lease_expires_at`.
    Claimed,
    /// Work has begun.
    Running,
    /// Halted, still leased: the owner is alive and waiting on something.
    Blocked,
    /// Closed because the work landed.
    Done,
    /// Closed because the work did not.
    Failed,
    /// Closed because the work was refused.
    Denied,
    /// Closed because someone stopped it.
    Canceled,
    /// Handed to another actor: a reviewer, research, or the dead-letter queue.
    HandedOff,
}

impl SessionState {
    /// Every state, in the reference's order.
    pub const ALL: [Self; 9] = [
        Self::Pending,
        Self::Claimed,
        Self::Running,
        Self::Blocked,
        Self::Done,
        Self::Failed,
        Self::Denied,
        Self::Canceled,
        Self::HandedOff,
    ];

    /// The states that end a turn.
    pub const TERMINAL: [Self; 5] = [
        Self::Done,
        Self::Failed,
        Self::Denied,
        Self::Canceled,
        Self::HandedOff,
    ];

    /// The states that hold a lease.
    pub const WORKING: [Self; 3] = [Self::Claimed, Self::Running, Self::Blocked];

    /// The wire form.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Claimed => "claimed",
            Self::Running => "running",
            Self::Blocked => "blocked",
            Self::Done => "done",
            Self::Failed => "failed",
            Self::Denied => "denied",
            Self::Canceled => "canceled",
            Self::HandedOff => "handed-off",
        }
    }

    /// Parse the wire form.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|s| s.as_str() == text)
    }

    /// Whether this state ends a turn.
    #[must_use]
    pub fn is_terminal(self) -> bool {
        Self::TERMINAL.contains(&self)
    }

    /// Whether this state holds a lease.
    #[must_use]
    pub fn is_working(self) -> bool {
        Self::WORKING.contains(&self)
    }
}

impl fmt::Display for SessionState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// An instant, in epoch seconds.
///
/// Seconds, not milliseconds: leases are measured in minutes, the reference's columns hold whole
/// seconds, and a finer unit would invite two writers to disagree about an instant that the database
/// had already rounded.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct Timestamp(i64);

impl Timestamp {
    /// The epoch.
    pub const EPOCH: Self = Self(0);

    /// From epoch seconds.
    #[must_use]
    pub const fn from_seconds(seconds: i64) -> Self {
        Self(seconds)
    }

    /// The epoch seconds.
    #[must_use]
    pub const fn seconds(self) -> i64 {
        self.0
    }

    /// This instant, `seconds` later (negative moves back).
    #[must_use]
    pub fn plus_seconds(self, seconds: i64) -> Self {
        Self(self.0.saturating_add(seconds))
    }

    /// The instant, rendered `YYYY-MM-DDTHH:MM:SSZ`.
    ///
    /// Times are UTC and have no fraction: the reference wrote the database's local clock and a
    /// receipt that renders differently in two timezones is not a receipt two deployments can compare.
    #[must_use]
    pub fn to_rfc3339(self) -> String {
        let (days, seconds_of_day) = (self.0.div_euclid(86_400), self.0.rem_euclid(86_400));
        let (year, month, day) = civil_from_days(days);
        let (hour, minute, second) = (
            seconds_of_day / 3_600,
            (seconds_of_day % 3_600) / 60,
            seconds_of_day % 60,
        );
        format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}Z")
    }
}

impl fmt::Display for Timestamp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_rfc3339())
    }
}

/// Days since the epoch to a proleptic Gregorian date. Howard Hinnant's `civil_from_days`.
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let day_of_era = z.rem_euclid(146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let year = year_of_era + era * 400;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_index = (5 * day_of_year + 2) / 153;
    let day = u32::try_from(day_of_year - (153 * month_index + 2) / 5 + 1).unwrap_or(1);
    let month = u32::try_from(if month_index < 10 {
        month_index + 3
    } else {
        month_index - 9
    })
    .unwrap_or(1);
    (if month <= 2 { year + 1 } else { year }, month, day)
}

/// One story's session: the record everything else in the loop reads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Session {
    /// The identifier this crate minted. Stable for the life of the session.
    pub session_id: String,
    /// The story this session is for. One session per story; the story id is the key.
    pub story_id: String,
    /// The story record's own name, when the deployment has one.
    pub task: Option<String>,
    /// Who the story was enqueued for, as the deployment names workers.
    pub agent_ref: String,
    /// Where the session is.
    pub state: SessionState,
    /// Opaque: the loop never reads it.
    pub payload: String,
    /// Claims made against this session, including the current one.
    pub attempt: u32,
    /// The owner of the current lease.
    pub claimed_by: Option<String>,
    /// When the current lease was taken.
    pub claimed_at: Option<Timestamp>,
    /// The last sign of life from the owner.
    pub heartbeat_at: Option<Timestamp>,
    /// When the current lease stops protecting the owner.
    pub lease_expires_at: Option<Timestamp>,
    /// Why the turn ended.
    pub closure_reason: Option<String>,
    /// Where the story was handed, when it was.
    pub closure_target: Option<String>,
    /// When the turn ended.
    pub closure_at: Option<Timestamp>,
    /// The canonical closure receipt, when there is one.
    pub receipt: Option<String>,
    /// The receipt's digest, for comparing two records without parsing them.
    pub receipt_digest: Option<String>,
    /// The artifact outside the loop: a task, a pull request.
    pub external_ref: Option<String>,
    /// What a reviewer asked for, carried into the next turn.
    pub guidance: Option<String>,
    /// The last thing that went wrong, for an operator.
    pub last_error: Option<String>,
    /// The commit a turn reached, when one was recorded.
    pub checkpoint_sha: Option<String>,
    /// When the checkpoint was recorded.
    pub checkpoint_at: Option<Timestamp>,
    /// When the session was created.
    pub created_at: Timestamp,
    /// When the row last changed.
    pub updated_at: Timestamp,
}

impl Session {
    /// A new session in `pending`, with nothing claimed.
    #[must_use]
    pub fn new(
        session_id: String,
        story_id: &str,
        agent_ref: &str,
        task: &str,
        payload: &str,
        now: Timestamp,
    ) -> Self {
        Self {
            session_id,
            story_id: story_id.to_owned(),
            task: (!task.is_empty()).then(|| task.to_owned()),
            agent_ref: agent_ref.to_owned(),
            state: SessionState::Pending,
            payload: payload.to_owned(),
            attempt: 0,
            claimed_by: None,
            claimed_at: None,
            heartbeat_at: None,
            lease_expires_at: None,
            closure_reason: None,
            closure_target: None,
            closure_at: None,
            receipt: None,
            receipt_digest: None,
            external_ref: None,
            guidance: None,
            last_error: None,
            checkpoint_sha: None,
            checkpoint_at: None,
            created_at: now,
            updated_at: now,
        }
    }
}

/// One entry in the append-only log.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Transition {
    /// Position in the log. Strictly increasing, never reused.
    pub seq: u64,
    /// The session this happened to.
    pub session: String,
    /// The story, denormalised so a log read needs no join.
    pub story_id: String,
    /// Where the record was. Empty for the first entry.
    pub from_state: String,
    /// Where it went.
    pub to_state: String,
    /// Who asked.
    pub actor: String,
    /// Why.
    pub reason: String,
    /// When.
    pub at: Timestamp,
}

/// An outbox row's state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutboxState {
    /// Waiting to be sent.
    Pending,
    /// Held for another attempt after a failure.
    Retained,
    /// Being sent right now.
    Sending,
    /// Sent.
    Delivered,
    /// Gave up.
    Failed,
}

impl OutboxState {
    /// The wire form.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Retained => "retained",
            Self::Sending => "sending",
            Self::Delivered => "delivered",
            Self::Failed => "failed",
        }
    }

    /// Parse the wire form.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        [
            Self::Pending,
            Self::Retained,
            Self::Sending,
            Self::Delivered,
            Self::Failed,
        ]
        .into_iter()
        .find(|s| s.as_str() == text)
    }
}

/// One message the loop owes the outside world.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutboxRow {
    /// The idempotency key: adding the same key twice yields one row.
    pub key: String,
    /// What kind of message it is.
    pub kind: String,
    /// Where it is.
    pub state: OutboxState,
    /// The body.
    pub payload: String,
    /// The session it belongs to, when it belongs to one.
    pub session: Option<String>,
    /// The story it belongs to.
    pub story_id: Option<String>,
    /// Delivery attempts.
    pub attempts: u32,
    /// Not before.
    pub next_attempt_at: Timestamp,
    /// When it was delivered.
    pub delivered_at: Option<Timestamp>,
    /// The last delivery error.
    pub last_error: Option<String>,
    /// When the row was created.
    pub created_at: Timestamp,
    /// When the row last changed.
    pub updated_at: Timestamp,
}

/// A store that could not do what it was asked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoreError {
    /// What happened, in one line.
    pub message: String,
}

impl StoreError {
    /// A store failure.
    #[must_use]
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}

impl fmt::Display for StoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for StoreError {}

/// Why a command did nothing.
///
/// The reference returned `{"ok": false, "reason": ...}` and callers matched on the prose. Each
/// refusal is a variant here so a caller cannot mistake one for another, and the prose is available
/// for an operator by [`Refusal::to_string`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// No session for that story.
    MissingSession,
    /// The session exists but is not `pending`.
    NotClaimable {
        /// Where it is instead.
        state: SessionState,
    },
    /// `start` needs a claimed session.
    NotClaimed {
        /// Where it is instead.
        state: SessionState,
    },
    /// `heartbeat` needs a session holding a lease.
    NotWorking {
        /// Where it is instead.
        state: SessionState,
    },
    /// The requested state does not end a turn.
    NotTerminalState {
        /// The state that was asked for.
        state: String,
    },
    /// A closure without a reason.
    ClosureRequiresReason,
    /// The session already ended.
    AlreadyClosed {
        /// Where it ended.
        state: SessionState,
    },
    /// A redirect without guidance.
    RedirectRequiresGuidance,
    /// Nothing has been done yet, so there is no turn to send back.
    NoTurnToRedirect {
        /// Where the session is.
        state: SessionState,
    },
    /// A session closed somewhere other than review cannot be reopened for another turn.
    ClosedForTarget {
        /// Where it was handed.
        target: Option<String>,
    },
    /// The lease moved: another owner holds it, or it was reclaimed at a later attempt.
    LeaseLost {
        /// Who holds it now, if anyone.
        claimed_by: Option<String>,
        /// The attempt it is on now.
        attempt: u32,
    },
    /// The lease expired before the owner acted, whether or not the sweep has noticed yet.
    LeaseExpired {
        /// The state the session is in.
        state: SessionState,
        /// When the lease ran out.
        expired_at: Timestamp,
    },
    /// A session holding a lease may only be closed by its owner, with its token.
    LeaseRequired {
        /// The state the session is in.
        state: SessionState,
    },
    /// The row moved between the read and the write. Another writer got there first.
    WriteConflict {
        /// The state this caller expected.
        expected_state: SessionState,
        /// The attempt this caller expected.
        expected_attempt: u32,
    },
    /// `outbox_mark` for a key that is not there.
    MissingOutbox {
        /// The key that was asked for.
        key: String,
    },
}

impl Refusal {
    /// The stable code for this refusal. The wire form of a refusal is its code, not its prose: a
    /// caller routes on this and logs the [`Display`] text beside it.
    pub fn code(&self) -> &'static str {
        match self {
            Self::MissingSession => "missing_session",
            Self::NotClaimable { .. } => "not_claimable",
            Self::NotClaimed { .. } => "not_claimed",
            Self::NotWorking { .. } => "not_working",
            Self::NotTerminalState { .. } => "not_terminal_state",
            Self::ClosureRequiresReason => "closure_requires_reason",
            Self::AlreadyClosed { .. } => "already_closed",
            Self::RedirectRequiresGuidance => "redirect_requires_guidance",
            Self::NoTurnToRedirect { .. } => "no_turn_to_redirect",
            Self::ClosedForTarget { .. } => "closed_for_target",
            Self::LeaseLost { .. } => "lease_lost",
            Self::LeaseExpired { .. } => "lease_expired",
            Self::LeaseRequired { .. } => "lease_required",
            Self::WriteConflict { .. } => "write_conflict",
            Self::MissingOutbox { .. } => "missing_outbox",
        }
    }
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingSession => f.write_str("missing session"),
            Self::NotClaimable { state } => write!(f, "not claimable (state {state})"),
            Self::NotClaimed { state } => write!(f, "not claimed (state {state})"),
            Self::NotWorking { state } => write!(f, "not working (state {state})"),
            Self::NotTerminalState { state } => write!(f, "'{state}' is not a terminal state"),
            Self::ClosureRequiresReason => f.write_str("a closure requires a reason"),
            Self::AlreadyClosed { state } => write!(f, "already closed (state {state})"),
            Self::RedirectRequiresGuidance => f.write_str("a redirect requires guidance"),
            Self::NoTurnToRedirect { state } => write!(f, "no turn to redirect (state {state})"),
            Self::ClosedForTarget { target } => match target {
                Some(target) => write!(f, "session closed for {target}"),
                None => f.write_str("session closed for no target"),
            },
            Self::LeaseLost {
                claimed_by,
                attempt,
            } => match claimed_by {
                Some(owner) => write!(f, "the lease is held by {owner} at attempt {attempt}"),
                None => write!(f, "no lease is held (attempt {attempt})"),
            },
            Self::LeaseExpired { state, expired_at } => {
                write!(f, "the lease expired at {expired_at} in {state}")
            }
            Self::LeaseRequired { state } => {
                write!(f, "a {state} session may only be closed by its owner")
            }
            Self::WriteConflict {
                expected_state,
                expected_attempt,
            } => write!(
                f,
                "the row moved: expected {expected_state} at attempt {expected_attempt}"
            ),
            Self::MissingOutbox { key } => write!(f, "no outbox row for '{key}'"),
        }
    }
}

/// Anything a command can fail with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// The command was refused; nothing changed.
    Refused(Refusal),
    /// The store failed. Something may have changed.
    Store(StoreError),
    /// The naming profile cannot mint what this crate needs.
    Profile(String),
    /// A receipt could not be canonicalised.
    Receipt(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Refused(refusal) => write!(f, "refused: {refusal}"),
            Self::Store(error) => write!(f, "store: {error}"),
            Self::Profile(message) => write!(f, "profile: {message}"),
            Self::Receipt(message) => write!(f, "receipt: {message}"),
        }
    }
}

impl std::error::Error for Error {}

impl From<StoreError> for Error {
    fn from(error: StoreError) -> Self {
        Self::Store(error)
    }
}

impl From<Refusal> for Error {
    fn from(refusal: Refusal) -> Self {
        Self::Refused(refusal)
    }
}

impl From<canonical_json::Error> for Error {
    fn from(error: canonical_json::Error) -> Self {
        Self::Receipt(error.to_string())
    }
}

impl From<serde_json::Error> for Error {
    fn from(error: serde_json::Error) -> Self {
        Self::Receipt(error.to_string())
    }
}

/// The closure receipt: a canonical document and its digest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Receipt {
    /// The canonical JSON, byte-for-byte as it was digested.
    pub document: String,
    /// The SHA-256 of `document`.
    pub digest: String,
}

/// Everything the state machine reads and writes.
///
/// The one method with an invariant rather than a translation is [`LeaseStore::claim_pending`]: it
/// must be atomic against every other claimer, conditional on the row still being `pending`, and it
/// must report whether *this* caller won. A store that cannot do that in one step cannot implement
/// this trait honestly — reading and then writing is exactly the race the trait exists to close.
pub trait LeaseStore: Send + Sync {
    /// Add a session. `Ok(false)` when that story already has one, which is what makes enqueue
    /// idempotent.
    ///
    /// # Errors
    /// Any store failure.
    fn insert_session(&self, session: &Session) -> Result<bool, StoreError>;

    /// The session for a story.
    ///
    /// # Errors
    /// Any store failure.
    fn session_by_story(&self, story_id: &str) -> Result<Option<Session>, StoreError>;

    /// The session with that identifier.
    ///
    /// # Errors
    /// Any store failure.
    fn session(&self, session_id: &str) -> Result<Option<Session>, StoreError>;

    /// Take the lease, conditionally on the row still being pending.
    ///
    /// `Ok(true)` means this caller won and the row is now `claimed` by `owner`; `Ok(false)` means
    /// the row was not pending and nothing was written.
    ///
    /// # Errors
    /// Any store failure.
    fn claim_pending(
        &self,
        story_id: &str,
        owner: &str,
        now: Timestamp,
        lease_expires_at: Timestamp,
    ) -> Result<bool, StoreError>;

    /// Write the session back, but only if the row still carries `expected_state` and
    /// `expected_attempt`.
    ///
    /// `Ok(false)` means somebody else moved the row first and **nothing was written**. There is no
    /// unconditional write on this trait: every state change is a compare-and-swap, because a stale
    /// owner's `heartbeat` arriving after its lease was reclaimed must not be able to overwrite the new
    /// owner's row — and because two sweeps racing each other must not both write what they inferred.
    ///
    /// # Errors
    /// Any store failure.
    fn save_if(
        &self,
        session: &Session,
        expected_state: SessionState,
        expected_attempt: u32,
    ) -> Result<bool, StoreError>;

    /// Return a session to pending, but only while it is still in `expected_state` at
    /// `expected_attempt` **and** its lease has expired at `now`.
    ///
    /// The lease condition is part of the write rather than a check before it: a heartbeat that lands
    /// between the sweep's read and its write extends the lease, and a sweep that wrote anyway would
    /// take a live worker's session away.
    ///
    /// # Errors
    /// Any store failure.
    fn expire_if(
        &self,
        session: &Session,
        expected_state: SessionState,
        expected_attempt: u32,
        now: Timestamp,
    ) -> Result<bool, StoreError>;

    /// Sessions holding a lease that has expired at `now`.
    ///
    /// # Errors
    /// Any store failure.
    fn working_with_expired_lease(&self, now: Timestamp) -> Result<Vec<Session>, StoreError>;

    /// Sessions in `pending`.
    ///
    /// # Errors
    /// Any store failure.
    fn pending(&self) -> Result<Vec<Session>, StoreError>;

    /// Sessions holding a lease.
    ///
    /// # Errors
    /// Any store failure.
    fn working(&self) -> Result<Vec<Session>, StoreError>;

    /// Every session, most recently changed first.
    ///
    /// # Errors
    /// Any store failure.
    fn queue(&self, limit: usize) -> Result<Vec<Session>, StoreError>;

    /// Every session's state, for a dashboard's counts.
    ///
    /// # Errors
    /// Any store failure.
    fn states(&self) -> Result<Vec<SessionState>, StoreError>;

    /// Append a transition. Returns the position it landed at.
    ///
    /// A store must never offer a way to change or remove one: the log is the record of what
    /// happened, and a record that can be edited is not evidence.
    ///
    /// # Errors
    /// Any store failure.
    fn append_transition(&self, transition: &Transition) -> Result<u64, StoreError>;

    /// A story's transitions, oldest first.
    ///
    /// # Errors
    /// Any store failure.
    fn transitions(&self, story_id: &str, limit: usize) -> Result<Vec<Transition>, StoreError>;

    /// How many transitions there are, in total.
    ///
    /// # Errors
    /// Any store failure.
    fn transition_count(&self) -> Result<usize, StoreError>;

    /// Add an outbox row. `Ok(false)` when the key is already there.
    ///
    /// # Errors
    /// Any store failure.
    fn outbox_insert(&self, row: &OutboxRow) -> Result<bool, StoreError>;

    /// Take up to `limit` due rows, marking them `sending`.
    ///
    /// # Errors
    /// Any store failure.
    fn outbox_claim(&self, now: Timestamp, limit: usize) -> Result<Vec<OutboxRow>, StoreError>;

    /// Mark a row. Returns `Ok(false)` when the key is not there.
    ///
    /// # Errors
    /// Any store failure.
    fn outbox_mark(
        &self,
        key: &str,
        state: OutboxState,
        now: Timestamp,
        retry_at: Option<Timestamp>,
        error: Option<&str>,
    ) -> Result<bool, StoreError>;

    /// The row with that key.
    ///
    /// # Errors
    /// Any store failure.
    fn outbox(&self, key: &str) -> Result<Option<OutboxRow>, StoreError>;
}

/// The story record outside the loop.
///
/// The reference writes `Task.workflow_state` from inside `tick`, `redirect` and `reopen`, because in
/// that deployment the session and the story live in the same database. Here the write is a decision
/// the engine returns and the deployment applies, so this crate can run where the story lives
/// somewhere else — or, with [`NullQueue`], nowhere.
pub trait StoryQueue: Send + Sync {
    /// The story's workflow state, when the deployment has one.
    ///
    /// # Errors
    /// Any store failure.
    fn workflow_state(&self, story_id: &str) -> Result<Option<String>, StoreError>;

    /// Move the story. `assignee` is advisory: a deployment without assignment ignores it.
    ///
    /// # Errors
    /// Any store failure.
    fn set_workflow_state(
        &self,
        story_id: &str,
        state: &str,
        assignee: Option<&str>,
    ) -> Result<(), StoreError>;

    /// Park an infrastructure-blocked story where a human can analyse it.
    ///
    /// # Errors
    /// Any store failure.
    fn dead_letter(&self, story_id: &str, guidance: &str, turns: u32) -> Result<(), StoreError>;
}

/// The deployment where the loop owns no story record.
#[derive(Debug, Default, Clone, Copy)]
pub struct NullQueue;

impl StoryQueue for NullQueue {
    fn workflow_state(&self, _story_id: &str) -> Result<Option<String>, StoreError> {
        Ok(None)
    }

    fn set_workflow_state(
        &self,
        _story_id: &str,
        _state: &str,
        _assignee: Option<&str>,
    ) -> Result<(), StoreError> {
        Ok(())
    }

    fn dead_letter(&self, _story_id: &str, _guidance: &str, _turns: u32) -> Result<(), StoreError> {
        Ok(())
    }
}

/// A story record in memory, so a test can watch the story move.
#[derive(Debug, Default)]
pub struct MemoryQueue {
    states: std::sync::Mutex<BTreeMap<String, String>>,
    assignments: std::sync::Mutex<Vec<(String, String, Option<String>)>>,
}

impl MemoryQueue {
    /// An empty queue.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Put a story in a state, as a deployment would before the loop sees it.
    pub fn seed(&self, story_id: &str, state: &str) {
        self.states
            .lock()
            .expect("queue is not poisoned")
            .insert(story_id.to_owned(), state.to_owned());
    }

    /// Every write the loop made, in order.
    #[must_use]
    pub fn writes(&self) -> Vec<(String, String, Option<String>)> {
        self.assignments
            .lock()
            .expect("queue is not poisoned")
            .clone()
    }
}

impl StoryQueue for MemoryQueue {
    fn workflow_state(&self, story_id: &str) -> Result<Option<String>, StoreError> {
        Ok(self
            .states
            .lock()
            .expect("queue is not poisoned")
            .get(story_id)
            .cloned())
    }

    fn set_workflow_state(
        &self,
        story_id: &str,
        state: &str,
        assignee: Option<&str>,
    ) -> Result<(), StoreError> {
        self.states
            .lock()
            .expect("queue is not poisoned")
            .insert(story_id.to_owned(), state.to_owned());
        self.assignments
            .lock()
            .expect("queue is not poisoned")
            .push((
                story_id.to_owned(),
                state.to_owned(),
                assignee.map(str::to_owned),
            ));
        Ok(())
    }

    fn dead_letter(&self, story_id: &str, _guidance: &str, _turns: u32) -> Result<(), StoreError> {
        self.set_workflow_state(story_id, "Proposed", None)?;
        self.set_workflow_state(story_id, "dead-letter", None)
    }
}

/// What `enqueue` did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Enqueued {
    /// The session, whether it was created now or already existed.
    pub session: String,
    /// Where it is.
    pub state: SessionState,
    /// Claims so far.
    pub attempt: u32,
    /// Whether this call created it.
    pub created: bool,
}

/// The right to act as a session's owner, for one turn.
///
/// A claim is not merely "you are the owner now"; it is "you are owner as of attempt N". Every write
/// only the owner may make — `start`, `heartbeat`, `close` — takes a token and fails closed when the
/// row no longer carries it. The attempt is what makes that a fence rather than a name check: an owner
/// whose lease expired and was reclaimed by somebody else still knows the owner's *name*, so a token
/// carrying only the name would let a stale worker write over a live one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LeaseToken {
    /// Who holds the lease.
    pub owner: String,
    /// Which claim this is. Increments on every successful claim.
    pub attempt: u32,
}

impl LeaseToken {
    /// A token for a claim.
    #[must_use]
    pub fn new(owner: impl Into<String>, attempt: u32) -> Self {
        Self {
            owner: owner.into(),
            attempt,
        }
    }

    /// Whether this token still describes the session's live lease.
    #[must_use]
    pub fn holds(&self, session: &Session) -> bool {
        session.claimed_by.as_deref() == Some(self.owner.as_str())
            && session.attempt == self.attempt
    }
}

/// Where a story goes when its turns were spent on the work rather than on faults.
pub const ESCALATION_TARGET: &str = "research";

/// Where a story goes when its turns were spent on infrastructure rather than on the work.
pub const DEAD_LETTER_TARGET: &str = "dead-letter";

/// Why a sweep returned a story to the queue: its lease had lapsed.
pub const REQUEUED_AFTER_EXPIRY: &str = "reaper: lease expired, story requeued";

/// Why a sweep returned a story to the queue: it was pending, and the story record had not noticed.
pub const REQUEUED_WHILE_PENDING: &str = "reaper: pending session, story requeued";

/// What `claim` did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Claimed {
    /// The session.
    pub session: String,
    /// The fence: pass this to `start`, `heartbeat` and `close`.
    pub token: LeaseToken,
    /// Where it is: `claimed`.
    pub state: SessionState,
    /// When the lease stops protecting the owner.
    pub lease_expires_at: Timestamp,
    /// Claims so far, including this one.
    pub attempt: u32,
}

/// What a redirect or reopen did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Redirected {
    /// Back on the queue for another turn.
    Reused {
        /// The session, unchanged.
        session: String,
        /// Which turn the work is now on.
        turn: u32,
        /// The limit that will send it elsewhere.
        max_turns: u32,
    },
    /// Handed to research, three strikes spent.
    Escalated {
        /// Who it went to.
        to: String,
        /// Turns spent.
        turns: u32,
    },
    /// Handed to the dead-letter queue, because the turns were spent on faults, not work.
    DeadLetter {
        /// Turns spent.
        turns: u32,
    },
}

/// One story the sweep moved back to the queue.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Requeued {
    /// The story.
    pub story: String,
    /// What the story record said before.
    pub from: String,
    /// Why the sweep moved it.
    pub reason: &'static str,
}

/// One session the sweep reconciled against the story record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reconciled {
    /// The story.
    pub story: String,
    /// What the session became.
    pub to: SessionState,
    /// The receipt the reconciliation emitted.
    pub receipt: String,
}

/// What `tick` did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tick {
    /// Stories whose lease had expired.
    pub stories: Vec<String>,
    /// Stories returned to the queue.
    pub requeued: Vec<Requeued>,
    /// Sessions closed because the story record said so.
    pub reconciled: Vec<Reconciled>,
}

impl Tick {
    /// How many leases expired.
    #[must_use]
    pub fn expired(&self) -> usize {
        self.stories.len()
    }
}

/// The state machine, over a store, a clock, a naming profile and a story record.
pub struct LeaseEngine<'a> {
    store: &'a dyn LeaseStore,
    clock: &'a dyn Clock,
    profile: &'a Profile,
    queue: &'a dyn StoryQueue,
    /// Who is asking, where the reference would have read the request's session user.
    pub actor: &'a str,
}

impl<'a> LeaseEngine<'a> {
    /// Wire the engine up.
    #[must_use]
    pub fn new(
        store: &'a dyn LeaseStore,
        clock: &'a dyn Clock,
        profile: &'a Profile,
        queue: &'a dyn StoryQueue,
        actor: &'a str,
    ) -> Self {
        Self {
            store,
            clock,
            profile,
            queue,
            actor,
        }
    }

    /// The acting identity, or `unknown` where the reference fell back to it.
    #[must_use]
    pub fn actor_or_unknown(&self) -> &str {
        if self.actor.trim().is_empty() {
            "unknown"
        } else {
            self.actor.trim()
        }
    }

    /// The session identifier this story is minted under.
    ///
    /// # Errors
    /// The profile has no `procedure` role to mint under, or the story id is empty.
    pub fn session_id_for(&self, story_id: &str) -> Result<String, Error> {
        if story_id.trim().is_empty() {
            return Err(Error::Profile("a story id is required".to_owned()));
        }
        let prefix = self.profile.prefix_for(SESSION_ROLE).ok_or_else(|| {
            Error::Profile(format!(
                "the naming profile carries no '{SESSION_ROLE}' role; session identifiers are minted under it"
            ))
        })?;
        let slug: String = story_id
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() {
                    c.to_ascii_lowercase()
                } else {
                    '-'
                }
            })
            .collect();
        let digest = canonical_json::canonical_sha256(&canonical_json::from_json(
            &serde_json::to_string(story_id)?,
        )?)?;
        Ok(format!("{prefix}{slug}-{}", &digest[..8]))
    }

    /// Idempotent: the story id is the key, so enqueueing twice returns the same session.
    ///
    /// # Errors
    /// A store failure, or a profile that cannot mint the session identifier.
    pub fn enqueue(
        &self,
        story_id: &str,
        agent_ref: &str,
        task: &str,
        payload: &str,
    ) -> Result<Enqueued, Error> {
        if let Some(existing) = self.store.session_by_story(story_id)? {
            return Ok(Enqueued {
                session: existing.session_id,
                state: existing.state,
                attempt: existing.attempt,
                created: false,
            });
        }
        let now = self.clock.now();
        let session = Session::new(
            self.session_id_for(story_id)?,
            story_id,
            agent_ref,
            task,
            payload,
            now,
        );
        // Two processes enqueueing the same story at once both pass the read above; the store's
        // unique key is what actually decides, and the loser reads the winner's row.
        if !self.store.insert_session(&session)? {
            let existing = self
                .store
                .session_by_story(story_id)?
                .ok_or(Refusal::MissingSession)?;
            return Ok(Enqueued {
                session: existing.session_id,
                state: existing.state,
                attempt: existing.attempt,
                created: false,
            });
        }
        self.append(
            &session,
            "",
            SessionState::Pending,
            self.actor_or_unknown(),
            "enqueued",
            now,
        )?;
        Ok(Enqueued {
            session: session.session_id,
            state: SessionState::Pending,
            attempt: 0,
            created: true,
        })
    }

    /// Atomic claim. Two callers racing produce one winner and one refusal.
    ///
    /// # Errors
    /// [`Refusal::MissingSession`] or [`Refusal::NotClaimable`], or a store failure.
    pub fn claim(&self, story_id: &str, owner: &str, ttl_minutes: i64) -> Result<Claimed, Error> {
        if owner.trim().is_empty() {
            return Err(Error::Profile("a claim requires an owner".to_owned()));
        }
        let now = self.clock.now();
        let lease_expires_at = now.plus_seconds(ttl_minutes.saturating_mul(60));
        if self.store.session_by_story(story_id)?.is_none() {
            return Err(Refusal::MissingSession.into());
        }
        let won = self
            .store
            .claim_pending(story_id, owner.trim(), now, lease_expires_at)?;
        // The store's conditional write decides; the row is read back anyway, because the reference
        // learned the same lesson from a driver that returned no rowcount: the row is the honest
        // test, and a "winner" that the row disagrees with is not one.
        let session = self
            .store
            .session_by_story(story_id)?
            .ok_or(Refusal::MissingSession)?;
        if !won
            || session.state != SessionState::Claimed
            || session.claimed_by.as_deref() != Some(owner.trim())
        {
            return Err(Refusal::NotClaimable {
                state: session.state,
            }
            .into());
        }
        self.append(
            &session,
            SessionState::Pending.as_str(),
            SessionState::Claimed,
            owner.trim(),
            &format!("lease {ttl_minutes}m"),
            now,
        )?;
        Ok(Claimed {
            session: session.session_id,
            token: LeaseToken::new(owner.trim(), session.attempt),
            state: session.state,
            lease_expires_at: session.lease_expires_at.unwrap_or(lease_expires_at),
            attempt: session.attempt,
        })
    }

    /// `claimed` -> `running`. The token proves the caller is still the owner.
    ///
    /// # Errors
    /// [`Refusal::MissingSession`], [`Refusal::NotClaimed`], [`Refusal::LeaseLost`],
    /// [`Refusal::LeaseExpired`] or [`Refusal::WriteConflict`], or a store failure.
    pub fn start(&self, story_id: &str, token: &LeaseToken, note: &str) -> Result<Session, Error> {
        let now = self.clock.now();
        let mut session = self
            .store
            .session_by_story(story_id)?
            .ok_or(Refusal::MissingSession)?;
        if !session.state.is_working() {
            return Err(Refusal::NotClaimed {
                state: session.state,
            }
            .into());
        }
        self.require_lease(&session, token, now)?;
        // Only a claimed session starts. `blocked` is a worker waiting on something, not a worker
        // beginning: the reference had one edge here and this port does not widen it.
        if session.state != SessionState::Claimed {
            return Err(Refusal::NotClaimed {
                state: session.state,
            }
            .into());
        }
        let before = session.state;
        session.state = SessionState::Running;
        session.heartbeat_at = Some(now);
        session.updated_at = now;
        self.write(&session, before, token.attempt)?;
        let actor = token.owner.clone();
        self.append(
            &session,
            before.as_str(),
            SessionState::Running,
            &actor,
            note,
            now,
        )?;
        Ok(session)
    }

    /// Extend the lease while work is alive. No transition: a heartbeat is not a change of state.
    ///
    /// Refused when the lease has already expired, even if the sweep has not run yet: a lease that
    /// lapsed stops protecting its owner at the instant it lapsed, and letting a heartbeat revive it
    /// afterwards is how two owners end up working the same story.
    ///
    /// # Errors
    /// [`Refusal::MissingSession`], [`Refusal::NotWorking`], [`Refusal::LeaseLost`],
    /// [`Refusal::LeaseExpired`] or [`Refusal::WriteConflict`], or a store failure.
    pub fn heartbeat(
        &self,
        story_id: &str,
        token: &LeaseToken,
        ttl_minutes: i64,
    ) -> Result<Timestamp, Error> {
        let now = self.clock.now();
        let mut session = self
            .store
            .session_by_story(story_id)?
            .ok_or(Refusal::MissingSession)?;
        if !session.state.is_working() {
            return Err(Refusal::NotWorking {
                state: session.state,
            }
            .into());
        }
        self.require_lease(&session, token, now)?;
        let lease_expires_at = now.plus_seconds(ttl_minutes.saturating_mul(60));
        let before = session.state;
        session.heartbeat_at = Some(now);
        session.lease_expires_at = Some(lease_expires_at);
        session.updated_at = now;
        self.write(&session, before, token.attempt)?;
        Ok(lease_expires_at)
    }

    /// Close a turn. A closure is a contract: no terminal state without a reason, and none without a
    /// receipt.
    ///
    /// A session holding a lease may only be closed by its owner, with its token; a session holding no
    /// lease (still pending) may be closed administratively without one. The distinction is deliberate:
    /// an unauthenticated close must not be able to take a story away from a worker who is on it.
    ///
    /// # Errors
    /// [`Refusal::NotTerminalState`], [`Refusal::ClosureRequiresReason`], [`Refusal::MissingSession`],
    /// [`Refusal::AlreadyClosed`], [`Refusal::LeaseRequired`], [`Refusal::LeaseLost`],
    /// [`Refusal::LeaseExpired`] or [`Refusal::WriteConflict`], or a store failure.
    pub fn close(&self, request: &CloseRequest<'_>) -> Result<Closed, Error> {
        let state =
            SessionState::parse(request.state).ok_or_else(|| Refusal::NotTerminalState {
                state: request.state.to_owned(),
            })?;
        if !state.is_terminal() {
            return Err(Refusal::NotTerminalState {
                state: request.state.to_owned(),
            }
            .into());
        }
        if request.reason.trim().is_empty() {
            return Err(Refusal::ClosureRequiresReason.into());
        }
        let now = self.clock.now();
        let mut session = self
            .store
            .session_by_story(request.story_id)?
            .ok_or(Refusal::MissingSession)?;
        if session.state.is_terminal() {
            return Err(Refusal::AlreadyClosed {
                state: session.state,
            }
            .into());
        }
        let expected_attempt = match request.token {
            Some(token) => {
                if !session.state.is_working() {
                    return Err(Refusal::LeaseLost {
                        claimed_by: session.claimed_by.clone(),
                        attempt: session.attempt,
                    }
                    .into());
                }
                self.require_lease(&session, token, now)?;
                token.attempt
            }
            None => {
                if session.state.is_working() {
                    return Err(Refusal::LeaseRequired {
                        state: session.state,
                    }
                    .into());
                }
                session.attempt
            }
        };
        let before = session.state;
        session.state = state;
        session.closure_reason = Some(request.reason.trim().to_owned());
        session.closure_target = non_empty(request.target);
        session.closure_at = Some(now);
        session.external_ref = non_empty(request.external_ref);
        session.lease_expires_at = None;
        session.updated_at = now;
        let receipt = self.make_receipt(&session, request.note)?;
        session.receipt = Some(receipt.document.clone());
        session.receipt_digest = Some(receipt.digest.clone());
        self.write(&session, before, expected_attempt)?;
        let actor = session
            .claimed_by
            .clone()
            .unwrap_or_else(|| self.actor_or_unknown().to_owned());
        self.append(
            &session,
            before.as_str(),
            state,
            &actor,
            request.reason.trim(),
            now,
        )?;
        Ok(Closed {
            session: session.session_id,
            state,
            closure_at: now,
            receipt: receipt.digest,
        })
    }

    /// Send the story back for another turn, or hand it on when the turns are spent.
    ///
    /// # Errors
    /// [`Refusal::RedirectRequiresGuidance`], [`Refusal::MissingSession`],
    /// [`Refusal::NoTurnToRedirect`] or [`Refusal::AlreadyClosed`], or a store failure.
    pub fn redirect(&self, request: &RedirectRequest<'_>) -> Result<Redirected, Error> {
        if request.guidance.trim().is_empty() {
            return Err(Refusal::RedirectRequiresGuidance.into());
        }
        let now = self.clock.now();
        let mut session = self
            .store
            .session_by_story(request.story_id)?
            .ok_or(Refusal::MissingSession)?;
        let infra = request.cause == "infra";
        if matches!(session.state, SessionState::Pending | SessionState::Claimed) && !infra {
            return Err(Refusal::NoTurnToRedirect {
                state: session.state,
            }
            .into());
        }
        if session.state.is_terminal() {
            return Err(Refusal::AlreadyClosed {
                state: session.state,
            }
            .into());
        }
        let turns = session.attempt;
        let before = session.state;
        if turns >= request.max_turns {
            let target = if infra {
                DEAD_LETTER_TARGET
            } else {
                ESCALATION_TARGET
            };
            session.state = SessionState::HandedOff;
            session.closure_reason = Some("redirect-limit".to_owned());
            session.closure_target = Some(target.to_owned());
            session.closure_at = Some(now);
            session.guidance = Some(request.guidance.to_owned());
            session.lease_expires_at = None;
            session.updated_at = now;
            let receipt = self.make_receipt(&session, request.guidance)?;
            session.receipt = Some(receipt.document);
            session.receipt_digest = Some(receipt.digest);
            self.write(&session, before, turns)?;
            self.append(
                &session,
                before.as_str(),
                SessionState::HandedOff,
                request.who,
                if infra {
                    "three strikes: to dead letter"
                } else {
                    "three strikes: to research"
                },
                now,
            )?;
            if infra {
                self.queue
                    .dead_letter(request.story_id, request.guidance, turns)?;
                return Ok(Redirected::DeadLetter { turns });
            }
            self.queue
                .set_workflow_state(request.story_id, "Assigned", Some(ESCALATION_TARGET))?;
            return Ok(Redirected::Escalated {
                to: ESCALATION_TARGET.to_owned(),
                turns,
            });
        }
        session.state = SessionState::Pending;
        session.claimed_by = None;
        session.lease_expires_at = None;
        session.guidance = Some(request.guidance.to_owned());
        session.last_error = Some(format!("redirect turn {turns}"));
        session.updated_at = now;
        self.write(&session, before, turns)?;
        let reason = format!("redirect: {}", truncate(request.guidance, 150));
        self.append(
            &session,
            before.as_str(),
            SessionState::Pending,
            request.who,
            &reason,
            now,
        )?;
        self.queue
            .set_workflow_state(request.story_id, "Ready", None)?;
        Ok(Redirected::Reused {
            session: session.session_id,
            turn: turns + 1,
            max_turns: request.max_turns,
        })
    }

    /// Expire dead leases, return their stories to the queue, and reconcile against the story record.
    ///
    /// # Errors
    /// A store or story-record failure.
    pub fn tick(&self) -> Result<Tick, Error> {
        let now = self.clock.now();
        let stale = self.store.working_with_expired_lease(now)?;
        // What this sweep actually expired, not what it read. A row somebody else got to first is not
        // this sweep's work, and a sweep that reports it is reporting work it did not do.
        let mut expired_rows: Vec<Session> = Vec::new();
        for session in &stale {
            let before = session.state;
            let mut expired = session.clone();
            expired.state = SessionState::Pending;
            expired.claimed_by = None;
            expired.lease_expires_at = None;
            expired.last_error = Some(format!(
                "lease expired in {} (attempt {})",
                before, session.attempt
            ));
            expired.updated_at = now;
            // The lease is part of the write, so a heartbeat that landed between the read and this
            // write wins and the row is left alone.
            if !self
                .store
                .expire_if(&expired, before, session.attempt, now)?
            {
                continue;
            }
            self.append(
                &expired,
                before.as_str(),
                SessionState::Pending,
                "tick",
                "lease expired",
                now,
            )?;
            expired_rows.push(expired);
        }

        // One report per story. The two passes below overlap by construction — a session the first pass
        // requeued is pending, so the second pass sees it again — and without this a single expiry would
        // appear twice in the result and twice in the log.
        let mut requeued = Vec::new();
        let mut reported: BTreeSet<String> = BTreeSet::new();

        // An expired lease is not only a dead session; it is a story nobody is working. Returning the
        // session to pending without returning the story to the queue leaves it Running forever, and
        // the conductor only ever reads Ready stories.
        for session in &expired_rows {
            self.requeue_story(
                &session.story_id,
                Some(&session.session_id),
                REQUEUED_AFTER_EXPIRY,
                now,
                &mut requeued,
                &mut reported,
            )?;
        }
        // A pending session is a story waiting to be claimed, so a pending session whose story still
        // says Running is invisible work: requeue those too.
        for session in self.store.pending()? {
            self.requeue_story(
                &session.story_id,
                None,
                REQUEUED_WHILE_PENDING,
                now,
                &mut requeued,
                &mut reported,
            )?;
        }

        let mut reconciled = Vec::new();
        for session in self.store.working()? {
            let Some(story_state) = self.queue.workflow_state(&session.story_id)? else {
                continue;
            };
            let Some((target, reason)) = reconcile_target(&story_state) else {
                continue;
            };
            let before = session.state;
            let mut closed = session.clone();
            closed.state = target;
            closed.closure_reason = Some(reason.to_owned());
            closed.closure_at = Some(now);
            closed.lease_expires_at = None;
            closed.external_ref = closed
                .external_ref
                .clone()
                .or_else(|| Some(format!("task:{}", session.story_id)));
            closed.updated_at = now;
            let receipt = self.make_receipt(&closed, &format!("task is {story_state}"))?;
            closed.receipt = Some(receipt.document);
            closed.receipt_digest = Some(receipt.digest.clone());
            if !self.store.save_if(&closed, before, session.attempt)? {
                continue;
            }
            self.append(
                &closed,
                before.as_str(),
                target,
                "tick",
                &format!("task is {story_state}"),
                now,
            )?;
            reconciled.push(Reconciled {
                story: session.story_id,
                to: target,
                receipt: receipt.digest,
            });
        }

        Ok(Tick {
            stories: expired_rows.into_iter().map(|s| s.story_id).collect(),
            requeued,
            reconciled,
        })
    }

    /// Reopen a session that was handed off for review.
    ///
    /// `redirect` refuses terminal sessions, and rightly: a closed story has no turn to redirect. But
    /// a reviewer sending work back is the one case where a terminal session must become live again —
    /// the handoff ended the turn, and the next turn is a new one on the same record.
    ///
    /// # Errors
    /// [`Refusal::MissingSession`], [`Refusal::ClosedForTarget`], or whatever `redirect` refuses with
    /// for a session that is still live.
    pub fn reopen(&self, request: &RedirectRequest<'_>) -> Result<Redirected, Error> {
        let session = self
            .store
            .session_by_story(request.story_id)?
            .ok_or(Refusal::MissingSession)?;
        if !session.state.is_terminal() {
            return self.redirect(request);
        }
        if session.closure_target.as_deref() != Some("review") {
            return Err(Refusal::ClosedForTarget {
                target: session.closure_target.clone(),
            }
            .into());
        }
        let now = self.clock.now();
        let turns = session.attempt;
        let before = session.state;
        let mut session = session;
        if turns >= request.max_turns {
            let infra = request.cause == "infra";
            let target = if infra {
                DEAD_LETTER_TARGET
            } else {
                ESCALATION_TARGET
            };
            session.state = SessionState::HandedOff;
            session.closure_reason = Some("redirect-limit".to_owned());
            session.closure_target = Some(target.to_owned());
            session.closure_at = Some(now);
            session.guidance = Some(request.guidance.to_owned());
            session.updated_at = now;
            let receipt = self.make_receipt(&session, request.guidance)?;
            session.receipt = Some(receipt.document);
            session.receipt_digest = Some(receipt.digest);
            self.write(&session, before, turns)?;
            self.append(
                &session,
                before.as_str(),
                SessionState::HandedOff,
                request.who,
                if infra {
                    "three strikes: dead letter"
                } else {
                    "three strikes: to research"
                },
                now,
            )?;
            if infra {
                self.queue
                    .dead_letter(request.story_id, request.guidance, turns)?;
                return Ok(Redirected::DeadLetter { turns });
            }
            self.queue
                .set_workflow_state(request.story_id, "Assigned", Some(ESCALATION_TARGET))?;
            return Ok(Redirected::Escalated {
                to: ESCALATION_TARGET.to_owned(),
                turns,
            });
        }
        session.state = SessionState::Pending;
        session.claimed_by = None;
        session.lease_expires_at = None;
        session.closure_reason = None;
        session.closure_target = None;
        session.closure_at = None;
        session.receipt = None;
        session.receipt_digest = None;
        session.attempt = turns + 1;
        session.guidance = Some(request.guidance.to_owned());
        session.updated_at = now;
        self.write(&session, before, turns)?;
        let reason = format!("reopen: {}", truncate(request.guidance, 150));
        self.append(
            &session,
            before.as_str(),
            SessionState::Pending,
            request.who,
            &reason,
            now,
        )?;
        self.queue
            .set_workflow_state(request.story_id, "Ready", None)?;
        Ok(Redirected::Reused {
            session: session.session_id,
            turn: turns + 1,
            max_turns: request.max_turns,
        })
    }

    /// Add a message to the outbox. Idempotent by key.
    ///
    /// # Errors
    /// A store failure.
    pub fn outbox_add(
        &self,
        kind: &str,
        key: &str,
        payload: &str,
        session: Option<&str>,
        story_id: Option<&str>,
    ) -> Result<bool, Error> {
        let now = self.clock.now();
        let row = OutboxRow {
            key: key.to_owned(),
            kind: kind.to_owned(),
            state: OutboxState::Pending,
            payload: payload.to_owned(),
            session: session.map(str::to_owned),
            story_id: story_id.map(str::to_owned),
            attempts: 0,
            next_attempt_at: now,
            delivered_at: None,
            last_error: None,
            created_at: now,
            updated_at: now,
        };
        Ok(self.store.outbox_insert(&row)?)
    }

    /// Take up to `limit` due messages, marking them `sending`.
    ///
    /// # Errors
    /// A store failure.
    pub fn outbox_claim(&self, limit: usize) -> Result<Vec<OutboxRow>, Error> {
        let now = self.clock.now();
        Ok(self.store.outbox_claim(now, limit)?)
    }

    /// Mark a message delivered, failed or retained.
    ///
    /// # Errors
    /// [`Refusal::MissingOutbox`], or a store failure.
    pub fn outbox_mark(
        &self,
        key: &str,
        state: OutboxState,
        error: Option<&str>,
    ) -> Result<OutboxState, Error> {
        let now = self.clock.now();
        let retry_at = matches!(state, OutboxState::Failed | OutboxState::Retained)
            .then(|| now.plus_seconds(300));
        if !self.store.outbox_mark(key, state, now, retry_at, error)? {
            return Err(Refusal::MissingOutbox {
                key: key.to_owned(),
            }
            .into());
        }
        Ok(state)
    }

    /// The session for a story, as the handoff record a reviewer may read.
    ///
    /// # Errors
    /// [`Refusal::MissingSession`], or a store failure.
    pub fn session(&self, story_id: &str) -> Result<Session, Error> {
        self.store
            .session_by_story(story_id)?
            .ok_or_else(|| Refusal::MissingSession.into())
    }

    /// A story's transitions, oldest first.
    ///
    /// # Errors
    /// A store failure.
    pub fn history(&self, story_id: &str, limit: usize) -> Result<Vec<Transition>, Error> {
        Ok(self.store.transitions(story_id, limit)?)
    }

    /// The queue, most recently changed first, with its counts.
    ///
    /// # Errors
    /// A store failure.
    pub fn queue(
        &self,
        limit: usize,
    ) -> Result<(Vec<Session>, BTreeMap<SessionState, usize>), Error> {
        let sessions = self.store.queue(limit)?;
        let mut counts: BTreeMap<SessionState, usize> = BTreeMap::new();
        for state in self.store.states()? {
            *counts.entry(state).or_insert(0) += 1;
        }
        Ok((sessions, counts))
    }

    /// Return a story to the queue when nobody holds it.
    ///
    /// `holder` is the session this sweep just returned to pending, and the reference's rule is that a
    /// story is only requeued if no *other* session for it is live. `None` is the second rule: a
    /// pending session whose story still says Running is invisible work, because the conductor only
    /// ever reads Ready stories.
    /// Return a story to the queue when nobody holds it.
    ///
    /// `holder` is the session this sweep just returned to pending, and the reference's rule is that a
    /// story is only requeued if no *other* session for it is live. `None` is the second rule: a
    /// pending session whose story still says Running is invisible work, because the conductor only
    /// ever reads Ready stories.
    ///
    /// The transition this appends records the **story's** move (`Running` -> `Ready`), not the
    /// session's: the session was already pending when this ran. The reference wrote the same thing, and
    /// a log that called it a session transition would say a session changed state when the thing that
    /// moved was the story record.
    ///
    /// One report per story per sweep is enforced by the caller. Across two processes it is not: both
    /// can read `Running` before either writes `Ready`, and then both record a requeue. The story
    /// record is the deployment's, not this crate's, and making that write conditional needs a
    /// compare-and-swap on `StoryQueue` that this trait does not have — so the duplicate is stated here
    /// rather than papered over.
    fn requeue_story(
        &self,
        story_id: &str,
        holder: Option<&str>,
        reason: &'static str,
        now: Timestamp,
        requeued: &mut Vec<Requeued>,
        reported: &mut BTreeSet<String>,
    ) -> Result<(), Error> {
        if reported.contains(story_id) {
            return Ok(());
        }
        let Some(story_state) = self.queue.workflow_state(story_id)? else {
            return Ok(());
        };
        if story_state != "Running" && story_state != "Assigned" {
            return Ok(());
        }
        if let Some(holder) = holder {
            let mut live = self.store.working()?;
            live.extend(self.store.pending()?);
            if live
                .iter()
                .any(|s| s.session_id != *holder && s.story_id == story_id)
            {
                return Ok(());
            }
        }
        self.queue.set_workflow_state(story_id, "Ready", None)?;
        // Read the story back before reporting it. A queue that refuses the write — a workflow rule, a
        // permission, a deployment that does not own the field — must not be reported as a requeue,
        // because the reaper would then be claiming work it did not do.
        if self.queue.workflow_state(story_id)?.as_deref() != Some("Ready") {
            return Ok(());
        }
        let session = self
            .store
            .session_by_story(story_id)?
            .ok_or(Refusal::MissingSession)?;
        self.append_move(&session, &story_state, "Ready", "tick", reason, now)?;
        reported.insert(story_id.to_owned());
        requeued.push(Requeued {
            story: story_id.to_owned(),
            from: story_state,
            reason,
        });
        Ok(())
    }

    /// The lease this token claims to hold must still be the live one, and still be live.
    fn require_lease(
        &self,
        session: &Session,
        token: &LeaseToken,
        now: Timestamp,
    ) -> Result<(), Error> {
        if !token.holds(session) {
            return Err(Refusal::LeaseLost {
                claimed_by: session.claimed_by.clone(),
                attempt: session.attempt,
            }
            .into());
        }
        if let Some(expires) = session.lease_expires_at
            && expires < now
        {
            return Err(Refusal::LeaseExpired {
                state: session.state,
                expired_at: expires,
            }
            .into());
        }
        Ok(())
    }

    /// Write through the compare-and-swap, and report a lost race as a refusal rather than a panic.
    fn write(
        &self,
        session: &Session,
        expected_state: SessionState,
        expected_attempt: u32,
    ) -> Result<(), Error> {
        if self
            .store
            .save_if(session, expected_state, expected_attempt)?
        {
            return Ok(());
        }
        Err(Refusal::WriteConflict {
            expected_state,
            expected_attempt,
        }
        .into())
    }

    fn append(
        &self,
        session: &Session,
        from_state: &str,
        to_state: SessionState,
        actor: &str,
        reason: &str,
        at: Timestamp,
    ) -> Result<u64, Error> {
        self.append_move(session, from_state, to_state.as_str(), actor, reason, at)
    }

    /// Append a transition whose target state is named as text.
    ///
    /// Needed for the one entry in this log that is not a session state: the reaper records the story
    /// record's own move (`Running` -> `Ready`) against the session, exactly as the reference did.
    fn append_move(
        &self,
        session: &Session,
        from_state: &str,
        to_state: &str,
        actor: &str,
        reason: &str,
        at: Timestamp,
    ) -> Result<u64, Error> {
        let transition = Transition {
            seq: 0,
            session: session.session_id.clone(),
            story_id: session.story_id.clone(),
            from_state: from_state.to_owned(),
            to_state: to_state.to_owned(),
            actor: if actor.trim().is_empty() {
                self.actor_or_unknown().to_owned()
            } else {
                actor.trim().to_owned()
            },
            reason: reason.to_owned(),
            at,
        };
        Ok(self.store.append_transition(&transition)?)
    }

    fn make_receipt(&self, session: &Session, note: &str) -> Result<Receipt, Error> {
        let transitions = self.store.transitions(&session.story_id, usize::MAX)?.len();
        let document = serde_json::json!({
            "attempt": session.attempt,
            "closure_at": session.closure_at.map(|at| at.to_rfc3339()),
            "closure_target": session.closure_target,
            "external_ref": session.external_ref,
            "note": note,
            "reason": session.closure_reason,
            "session": session.session_id,
            "state": session.state.as_str(),
            "story_id": session.story_id,
            "transitions": transitions,
        });
        let value = canonical_json::from_json(&serde_json::to_string(&document)?)?;
        Ok(Receipt {
            document: canonical_json::canonical_string(&value)?,
            digest: canonical_json::canonical_sha256(&value)?,
        })
    }
}

/// What `close` was asked to do.
#[derive(Debug, Clone, Copy)]
pub struct CloseRequest<'a> {
    /// The story.
    pub story_id: &'a str,
    /// The terminal state, by wire name.
    pub state: &'a str,
    /// Why the turn ended. Required.
    pub reason: &'a str,
    /// The artifact: a task id, a pull request.
    pub external_ref: &'a str,
    /// Where the story went, when it went somewhere.
    pub target: &'a str,
    /// Free prose carried inside the receipt.
    pub note: &'a str,
    /// The fence, when the caller holds the lease. A session holding a lease can only be closed with
    /// its token; a pending one can be closed administratively without.
    pub token: Option<&'a LeaseToken>,
}

/// What `close` did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Closed {
    /// The session.
    pub session: String,
    /// Where it ended.
    pub state: SessionState,
    /// When.
    pub closure_at: Timestamp,
    /// The receipt's digest.
    pub receipt: String,
}

/// What `redirect` or `reopen` was asked to do.
#[derive(Debug, Clone, Copy)]
pub struct RedirectRequest<'a> {
    /// The story.
    pub story_id: &'a str,
    /// What the reviewer asked for.
    pub guidance: &'a str,
    /// How many turns before the story goes elsewhere.
    pub max_turns: u32,
    /// Who asked.
    pub who: &'a str,
    /// `work` when the worker's work was refused, `infra` when infrastructure refused it.
    pub cause: &'a str,
}

fn reconcile_target(story_state: &str) -> Option<(SessionState, &'static str)> {
    match story_state {
        "Review" => Some((SessionState::HandedOff, "worker-returned")),
        "Merged" | "Audited" => Some((SessionState::Done, "completed")),
        _ => None,
    }
}

fn non_empty(text: &str) -> Option<String> {
    (!text.trim().is_empty()).then(|| text.trim().to_owned())
}

fn truncate(text: &str, limit: usize) -> String {
    if text.chars().count() <= limit {
        return text.to_owned();
    }
    text.chars().take(limit).collect()
}
