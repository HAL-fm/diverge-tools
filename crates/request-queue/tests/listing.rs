//! What is waiting, what is spent, and what a corrupt snapshot does.
//!
//! ported: `server.py::call_tool`, lines 678-679 (listing has no gate); ported:
//! `server.py::_load`, lines 180-185 (a corrupt queue reads as its default); ported:
//! `relay.py::load`, lines 45-49.

mod support;

use request_queue::{Expiry, Instant, Policy, Refusal, Request, State, Value, listing};
use support::{at, id, pending, policy};

/// ported: `server.py::call_tool`, lines 678-679. Measured: a machine client and no actor at all both
/// list the queue; neither is checked.
#[test]
fn listing_is_open_to_anyone() {
    let state = pending(&["r1", "r2"]);
    let listing = listing(&state, at(0));
    assert_eq!(listing.count(), 2);
    assert_eq!(listing.stored(), 2);
    let ids: Vec<&str> = listing
        .pending()
        .iter()
        .map(|request| request.id().as_str())
        .collect();
    assert_eq!(ids, vec!["r1", "r2"]);
    assert!(listing.expired().is_empty());
}

/// total order: pending requests are listed oldest first, and insertion order is the meaning, so it
/// is never sorted.
#[test]
fn listing_keeps_insertion_order() {
    let state = pending(&["z", "a", "m"]);
    let ids: Vec<&str> = listing(&state, at(0))
        .pending()
        .iter()
        .map(|request| request.id().as_str())
        .collect();
    assert_eq!(ids, vec!["z", "a", "m"]);
}

/// gotcha 5. Measured: a request dated 2000-01-01 is listed and answerable, because the reference
/// never reads `expires`. Here it is left out of the live list and reported separately.
#[test]
fn an_expired_request_is_left_out_of_the_live_list() {
    let expired = Request::new(id("old"), "asker", "too late", Expiry::at(at(946_684_800)));
    let live = Request::new(id("live"), "asker", "now", Expiry::Never);
    let state = State::from_parts(vec![live, expired], Vec::new(), Vec::new(), Vec::new())
        .expect("distinct ids");
    let listing = listing(&state, at(1_577_836_800));
    assert_eq!(listing.count(), 1);
    assert_eq!(listing.stored(), 2);
    let live: Vec<&str> = listing
        .pending()
        .iter()
        .map(|request| request.id().as_str())
        .collect();
    assert_eq!(live, vec!["live"]);
    let spent: Vec<&str> = listing
        .expired()
        .iter()
        .map(|request| request.id().as_str())
        .collect();
    assert_eq!(spent, vec!["old"]);
}

/// gotcha 5: the expiry is the first instant the request is no longer offered, so an instant exactly
/// at it is spent and one nanosecond earlier is live.
#[test]
fn an_instant_exactly_at_the_expiry_is_spent() {
    let request = Request::new(
        id("r1"),
        "asker",
        "now",
        Expiry::at(Instant::from_parts(1_000, 500).expect("in range")),
    );
    assert!(!request.is_spent(Instant::from_parts(1_000, 499).expect("in range")));
    assert!(request.is_spent(Instant::from_parts(1_000, 500).expect("in range")));
}

/// gotcha 5: a request with no expiry never expires, however far the instant is.
#[test]
fn a_request_with_no_expiry_never_expires() {
    let state = pending(&["r1"]);
    assert_eq!(listing(&state, at(i64::MAX)).count(), 1);
}

/// gotcha 5: the stored placeholder text means the request never expires, and it is policy, so a
/// deployment that spells it differently reads its own.
#[test]
fn the_placeholder_expiry_text_means_never() {
    let policy = policy();
    let snapshot = Value::array(vec![Value::object(vec![
        ("id", Value::text("r1")),
        ("expires", Value::text("when the asker gives up")),
    ])]);
    let state =
        State::from_snapshot(Some(&snapshot), None, None, &policy).expect("a placeholder expiry");
    assert!(state.pending().first().map(|request| request.expires()) == Some(Expiry::Never));

    let custom = Policy::from_spec(request_queue::PolicySpec {
        never_expires: "until the asker stops".to_owned(),
        ..request_queue::PolicySpec::default()
    })
    .expect("a valid policy");
    let state = State::from_snapshot(Some(&snapshot), None, None, &custom)
        .expect_err("the old spelling is not this policy's");
    assert_eq!(state.code(), "expiry_unparsed");
}

/// gotcha 5 at the seam: the crate reads no date format, so expiry text that is not the placeholder
/// is refused rather than guessed at. Measured: the reference stores and never reads the text.
#[test]
fn an_expiry_text_that_is_not_a_value_is_refused() {
    let snapshot = Value::array(vec![Value::object(vec![
        ("id", Value::text("old")),
        ("expires", Value::text("2000-01-01T00:00:00Z")),
    ])]);
    let refusal = State::from_snapshot(Some(&snapshot), None, None, &policy())
        .expect_err("no date parser here");
    assert_eq!(refusal.code(), "expiry_unparsed");
    assert!(refusal.to_string().contains("2000-01-01"));
}

/// gotcha 6. Measured: a pending file that is not JSON lists as empty and is then overwritten. Here
/// a snapshot that is not a list is refused; only an absent snapshot reads as empty, because a file
/// that is not there is not a corrupt one.
#[test]
fn a_snapshot_that_is_not_a_list_is_refused() {
    let policy = policy();
    let absent = State::from_snapshot(None, None, None, &policy).expect("nothing stored");
    assert!(absent.pending().is_empty());
    for value in [
        Value::object(vec![("not", Value::text("a list"))]),
        Value::text("not json"),
        Value::number(1),
    ] {
        let refusal =
            State::from_snapshot(Some(&value), None, None, &policy).expect_err("not a list");
        assert_eq!(refusal.code(), "queue_not_list", "{value:?}");
    }
}

/// gotcha 6. Measured: a queue holding a string entry raises `AttributeError` when it is answered.
/// Here the entry is refused when the snapshot is decoded, with its position.
#[test]
fn a_snapshot_entry_that_is_not_an_object_is_refused() {
    let snapshot = Value::array(vec![Value::text("string")]);
    let refusal =
        State::from_snapshot(Some(&snapshot), None, None, &policy()).expect_err("a string entry");
    assert_eq!(
        refusal,
        Refusal::QueueEntryNotObject {
            position: 0,
            found: "text"
        }
    );
}

/// gotcha 3. Measured: an id-less request queues as `null`, is answerable, and then blocks later
/// id-less requests as a duplicate. Here an entry without an id is refused at the snapshot.
#[test]
fn a_snapshot_entry_without_an_id_is_refused() {
    let snapshot = Value::array(vec![Value::object(vec![("asked", Value::text("no id"))])]);
    let refusal = State::from_snapshot(Some(&snapshot), None, None, &policy()).expect_err("no id");
    assert_eq!(refusal.code(), "request_id_missing");
}

/// gotcha 3. Measured: a pending id of `5` is not matched by the string `"5"`; the reference keeps
/// the number. Here a non-text id cannot be stored at all.
#[test]
fn a_snapshot_entry_with_a_numeric_id_is_refused() {
    let snapshot = Value::array(vec![Value::object(vec![("id", Value::number(5))])]);
    let refusal =
        State::from_snapshot(Some(&snapshot), None, None, &policy()).expect_err("a numeric id");
    assert_eq!(refusal.code(), "request_id_not_text");
    assert!(refusal.to_string().contains("number"));
}

/// gotcha 3. Measured: `[d, d, e]` answers `d`, records the first and leaves one entry. Here the
/// queue cannot hold the duplicate, so the snapshot is refused and the caller knows before answering.
#[test]
fn a_snapshot_that_repeats_a_pending_id_is_refused() {
    let snapshot = Value::array(vec![
        Value::object(vec![("id", Value::text("d"))]),
        Value::object(vec![("id", Value::text("d"))]),
        Value::object(vec![("id", Value::text("e"))]),
    ]);
    let refusal =
        State::from_snapshot(Some(&snapshot), None, None, &policy()).expect_err("a repeated id");
    assert_eq!(
        refusal,
        Refusal::QueueDuplicateId {
            id: "d".to_owned(),
            position: 1
        }
    );
}

/// ported: `relay.py::reader`, lines 94-99. A stored entry keeps its fields in order, and a field
/// that is not text is refused by name.
#[test]
fn a_stored_entry_keeps_its_fields() {
    let snapshot = Value::array(vec![Value::object(vec![
        ("id", Value::text("r1")),
        ("from", Value::text("subject")),
        ("asked", Value::text("x y")),
    ])]);
    let state =
        State::from_snapshot(Some(&snapshot), None, None, &policy()).expect("a well-formed entry");
    let request = state.pending().first().expect("one entry");
    assert_eq!(request.id().as_str(), "r1");
    assert_eq!(request.from(), "subject");
    assert_eq!(request.asked(), "x y");

    let snapshot = Value::array(vec![Value::object(vec![
        ("id", Value::text("r1")),
        ("asked", Value::number(7)),
    ])]);
    let refusal = State::from_snapshot(Some(&snapshot), None, None, &policy()).expect_err("x");
    assert_eq!(
        refusal,
        Refusal::FieldNotText {
            field: "asked",
            position: 0,
            found: "number"
        }
    );
}

/// gotcha 6. Measured: a corrupt answered file is overwritten by the next answer, losing the
/// earlier history. Here it is refused, so the caller cannot overwrite what it could not read.
#[test]
fn a_corrupt_answered_snapshot_is_refused() {
    let policy = policy();
    let refusal = State::from_snapshot(
        None,
        Some(&Value::object(vec![("not", Value::text("a list"))])),
        None,
        &policy,
    )
    .expect_err("not a list");
    assert_eq!(refusal.code(), "answered_not_list");

    let record = Value::array(vec![Value::object(vec![
        ("id", Value::text("r1")),
        ("answer", Value::object(vec![])),
    ])]);
    let refusal =
        State::from_snapshot(None, Some(&record), None, &policy).expect_err("an object answer");
    assert_eq!(refusal.code(), "answer_not_text");

    let record = Value::array(vec![Value::object(vec![("id", Value::text("r1"))])]);
    let refusal =
        State::from_snapshot(None, Some(&record), None, &policy).expect_err("a missing answer");
    assert_eq!(refusal.code(), "answer_empty");
}

/// gotcha 6: the relayed list is decoded the same way, and a shape it cannot read is refused.
#[test]
fn a_corrupt_relayed_snapshot_is_refused() {
    let policy = policy();
    let refusal = State::from_snapshot(None, None, Some(&Value::text("not a list")), &policy)
        .expect_err("not a list");
    assert_eq!(refusal.code(), "relayed_not_list");
    let refusal = State::from_snapshot(
        None,
        None,
        Some(&Value::array(vec![Value::number(1)])),
        &policy,
    )
    .expect_err("not an object");
    assert_eq!(refusal.code(), "relayed_entry_not_object");
}

/// gotcha 8: the send log is supplied as instants and must be ordered oldest first, because the
/// reference computes its retry wait from the first surviving entry.
#[test]
fn an_unordered_send_log_is_refused() {
    let refusal = State::from_parts(Vec::new(), Vec::new(), Vec::new(), vec![at(1_000), at(900)])
        .expect_err("out of order");
    assert_eq!(refusal, Refusal::SendLogUnordered { position: 1 });
    let state = State::from_parts(Vec::new(), Vec::new(), Vec::new(), vec![at(900), at(1_000)])
        .expect("ordered");
    assert_eq!(state.sends(), &[at(900), at(1_000)]);
}
