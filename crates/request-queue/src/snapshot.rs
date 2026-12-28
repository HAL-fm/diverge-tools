//! Decoding the stored snapshot, and refusing what cannot be read.
//!
//! The reference's `_load` (`server.py`, lines 180-185, and `relay.py::load`, lines 45-49) returns
//! its default for any `OSError` or `ValueError`, so a queue file that is not JSON reads as an empty
//! queue and is overwritten by the next save; a queue that is a JSON object reports a count of one;
//! and a queue holding a string entry raises `AttributeError` when it is answered (all measured).
//! This crate decodes a [`Value`] the caller's reader produced and refuses the shapes it cannot read,
//! so a corrupt file is a decision the caller can log instead of a silent empty queue.

use crate::policy::Policy;
use crate::refusal::Refusal;
use crate::request::{Expiry, Request, RequestId};
use crate::state::{Answered, Relayed, State};
use crate::value::Value;

impl State {
    /// A state decoded from stored snapshots.
    ///
    /// `pending`, `answered` and `relayed` are the three lists as the caller's reader produced them,
    /// or `None` when the store held no value at all - a missing file reads as an empty list, which
    /// is the one part of `_load`'s behaviour this crate keeps, because an absent file is not a
    /// corrupt one. The send log is not stored by the reference and is supplied through
    /// [`State::from_parts`].
    ///
    /// Refused: a list that is not a list, an entry that is not an object, an id that is absent,
    /// empty or not text, a repeated pending id, a field that is not text, and expiry text the crate
    /// does not read. See [`Refusal`] for the codes.
    pub fn from_snapshot(
        pending: Option<&Value>,
        answered: Option<&Value>,
        relayed: Option<&Value>,
        policy: &Policy,
    ) -> Result<Self, Refusal> {
        Self::from_parts(
            decode_pending(pending, policy)?,
            decode_answered(answered, policy)?,
            decode_relayed(relayed)?,
            Vec::new(),
        )
    }
}

/// The pending list.
fn decode_pending(value: Option<&Value>, policy: &Policy) -> Result<Vec<Request>, Refusal> {
    let Some(value) = value else {
        return Ok(Vec::new());
    };
    let Some(entries) = value.as_array() else {
        return Err(Refusal::QueueNotList {
            found: value.kind(),
        });
    };
    let mut requests = Vec::with_capacity(entries.len());
    for (position, entry) in entries.iter().enumerate() {
        if !is_object(entry) {
            return Err(Refusal::QueueEntryNotObject {
                position,
                found: entry.kind(),
            });
        }
        requests.push(decode_request(entry, position, policy)?);
    }
    Ok(requests)
}

/// One request, from an object that has already been checked to be one.
fn decode_request(object: &Value, position: usize, policy: &Policy) -> Result<Request, Refusal> {
    let id = decode_id(object)?;
    let from = optional_text(object, "from", position)?.unwrap_or_default();
    let asked = optional_text(object, "asked", position)?.unwrap_or_default();
    let expires = decode_expiry(object, position, policy)?;
    Ok(Request::new(id, from, asked, expires))
}

/// The answered list.
fn decode_answered(value: Option<&Value>, policy: &Policy) -> Result<Vec<Answered>, Refusal> {
    let Some(value) = value else {
        return Ok(Vec::new());
    };
    let Some(entries) = value.as_array() else {
        return Err(Refusal::AnsweredNotList {
            found: value.kind(),
        });
    };
    let mut records = Vec::with_capacity(entries.len());
    for (position, entry) in entries.iter().enumerate() {
        if !is_object(entry) {
            return Err(Refusal::AnsweredEntryNotObject {
                position,
                found: entry.kind(),
            });
        }
        let id = decode_id(entry)?;
        let answer = match entry.get("answer") {
            None | Some(Value::Null) => return Err(Refusal::AnswerEmpty),
            Some(Value::Text(text)) if text.is_empty() => return Err(Refusal::AnswerEmpty),
            Some(Value::Text(text)) => text.clone(),
            Some(other) => {
                return Err(Refusal::AnswerNotText {
                    found: other.kind(),
                });
            }
        };
        let request = match entry.get("request") {
            Some(request) if is_object(request) => decode_request(request, position, policy)?,
            Some(other) => {
                return Err(Refusal::FieldNotText {
                    field: "request",
                    position,
                    found: other.kind(),
                });
            }
            None => {
                return Err(Refusal::FieldNotText {
                    field: "request",
                    position,
                    found: "absent",
                });
            }
        };
        records.push(Answered::new(
            id,
            answer,
            request,
            optional_text(entry, "answered_by", position)?.unwrap_or_default(),
            optional_text(entry, "answered_as", position)?.unwrap_or_default(),
        ));
    }
    Ok(records)
}

/// The relayed list.
fn decode_relayed(value: Option<&Value>) -> Result<Vec<Relayed>, Refusal> {
    let Some(value) = value else {
        return Ok(Vec::new());
    };
    let Some(entries) = value.as_array() else {
        return Err(Refusal::RelayedNotList {
            found: value.kind(),
        });
    };
    let mut records = Vec::with_capacity(entries.len());
    for (position, entry) in entries.iter().enumerate() {
        if !is_object(entry) {
            return Err(Refusal::RelayedEntryNotObject {
                position,
                found: entry.kind(),
            });
        }
        records.push(Relayed::new(
            decode_id(entry)?,
            optional_text(entry, "answered_by", position)?.unwrap_or_default(),
            optional_text(entry, "answered_as", position)?.unwrap_or_default(),
        ));
    }
    Ok(records)
}

/// Whether a value is an object.
fn is_object(value: &Value) -> bool {
    matches!(value, Value::Object(_))
}

/// A required id: present, text and non-empty.
fn decode_id(object: &Value) -> Result<RequestId, Refusal> {
    match object.get("id") {
        None | Some(Value::Null) => Err(Refusal::RequestIdMissing),
        Some(Value::Text(text)) => RequestId::new(text),
        Some(other) => Err(Refusal::RequestIdNotText {
            found: other.kind(),
        }),
    }
}

/// An optional text field: absent or null reads as absent.
fn optional_text(
    object: &Value,
    field: &'static str,
    position: usize,
) -> Result<Option<String>, Refusal> {
    match object.get(field) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Text(text)) => Ok(Some(text.clone())),
        Some(other) => Err(Refusal::FieldNotText {
            field,
            position,
            found: other.kind(),
        }),
    }
}

/// A request's expiry: absent, null or the policy's placeholder text means it never expires.
fn decode_expiry(object: &Value, position: usize, policy: &Policy) -> Result<Expiry, Refusal> {
    match object.get("expires") {
        None | Some(Value::Null) => Ok(Expiry::Never),
        Some(Value::Text(text)) if text == policy.never_expires() => Ok(Expiry::Never),
        Some(Value::Text(text)) => Err(Refusal::ExpiryUnparsed { text: text.clone() }),
        Some(other) => Err(Refusal::FieldNotText {
            field: "expires",
            position,
            found: other.kind(),
        }),
    }
}
