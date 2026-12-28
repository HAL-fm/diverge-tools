//! Answering: the gate, the match, the removal and the record.
//!
//! ported: `server.py::call_tool`, the `requests_answer` branch (lines 680-704).

mod support;

use request_queue::{Answered, Expiry, Outcome, Refusal, State, answer, listing};
use support::{at, human, human_as, id, machine, pending, policy};

/// ported: `server.py::call_tool`, lines 688-704. Measured: the result is
/// `{id, answered: true, remaining}`, the request leaves the queue and the answer is recorded.
#[test]
fn an_answer_removes_the_request_and_reports_what_remains() {
    let state = pending(&["r1", "r2"]);
    let answerer = human().answerer(&policy()).expect("a human client");
    let turn = answer(&state, &answerer, &id("r1"), "yes", at(1_000)).expect("answered");
    assert_eq!(
        turn.outcome(),
        &Outcome::Answered {
            id: id("r1"),
            remaining: 1
        }
    );
    let ids: Vec<&str> = turn
        .state()
        .pending()
        .iter()
        .map(|request| request.id().as_str())
        .collect();
    assert_eq!(ids, vec!["r2"]);
}

/// ported: `server.py::call_tool`, lines 696-702. Measured: the record holds exactly the id, the
/// answer, the request, `answered_by` (the client) and `answered_as` (the subject), appended.
#[test]
fn the_record_carries_the_request_the_client_and_the_subject() {
    let state = pending(&["r1"]);
    let answerer = human_as("operator")
        .answerer(&policy())
        .expect("a human client");
    let turn = answer(&state, &answerer, &id("r1"), "yes", at(1_000)).expect("answered");
    let record = turn.state().answered().first().expect("one record");
    assert_eq!(record.id().as_str(), "r1");
    assert_eq!(record.answer(), "yes");
    assert_eq!(record.answered_by(), "diverge:client:human");
    assert_eq!(record.answered_as(), "operator");
    assert_eq!(record.request().id().as_str(), "r1");
    assert_eq!(record.request().asked(), "what now?");
    assert_eq!(record.request().from(), "asker");
}

/// ported: `server.py::call_tool`, lines 690-693. Measured: a second answer for the same id raises
/// `no pending request with id 'r1'`. The text is kept exactly, including the single quotes.
#[test]
fn a_second_answer_for_the_same_id_is_refused() {
    let answerer = human().answerer(&policy()).expect("a human client");
    let turn =
        answer(&pending(&["r1"]), &answerer, &id("r1"), "once", at(1_000)).expect("answered");
    let refusal = answer(turn.state(), &answerer, &id("r1"), "twice", at(1_000))
        .expect_err("already answered");
    assert_eq!(refusal.code(), "no_pending_request");
    assert_eq!(refusal.to_string(), "no pending request with id 'r1'");
}

/// ported: `server.py::call_tool`, lines 681-687. Measured: a machine client with an unknown id gets
/// the client refusal, not `no pending request`, because the gate runs before the queue is read.
#[test]
fn the_client_gate_runs_before_the_request_is_matched() {
    let refusal = machine()
        .answerer(&policy())
        .expect_err("the gate runs first");
    assert_eq!(refusal.code(), "client_not_answer_client");
    assert!(!refusal.to_string().contains("no pending request"));
}

/// gotcha 3. Measured: `[d, d, e]` answers one `d`, removes both and records the first, leaving
/// `remaining: 1`. Here the duplicate cannot exist, so the state is refused when it is built.
#[test]
fn a_queue_that_repeats_an_id_cannot_be_built() {
    let duplicate = vec![request("d"), request("d"), request("e")];
    let refusal = State::from_parts(duplicate, Vec::new(), Vec::new(), Vec::new())
        .expect_err("a repeated id");
    assert_eq!(
        refusal,
        Refusal::QueueDuplicateId {
            id: "d".to_owned(),
            position: 1
        }
    );
}

/// gotcha 3. Measured: an answer with no id matches the pending entry that has no id and answers it
/// with `id: null`. Here an id is a `RequestId`, which is non-empty, so neither side can be absent.
#[test]
fn an_answer_without_an_id_cannot_be_expressed() {
    assert!(request_queue::RequestId::new("").is_err());
    let snapshot = request_queue::Value::array(vec![request_queue::Value::object(vec![(
        "asked",
        request_queue::Value::text("no id"),
    )])]);
    let refusal = State::from_snapshot(Some(&snapshot), None, None, &policy()).expect_err("no id");
    assert_eq!(refusal.code(), "request_id_missing");
}

/// gotcha 3. Measured: a pending id of `5` is not matched by the string `"5"`. Text ids are matched
/// as text and only as text, so `"5"` matches exactly and `" 5"` matches nothing.
#[test]
fn an_id_is_matched_as_text_and_only_as_text() {
    let state = pending(&["5"]);
    let answerer = human().answerer(&policy()).expect("a human client");
    assert_eq!(
        answer(&state, &answerer, &id(" 5"), "no", at(1_000))
            .expect_err("a leading space is another id")
            .code(),
        "no_pending_request"
    );
    let turn = answer(&state, &answerer, &id("5"), "yes", at(1_000)).expect("the id matches");
    assert_eq!(turn.state().pending().len(), 0);
}

/// gotcha 4. Measured: a missing answer is recorded as `""`. Here it is refused, and whitespace is
/// an answer that is recorded exactly as given.
#[test]
fn an_empty_answer_is_refused_and_whitespace_is_kept() {
    let answerer = human().answerer(&policy()).expect("a human client");
    let refusal = answer(&pending(&["r1"]), &answerer, &id("r1"), "", at(1_000))
        .expect_err("an empty answer");
    assert_eq!(refusal.code(), "answer_empty");
    let turn = answer(&pending(&["r1"]), &answerer, &id("r1"), " ", at(1_000))
        .expect("whitespace is an answer");
    assert_eq!(
        turn.state()
            .answered()
            .first()
            .map(|record| record.answer()),
        Some(" ")
    );
}

/// gotcha 5. Measured: a request dated 2000-01-01 is answerable. Here it is refused, and the refusal
/// names the instant it expired at.
#[test]
fn an_expired_request_is_refused() {
    let state = State::from_parts(
        vec![request_queue::Request::new(
            id("old"),
            "asker",
            "too late",
            Expiry::at(at(946_684_800)),
        )],
        Vec::new(),
        Vec::new(),
        Vec::new(),
    )
    .expect("one request");
    let answerer = human().answerer(&policy()).expect("a human client");
    let refusal =
        answer(&state, &answerer, &id("old"), "late", at(1_577_836_800)).expect_err("expired");
    assert_eq!(
        refusal,
        Refusal::RequestExpired {
            id: "old".to_owned(),
            expires: at(946_684_800)
        }
    );
    assert!(listing(&state, at(1_577_836_800)).pending().is_empty());
}

/// total order: answering the middle of three keeps the other two in their order, and the answer is
/// appended after any history already recorded.
#[test]
fn answering_the_middle_keeps_the_rest_in_order() {
    let earlier = Answered::new(
        id("done"),
        "before",
        request("done"),
        "diverge:client:console",
        "someone",
    );
    let state = State::from_parts(
        vec![request("a"), request("b"), request("c")],
        vec![earlier],
        Vec::new(),
        Vec::new(),
    )
    .expect("distinct ids");
    let answerer = human().answerer(&policy()).expect("a human client");
    let turn = answer(&state, &answerer, &id("b"), "middle", at(1_000)).expect("answered");
    let ids: Vec<&str> = turn
        .state()
        .pending()
        .iter()
        .map(|pending| pending.id().as_str())
        .collect();
    assert_eq!(ids, vec!["a", "c"]);
    let recorded: Vec<&str> = turn
        .state()
        .answered()
        .iter()
        .map(|record| record.id().as_str())
        .collect();
    assert_eq!(recorded, vec!["done", "b"]);
}

/// A request with no expiry, for tests that only care about ids.
fn request(text: &str) -> request_queue::Request {
    request_queue::Request::new(id(text), "asker", "what now?", Expiry::Never)
}
