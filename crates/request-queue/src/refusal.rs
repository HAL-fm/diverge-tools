//! Why a queue operation was refused.
//!
//! The reference raises and the handler reports the English sentence; this crate names every way an
//! operation can fail, with a stable [`Refusal::code`], so a caller can count a class of failure and
//! answer its own protocol without parsing a message. A refusal means nothing changed: no request
//! was queued, no answer recorded, no send planned.

use std::fmt;

use crate::instant::Instant;

/// Why a queue, an answer, a send or a relay pass was refused.
///
/// Every variant carries a stable [`code`](Self::code); none is renamed once it has shipped. The
/// `Display` text is for an operator to read and is never the thing a caller branches on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// The caller presented claims that nothing verified.
    ///
    /// This is [gotcha 1](crate#gotchas): the reference decodes a token itself and trusts whatever
    /// the payload says (`server.py::_claims`, lines 196-210), so an unverified claim is
    /// indistinguishable from a checked one. Here it is a refusal.
    ActorUnverified {
        /// The client the unverified claims named, possibly empty.
        client: String,
    },
    /// No caller is attached to the operation at all.
    ActorAnonymous,
    /// The verified claims name no client, so the caller cannot be matched against any list.
    ClientUnnamed,
    /// A verified client that the answer policy does not name.
    ClientNotAnswerClient {
        /// The client the token was issued to.
        client: String,
        /// The clients the policy names, sorted and joined for a message.
        allowed: String,
    },
    /// A verified client that the send policy does not name.
    ClientNotSendClient {
        /// The client the token was issued to.
        client: String,
        /// The clients the policy names, sorted and joined for a message.
        allowed: String,
    },
    /// A claims value was not an object, so it has no client and no subject.
    ///
    /// This is [gotcha 2](crate#gotchas): the reference reads a payload that is an array or a
    /// string and raises `AttributeError` from `actor_of` (`server.py`, lines 213-219).
    ClaimsNotObject {
        /// What arrived instead of an object.
        found: &'static str,
    },
    /// A claim this crate reads was not text.
    ///
    /// Also [gotcha 2](crate#gotchas): a numeric `azp` passes through `actor_of` as the client
    /// (measured: `5`), and every later comparison in Python quietly fails against it.
    ClaimNotText {
        /// The claim's name.
        field: &'static str,
        /// What arrived instead of text.
        found: &'static str,
    },
    /// A policy's client list named a blank client.
    ///
    /// The blank client is the one the reference reports as `an unnamed client`, so allowing it
    /// into a list would authorize every token that names no client.
    ClientIdBlank {
        /// The policy field that carried the blank entry.
        field: &'static str,
    },
    /// The send limit is zero.
    ///
    /// This is [gotcha 8](crate#gotchas): with a limit of zero the reference indexes an empty log
    /// (`server.py::_rate_limit`, line 356: `_SEND_LOG[0]`) and raises `IndexError`.
    SendLimitZero,
    /// The queue cap is zero, so no enqueue could ever be kept.
    QueueCapZero,
    /// The maximum text length is zero, so no send could ever be accepted.
    MaxTextZero,
    /// The relayed-list cap is zero, so no relayed answer could ever be recorded.
    RelayedCapZero,
    /// The policy names no room, so nothing may be sent.
    NoRoomConfigured,
    /// A requested room is not the one the policy names.
    ///
    /// The comparison is byte for byte, as the reference's `!=` is (`server.py::_room`, lines
    /// 274-285): `" !room:example"` differs from `"!room:example"` by a leading space and is
    /// refused, measured.
    RoomNotAllowlisted {
        /// The room that was asked for.
        room: String,
        /// The one room the policy names.
        allowed: String,
    },
    /// A request arrived without a non-empty id.
    ///
    /// This is [gotcha 3](crate#gotchas): the reference queues a frame whose id is absent as
    /// `null`, answers it, and then treats every later id-less frame as a duplicate of it.
    RequestIdMissing,
    /// A request id was present but was not text.
    RequestIdNotText {
        /// What arrived instead of text.
        found: &'static str,
    },
    /// A request with this id is already pending.
    RequestIdPending {
        /// The id that is already pending.
        id: String,
    },
    /// A request with this id has already been answered.
    RequestIdAnswered {
        /// The id that has already been answered.
        id: String,
    },
    /// No pending request carries this id.
    NoPendingRequest {
        /// The id that named nothing.
        id: String,
    },
    /// The request has expired, so it is no longer offered and may not be answered.
    ///
    /// This is [gotcha 5](crate#gotchas): the reference never reads `expires` at all, so a request
    /// dated 2000-01-01 is listed and answerable (measured).
    RequestExpired {
        /// The request's id.
        id: String,
        /// The instant it expired at.
        expires: Instant,
    },
    /// An answer was empty.
    ///
    /// This is [gotcha 4](crate#gotchas): the reference records a missing answer as `""`, an
    /// object as an object, and whitespace as whitespace (all measured).
    AnswerEmpty,
    /// A stored answered record held something that is not text as its answer.
    AnswerNotText {
        /// What the record held instead of text.
        found: &'static str,
    },
    /// The text to send was empty or only whitespace.
    TextRequired,
    /// The text to send is longer than the policy allows.
    TextTooLong {
        /// The policy's maximum, in characters.
        limit: usize,
        /// How many characters the text holds, counted after trimming.
        found: usize,
    },
    /// The send log already holds as many messages in the last minute as the policy allows.
    RateLimited {
        /// The policy's messages per minute.
        limit: usize,
        /// Whole seconds to wait, one more than the remaining part of the oldest message's minute.
        retry_after: u64,
    },
    /// A pending snapshot was not a list.
    ///
    /// This is [gotcha 6](crate#gotchas): the reference's `_load` returns its default for any
    /// `ValueError`, so a queue file that is not JSON reads as empty and is then overwritten
    /// (measured).
    QueueNotList {
        /// What the snapshot held instead of a list.
        found: &'static str,
    },
    /// A pending snapshot held an entry that is not an object, so it has no id and no text.
    QueueEntryNotObject {
        /// The entry's position in the snapshot, counted from zero.
        position: usize,
        /// What the entry was.
        found: &'static str,
    },
    /// A pending snapshot repeats an id.
    ///
    /// [Gotcha 3](crate#gotchas): the reference answers one of the duplicates and removes every
    /// entry with that id (measured: `[d, d, e]` answers `d` and leaves one entry), recording the
    /// first. Here the snapshot is refused instead, because a queue whose ids are not unique has
    /// no single request an answer names.
    QueueDuplicateId {
        /// The id that repeats.
        id: String,
        /// The position of the repeat, counted from zero.
        position: usize,
    },
    /// A field of a snapshot entry was present but not text.
    FieldNotText {
        /// The field's name.
        field: &'static str,
        /// The entry's position in the snapshot, counted from zero.
        position: usize,
        /// What the field held.
        found: &'static str,
    },
    /// A request's expiry text is not one this crate can read.
    ///
    /// This is [gotcha 5](crate#gotchas) at the seam: the crate reads no date format and no clock,
    /// so a caller that stores an instant as text converts it itself and supplies an
    /// [`Instant`]. Only the policy's never-expires text and an absent field are
    /// read here.
    ExpiryUnparsed {
        /// The text that was found.
        text: String,
    },
    /// An answered snapshot was not a list.
    AnsweredNotList {
        /// What the snapshot held instead of a list.
        found: &'static str,
    },
    /// An answered snapshot held an entry that is not an object.
    AnsweredEntryNotObject {
        /// The entry's position in the snapshot, counted from zero.
        position: usize,
        /// What the entry was.
        found: &'static str,
    },
    /// A relayed snapshot was not a list.
    RelayedNotList {
        /// What the snapshot held instead of a list.
        found: &'static str,
    },
    /// A relayed snapshot held an entry that is not an object.
    RelayedEntryNotObject {
        /// The entry's position in the snapshot, counted from zero.
        position: usize,
        /// What the entry was.
        found: &'static str,
    },
    /// A frame was not an object, so it is neither a request, a withdrawal nor an error.
    FrameNotObject {
        /// What arrived instead of an object.
        found: &'static str,
    },
    /// A frame's `request` value was not an object.
    RequestNotObject {
        /// What arrived instead of an object.
        found: &'static str,
    },
    /// A frame's `withdrawn` value was not an object.
    WithdrawnNotObject {
        /// What arrived instead of an object.
        found: &'static str,
    },
    /// A frame's nested field was present but not an object.
    FrameFieldNotObject {
        /// The field's name.
        field: &'static str,
        /// What the field held.
        found: &'static str,
    },
    /// A frame's nested field was present but not text.
    FrameFieldNotText {
        /// The field's name.
        field: &'static str,
        /// What the field held.
        found: &'static str,
    },
    /// A withdrawal's id was present but was not text.
    WithdrawnIdNotText {
        /// What arrived instead of text.
        found: &'static str,
    },
    /// A relay pass was told that more frames were written than the plan holds.
    WrittenBeyondPlan {
        /// How many frames the caller reported writing.
        written: usize,
        /// How many frames the plan holds.
        planned: usize,
    },
    /// The send log is not ordered oldest first.
    ///
    /// The reference's log is append-only, so its first surviving entry is the oldest; a supplied
    /// log that is not ordered would silently change which entry the retry wait is computed from.
    SendLogUnordered {
        /// The position of the first entry that is earlier than its predecessor.
        position: usize,
    },
    /// An instant did not fit the representable range.
    InstantOutOfRange,
}

impl Refusal {
    /// The stable reason code for this refusal.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::ActorUnverified { .. } => "actor_unverified",
            Self::ActorAnonymous => "actor_anonymous",
            Self::ClientUnnamed => "client_unnamed",
            Self::ClientNotAnswerClient { .. } => "client_not_answer_client",
            Self::ClientNotSendClient { .. } => "client_not_send_client",
            Self::ClaimsNotObject { .. } => "claims_not_object",
            Self::ClaimNotText { .. } => "claim_not_text",
            Self::ClientIdBlank { .. } => "client_id_blank",
            Self::SendLimitZero => "send_limit_zero",
            Self::QueueCapZero => "queue_cap_zero",
            Self::MaxTextZero => "max_text_zero",
            Self::RelayedCapZero => "relayed_cap_zero",
            Self::NoRoomConfigured => "no_room_configured",
            Self::RoomNotAllowlisted { .. } => "room_not_allowlisted",
            Self::RequestIdMissing => "request_id_missing",
            Self::RequestIdNotText { .. } => "request_id_not_text",
            Self::RequestIdPending { .. } => "request_id_pending",
            Self::RequestIdAnswered { .. } => "request_id_answered",
            Self::NoPendingRequest { .. } => "no_pending_request",
            Self::RequestExpired { .. } => "request_expired",
            Self::AnswerEmpty => "answer_empty",
            Self::AnswerNotText { .. } => "answer_not_text",
            Self::TextRequired => "text_required",
            Self::TextTooLong { .. } => "text_too_long",
            Self::RateLimited { .. } => "rate_limited",
            Self::QueueNotList { .. } => "queue_not_list",
            Self::QueueEntryNotObject { .. } => "queue_entry_not_object",
            Self::QueueDuplicateId { .. } => "queue_duplicate_id",
            Self::FieldNotText { .. } => "field_not_text",
            Self::ExpiryUnparsed { .. } => "expiry_unparsed",
            Self::AnsweredNotList { .. } => "answered_not_list",
            Self::AnsweredEntryNotObject { .. } => "answered_entry_not_object",
            Self::RelayedNotList { .. } => "relayed_not_list",
            Self::RelayedEntryNotObject { .. } => "relayed_entry_not_object",
            Self::FrameNotObject { .. } => "frame_not_object",
            Self::RequestNotObject { .. } => "request_not_object",
            Self::WithdrawnNotObject { .. } => "withdrawn_not_object",
            Self::FrameFieldNotObject { .. } => "frame_field_not_object",
            Self::FrameFieldNotText { .. } => "frame_field_not_text",
            Self::WithdrawnIdNotText { .. } => "withdrawn_id_not_text",
            Self::WrittenBeyondPlan { .. } => "written_beyond_plan",
            Self::SendLogUnordered { .. } => "send_log_unordered",
            Self::InstantOutOfRange => "instant_out_of_range",
        }
    }
}

/// How a caller that named no client reads in a message.
fn named(client: &str) -> &str {
    if client.is_empty() {
        "an unnamed client"
    } else {
        client
    }
}

impl fmt::Display for Refusal {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ActorUnverified { client } => write!(
                formatter,
                "the caller claims {}, but nothing verified it; an unverified caller may list, never \
                 answer or send",
                named(client)
            ),
            Self::ActorAnonymous => formatter.write_str(
                "no caller is attached to this operation; a caller with no identity may list, never \
                 answer or send",
            ),
            Self::ClientUnnamed => formatter.write_str(
                "the verified token names no client; answering and sending are accepted only from a \
                 named client the policy allows",
            ),
            Self::ClientNotAnswerClient { client, allowed } => write!(
                formatter,
                "answers are accepted only from a verified client in {allowed}; this caller is \
                 {client}. A machine client can list, never answer."
            ),
            Self::ClientNotSendClient { client, allowed } => write!(
                formatter,
                "sending is accepted only from a verified client in {allowed}; this caller is \
                 {client}."
            ),
            Self::ClaimsNotObject { found } => {
                write!(formatter, "claims are {found}, not an object")
            }
            Self::ClaimNotText { field, found } => {
                write!(formatter, "claim {field} is {found}, not text")
            }
            Self::ClientIdBlank { field } => write!(
                formatter,
                "{field} names a blank client; the blank client is never allowlisted"
            ),
            Self::SendLimitZero => formatter.write_str(
                "the send limit is zero; a policy that can never send is refused",
            ),
            Self::QueueCapZero => {
                formatter.write_str("the queue cap is zero; a queue that can hold nothing is refused")
            }
            Self::MaxTextZero => formatter.write_str(
                "the maximum text length is zero; a policy that can send nothing is refused",
            ),
            Self::RelayedCapZero => formatter.write_str(
                "the relayed cap is zero; a relay that can record nothing is refused",
            ),
            Self::NoRoomConfigured => formatter.write_str("no room is configured for this bridge"),
            Self::RoomNotAllowlisted { room, allowed } => write!(
                formatter,
                "room {room} is not allowlisted. This bridge speaks only in {allowed}; it does not \
                 join rooms it was not given."
            ),
            Self::RequestIdMissing => formatter.write_str(
                "a request needs a non-empty id; an id-less request cannot be queued or answered",
            ),
            Self::RequestIdNotText { found } => {
                write!(formatter, "a request id is {found}, not text")
            }
            Self::RequestIdPending { id } => {
                write!(formatter, "a request with id '{id}' is already pending")
            }
            Self::RequestIdAnswered { id } => {
                write!(formatter, "a request with id '{id}' has already been answered")
            }
            Self::NoPendingRequest { id } => {
                write!(formatter, "no pending request with id '{id}'")
            }
            Self::RequestExpired { id, expires } => {
                write!(formatter, "request '{id}' expired at {expires}")
            }
            Self::AnswerEmpty => formatter.write_str("an answer must be non-empty"),
            Self::AnswerNotText { found } => {
                write!(formatter, "an answered record holds {found} as its answer, not text")
            }
            Self::TextRequired => formatter.write_str("text is required"),
            Self::TextTooLong { limit, found } => write!(
                formatter,
                "text is too long for one message ({limit} characters); got {found}"
            ),
            Self::RateLimited { limit, retry_after } => write!(
                formatter,
                "rate limit: at most {limit} messages a minute; try again in {retry_after}s"
            ),
            Self::QueueNotList { found } => {
                write!(formatter, "the pending queue is {found}, not a list")
            }
            Self::QueueEntryNotObject { position, found } => {
                write!(formatter, "pending entry {position} is {found}, not an object")
            }
            Self::QueueDuplicateId { id, position } => write!(
                formatter,
                "pending entry {position} repeats the id '{id}'; pending ids are unique"
            ),
            Self::FieldNotText {
                field,
                position,
                found,
            } => write!(
                formatter,
                "{field} of entry {position} is {found}, not text"
            ),
            Self::ExpiryUnparsed { text } => write!(
                formatter,
                "expiry '{text}' is not an instant this crate reads; a caller supplies the instant"
            ),
            Self::AnsweredNotList { found } => {
                write!(formatter, "the answered list is {found}, not a list")
            }
            Self::AnsweredEntryNotObject { position, found } => write!(
                formatter,
                "answered entry {position} is {found}, not an object"
            ),
            Self::RelayedNotList { found } => {
                write!(formatter, "the relayed list is {found}, not a list")
            }
            Self::RelayedEntryNotObject { position, found } => write!(
                formatter,
                "relayed entry {position} is {found}, not an object"
            ),
            Self::FrameNotObject { found } => {
                write!(formatter, "a frame is {found}, not an object")
            }
            Self::RequestNotObject { found } => {
                write!(formatter, "a frame's request is {found}, not an object")
            }
            Self::WithdrawnNotObject { found } => {
                write!(formatter, "a frame's withdrawn value is {found}, not an object")
            }
            Self::FrameFieldNotObject { field, found } => {
                write!(formatter, "a frame's {field} is {found}, not an object")
            }
            Self::FrameFieldNotText { field, found } => {
                write!(formatter, "a frame's {field} is {found}, not text")
            }
            Self::WithdrawnIdNotText { found } => {
                write!(formatter, "a withdrawal's id is {found}, not text")
            }
            Self::WrittenBeyondPlan { written, planned } => write!(
                formatter,
                "{written} frames were reported written but the plan holds {planned}"
            ),
            Self::SendLogUnordered { position } => write!(
                formatter,
                "send log entry {position} is earlier than the entry before it"
            ),
            Self::InstantOutOfRange => {
                formatter.write_str("the instant does not fit the representable range")
            }
        }
    }
}

impl std::error::Error for Refusal {}
