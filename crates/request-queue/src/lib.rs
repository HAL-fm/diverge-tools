//! `request-queue` - a pending-request queue with attributed answers, and the gates on speaking.
//!
//! One process owns the account a request stream is delivered to, so requests are pulled rather than
//! pushed: a relay appends each arrival to a queue, a client lists what is waiting, and a human
//! client answers one by id. The answer is attributed to the client and the subject that gave it,
//! and the request leaves the queue. Posting into the one room the deployment allows is the same kind
//! of act as answering, so it is gated the same way, with a bound on the text and a per-minute limit.
//!
//! This crate owns those decisions over values. It reads no token, no file, no environment and no
//! clock, and it sends nothing: every operation takes the current state and returns the next one plus
//! what it recorded or planned, or a typed [`Refusal`].
//!
//! # The operations
//!
//! | Operation | Gate | Returns |
//! |---|---|---|
//! | [`listing()`] | none: listing is open to any caller and to none | what is live and what is spent, oldest first |
//! | [`answer()`] | an [`Answerer`]: verified, and a client the policy names for answering | the next state, with the request removed and an [`Answered`] record appended |
//! | [`send()`] | a [`Speaker`]: verified, and a client the policy names for sending | a [`SendPlan`]: the room and the trimmed text |
//! | [`enqueue`] | the caller's frame and the queue cap | the next state, with the requests the cap dropped |
//! | [`withdraw`] | the caller's id | the next state, with the request removed |
//! | [`forward`] | nothing, but nothing is written either | a [`RelayPlan`]: the frames to write and the records they carry |
//!
//! # Seams
//!
//! | The reference does | The caller supplies |
//! |---|---|
//! | decodes a token's payload and trusts it (`server.py::_claims`, lines 196-210) | a [`Caller`] built from claims, with a [`Verification`] the verifier states; token verification is a separate row |
//! | reads `/data/pending.json` and `/data/answered.json` (`server.py`, lines 40-41) | the [`State`], decoded from a [`Value`] or built from typed parts |
//! | reads and writes under a process lock (`server.py::_LOCK`, line 175) | concurrency: the crate is a pure transition, so the caller owns the lock or the transaction |
//! | reads the clock (`time.time()`, `server.py::_rate_limit`, line 352) | an [`Instant`] on every operation, and the send log inside the state |
//! | posts to the room (`server.py`, the send handler, lines 399-440) | the transport: this crate returns a [`SendPlan`] |
//! | writes answers to the daemon's stdin (`relay.py::writer`, lines 112-140) | the write, frame by frame, and the count it managed |
//! | reads the room id, client ids and limits from the environment | a [`Policy`], whose defaults are neutral spellings of the roles |
//!
//! # Example
//!
//! ```
//! use request_queue::{
//!     Actor, Caller, Expiry, Instant, Policy, Request, RequestId, State, answer, listing,
//! };
//!
//! # fn main() -> Result<(), request_queue::Refusal> {
//! let policy = Policy::standard();
//! let id = RequestId::new("r1")?;
//! let state = State::from_parts(
//!     vec![Request::new(id.clone(), "operator", "what now?", Expiry::Never)],
//!     Vec::new(),
//!     Vec::new(),
//!     Vec::new(),
//! )?;
//! let at = Instant::from_secs(1_800_000_000);
//!
//! assert_eq!(listing(&state, at).count(), 1);
//!
//! let caller = Caller::verified(Actor::new("diverge:client:human", "operator"));
//! let answerer = caller.answerer(&policy)?;
//! let turn = answer(&state, &answerer, &id, "this", at)?;
//! assert!(turn.state().pending().is_empty());
//! assert_eq!(turn.state().answered().len(), 1);
//! assert_eq!(turn.state().answered().first().map(|done| done.answered_by()), Some("diverge:client:human"));
//! # Ok(())
//! # }
//! ```
//!
//! # Gotchas
//!
//! Each is a place the reference's behaviour was read off its source and, where possible, measured
//! against a running copy. Each says what this crate does instead and why. Every measurement below
//! was reproduced by driving the reference's own functions; the numbers quoted are theirs.
//!
//! 1. **Claims are decoded without verification.** `_claims` base64-decodes the payload and never
//!    checks the signature (`server.py`, lines 196-210), so a forged `h.<payload>.sig` still yields
//!    its `azp`, an expired `exp` is accepted, and a forwarded token beats the authorization header
//!    (all measured). This crate does not decode tokens. Claims arrive as a [`ClaimSet`] a verifier
//!    has read, and the caller states its verdict with [`Verification`]; only [`Caller::Verified`]
//!    can produce an [`Answerer`] or a [`Speaker`]. An unverified, anonymous or unnamed caller may
//!    list and is refused for answering and sending ([`Refusal::ActorUnverified`],
//!    [`Refusal::ActorAnonymous`], [`Refusal::ClientUnnamed`]) - fail closed, because the reference
//!    has no way to tell a checked token from a forged one and this crate refuses to guess. Token
//!    verification is a separate row; this is the seam it plugs into.
//! 2. **Malformed claims crash.** A payload that is a JSON array or string raises `AttributeError`
//!    from `actor_of` (`server.py`, line 215: `claims.get`), fewer than three dot-parts yield `{}`,
//!    a payload that is not JSON yields `{}`, and a non-string `azp` passes through as the client
//!    (measured: `5`). Here a claim that was not text is [`Refusal::ClaimNotText`] and a payload that
//!    was not an object is [`Refusal::ClaimsNotObject`]. A malformed claim is refused even when the
//!    fallback would not have read it, because a verifier that passed it on has not established an
//!    identity.
//! 3. **Ids need not be present or unique.** The relay queues a frame with no id as `null`
//!    (`relay.py`, line 84), the answer matches it, and a second id-less frame then counts as a
//!    duplicate (measured). An answer removes every entry with the id and records the first, so
//!    `[d, d, e]` answers `d` and leaves one entry. A pending id of `5` is not matched by the string
//!    `"5"` (measured). Here an id is a [`RequestId`], which is non-empty by construction; pending
//!    ids are unique, so a snapshot holding `[d, d, e]` is refused ([`Refusal::QueueDuplicateId`])
//!    and an id-less request is refused at the frame ([`Refusal::RequestIdMissing`]); an enqueue
//!    whose id is pending or already answered is refused ([`Refusal::RequestIdPending`],
//!    [`Refusal::RequestIdAnswered`]), where the reference skips the duplicate silently and would
//!    queue an answered one again. Matching is still by explicit text id, never by position
//!    ([gotcha 11](#gotchas)).
//! 4. **Empty and non-string answers are recorded.** A missing answer is stored as `""`, whitespace
//!    exactly as given, and an object as an object (all measured, `server.py`, line 689:
//!    `args.get("answer", "")`). Here an answer is a string and empty is refused
//!    ([`Refusal::AnswerEmpty`]); whitespace is an answer and is recorded as given; a stored record
//!    whose answer is not text is refused when the snapshot is decoded ([`Refusal::AnswerNotText`]).
//! 5. **Expiry is not enforced.** A request dated 2000-01-01 is listed and answerable (measured);
//!    the relay only ever writes the placeholder text `when the asker gives up` (`relay.py`, line
//!    98) and nothing reads it. Here expiry is a value: [`Expiry::Never`] (no expiry, or the policy's
//!    placeholder text) or [`Expiry::At`] an instant the caller supplies. [`listing()`] leaves a spent
//!    request out of the live list and reports it separately; [`answer()`] refuses it
//!    ([`Refusal::RequestExpired`]); the expiry is the first instant the request is no longer
//!    offered, so an instant exactly at it is spent.
//! 6. **A corrupt queue reads as empty and is overwritten.** `_load` returns its default for any
//!    `ValueError` (`server.py`, lines 180-185), so a pending file that is not JSON lists as empty; a
//!    corrupt answered file is overwritten by the next answer, losing the history; a queue that is a
//!    JSON object reports a count of one; and a queue holding a string entry raises when answered
//!    (all measured). Here a snapshot is a [`Value`] and [`State::from_snapshot`] refuses what it
//!    cannot read ([`Refusal::QueueNotList`], [`Refusal::QueueEntryNotObject`],
//!    [`Refusal::AnsweredNotList`], [`Refusal::RelayedNotList`]) instead of treating it as empty. An
//!    absent snapshot still reads as an empty list, because a file that is not there is not a
//!    corrupt one. An expiry stored as text the crate does not read is refused
//!    ([`Refusal::ExpiryUnparsed`]): the crate reads no date format, so the caller parses its own.
//! 7. **The cap silently drops the oldest request.** `store(PENDING, pending[-200:])` (`relay.py`,
//!    line 100) keeps the newest two hundred and says nothing (measured: 205 distinct ids leave
//!    `q5..q204`). Here the cap is the policy's ([`Policy::queue_cap`]) and the dropped requests are
//!    returned in [`Outcome::Queued`] so the caller can record them. A cap of zero is refused
//!    ([`Refusal::QueueCapZero`]).
//! 8. **A zero limit crashes, and the window is a sliding minute with an exact-60 boundary.** With a
//!    limit of zero the reference indexes an empty log (`server.py`, line 356: `_SEND_LOG[0]`) and
//!    raises `IndexError`; an entry exactly sixty seconds old is dropped by `now - t < 60` (line
//!    354) and the new send is then recorded, so a log that held three entries ends with three
//!    (measured). Here a limit of zero is refused by the policy ([`Refusal::SendLimitZero`]); the
//!    window and the boundary are kept, and the send log and the instant are inputs, so the same
//!    state and instant always give the same answer.
//! 9. **A second answer for an already-relayed id is never forwarded.** The relay's set is keyed by
//!    id (`relay.py`, lines 117-119: `done = {r.get("id") for r in relayed}`), so an answer whose id
//!    is already there is not sent again, whatever its body. That is kept and pinned rather than
//!    fixed: an answer can only be recorded once here, because the request leaves the queue, so the
//!    case is reachable only through a duplicated stored record, and forwarding it twice would
//!    answer one request twice downstream.
//! 10. **Withdrawal and answering race across processes.** The reference writes whole files under a
//!     process lock (`server.py::_LOCK`, line 175; `relay.py::_lock`, line 32), which is safe for one
//!     process only. This crate is a pure state transition - the current state in, the next state
//!     out - so the caller owns concurrency: take a lock, a transaction or a compare-and-swap around
//!     the read, the operation and the write, and a transition is the value that belongs under it.
//! 11. **Matching is by explicit id, never by position.** The reference finds the first entry whose
//!     id equals the one given (`server.py`, line 690) and removes every entry with that id (line
//!     688). That is kept: no operation takes an index, and listing order is insertion order, because
//!     the order requests arrived in is what a reader is being shown.
//! 12. **Vocabulary is deployment data.** Client ids, the room id, the placeholder expiry text, the
//!     limits and the tool names are the deployment's, not the crate's. Here they are the policy
//!     ([`PolicySpec`]) with neutral defaults: `diverge:client:human` and `diverge:client:console`
//!     may answer, the send set defaults to the answer set, the room defaults to `!room:example`, the
//!     limit to three a minute, the queue cap to 200 and the text bound to 32,000 characters. A
//!     requested room is compared byte for byte, so `" !room:example"` is a different room and is
//!     refused (measured).
//!
//! # No ambient authority
//!
//! No environment, no filesystem, no network, no process, no clock, no randomness, and no runtime
//! dependency of any kind. Nothing here panics on caller input: every failure is a [`Refusal`] with
//! a stable code, and every arithmetic step on a supplied instant, cap or limit is checked or exact.

#![forbid(unsafe_code)]
#![deny(missing_docs)]

pub mod actor;
pub mod answer;
pub mod frame;
pub mod instant;
pub mod listing;
pub mod policy;
pub mod refusal;
pub mod relay;
pub mod request;
pub mod send;
pub mod snapshot;
pub mod state;
pub mod turn;
pub mod value;

pub use crate::actor::{Actor, Answerer, Caller, Claim, ClaimSet, Speaker, Verification};
pub use crate::answer::answer;
pub use crate::frame::{Block, Frame, RequestFrame};
pub use crate::instant::Instant;
pub use crate::listing::{Listing, listing};
pub use crate::policy::{
    DEFAULT_ANSWER_CLIENTS, DEFAULT_MAX_TEXT, DEFAULT_NEVER_EXPIRES, DEFAULT_QUEUE_CAP,
    DEFAULT_RELAYED_CAP, DEFAULT_ROOM, DEFAULT_SEND_LIMIT, Policy, PolicySpec,
};
pub use crate::refusal::Refusal;
pub use crate::relay::{AnswerFrame, RelayPlan, enqueue, forward, withdraw};
pub use crate::request::{Expiry, Request, RequestId};
pub use crate::send::{SEND_WINDOW_SECS, SendPlan, SendRequest, send};
pub use crate::state::{Answered, Relayed, State};
pub use crate::turn::{Outcome, Transition};
pub use crate::value::Value;
