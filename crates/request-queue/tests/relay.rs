//! The relay's inbound direction: a frame into the queue, and a withdrawal out of it.
//!
//! ported: `relay.py::reader` (lines 58-109).

mod support;

use request_queue::{
    Answered, Block, Frame, Outcome, Refusal, RequestFrame, RequestId, State, Value, enqueue,
    withdraw,
};
use support::{id, pending, policy_with_cap};

/// A request frame with an id and no content blocks.
fn frame(text: Option<&str>) -> RequestFrame {
    RequestFrame::new(text.map(str::to_owned), Vec::new(), None)
}

/// ported: `relay.py::reader`, lines 92-101. Measured: frames `a, b, a` leave `[a, b]`, because a
/// request whose id is already pending is not queued twice. Here the duplicate frame is refused, so
/// the caller can count it, and the queue still holds `[a, b]`.
#[test]
fn a_request_that_is_already_pending_is_refused() {
    let policy = policy_with_cap(200);
    let first = enqueue(&State::new(), &frame(Some("a")), &policy).expect("queued");
    let second = enqueue(first.state(), &frame(Some("b")), &policy).expect("queued");
    let refusal = enqueue(second.state(), &frame(Some("a")), &policy).expect_err("already pending");
    assert_eq!(refusal, Refusal::RequestIdPending { id: "a".to_owned() });
    let ids: Vec<&str> = second
        .state()
        .pending()
        .iter()
        .map(|request| request.id().as_str())
        .collect();
    assert_eq!(ids, vec!["a", "b"]);
}

/// gotcha 3: a request whose id has already been answered is refused, where the reference would
/// queue it again and then answer one request twice.
#[test]
fn a_request_that_has_already_been_answered_is_refused() {
    let state = State::from_parts(
        Vec::new(),
        vec![Answered::new(
            id("a"),
            "done",
            request_queue::Request::new(id("a"), "asker", "?", request_queue::Expiry::Never),
            "diverge:client:human",
            "operator",
        )],
        Vec::new(),
        Vec::new(),
    )
    .expect("one answered record");
    let refusal =
        enqueue(&state, &frame(Some("a")), &policy_with_cap(200)).expect_err("already answered");
    assert_eq!(refusal, Refusal::RequestIdAnswered { id: "a".to_owned() });
}

/// ported: `relay.py::reader`, lines 85-89. Measured: an image block and a block that is not an
/// object contribute nothing, and the text blocks are joined with one space, in order.
#[test]
fn asked_joins_only_text_blocks_with_one_space() {
    let value = Value::object(vec![(
        "request",
        Value::object(vec![
            ("id", Value::text("c")),
            (
                "request",
                Value::array(vec![
                    Value::object(vec![("type", Value::text("image"))]),
                    Value::text("string"),
                    Value::object(vec![
                        ("type", Value::text("text")),
                        ("text", Value::text("x")),
                    ]),
                    Value::object(vec![
                        ("type", Value::text("text")),
                        ("text", Value::text("y")),
                    ]),
                ]),
            ),
        ]),
    )]);
    let parsed = Frame::from_value(&value).expect("a request frame");
    let Frame::Request(request) = parsed else {
        panic!("expected a request frame");
    };
    assert_eq!(request.asked(), "x y");
}

/// ported: `relay.py::reader`, line 96. Measured: the sender is the identity's subject, and
/// `unknown` when the frame names none.
#[test]
fn from_is_the_subject_or_unknown() {
    let named = Value::object(vec![(
        "request",
        Value::object(vec![
            ("id", Value::text("c")),
            (
                "from",
                Value::object(vec![(
                    "identity",
                    Value::object(vec![("subject", Value::text("subject"))]),
                )]),
            ),
        ]),
    )]);
    let Frame::Request(request) = Frame::from_value(&named).expect("a request frame") else {
        panic!("expected a request frame");
    };
    let state = enqueue(&State::new(), &request, &policy_with_cap(200)).expect("queued");
    assert_eq!(
        state
            .state()
            .pending()
            .first()
            .map(|request| request.from()),
        Some("subject")
    );

    let unnamed = Value::object(vec![(
        "request",
        Value::object(vec![
            ("id", Value::text("c")),
            ("from", Value::object(vec![])),
        ]),
    )]);
    let Frame::Request(request) = Frame::from_value(&unnamed).expect("a request frame") else {
        panic!("expected a request frame");
    };
    let state = enqueue(&State::new(), &request, &policy_with_cap(200)).expect("queued");
    assert_eq!(
        state
            .state()
            .pending()
            .first()
            .map(|request| request.from()),
        Some("unknown")
    );
}

/// ported: `relay.py::reader`, line 100. Measured: 205 distinct ids leave `q5..q204`, the newest two
/// hundred. Here the cap is the policy's and the five dropped requests are returned, so the caller
/// can record them (gotcha 7).
#[test]
fn the_cap_keeps_the_newest_and_returns_what_it_dropped() {
    let policy = policy_with_cap(200);
    let mut state = State::new();
    let mut dropped = Vec::new();
    for index in 0..205 {
        let text = format!("q{index}");
        let turn = enqueue(&state, &frame(Some(&text)), &policy).expect("queued");
        if let Outcome::Queued { dropped: lost, .. } = turn.outcome() {
            dropped.extend(lost.iter().map(|request| request.id().as_str().to_owned()));
        }
        state = turn.into_state();
    }
    assert_eq!(state.pending().len(), 200);
    let ids: Vec<&str> = state
        .pending()
        .iter()
        .map(|request| request.id().as_str())
        .collect();
    assert_eq!(ids.first(), Some(&"q5"));
    assert_eq!(ids.last(), Some(&"q204"));
    assert_eq!(dropped, vec!["q0", "q1", "q2", "q3", "q4"]);
}

/// ported: `relay.py::reader`, lines 102-107. Measured: a withdrawn frame removes every pending
/// entry with that id. Here pending ids are unique, so it removes one and reports how many.
#[test]
fn a_withdrawal_removes_the_request() {
    let state = pending(&["a", "b"]);
    let turn = withdraw(&state, &id("a")).expect("withdrawn");
    assert_eq!(
        turn.outcome(),
        &Outcome::Withdrawn {
            id: id("a"),
            removed: 1
        }
    );
    let ids: Vec<&str> = turn
        .state()
        .pending()
        .iter()
        .map(|request| request.id().as_str())
        .collect();
    assert_eq!(ids, vec!["b"]);
    let refusal = withdraw(turn.state(), &id("a")).expect_err("nothing pending");
    assert_eq!(refusal.code(), "no_pending_request");
}

/// gotcha 3. Measured: a request frame with no id queues as `null`, and a second one is then treated
/// as a duplicate of it. Here the id is required, so the frame is refused.
#[test]
fn a_request_frame_without_an_id_is_refused() {
    let refusal = enqueue(&State::new(), &frame(None), &policy_with_cap(200)).expect_err("no id");
    assert_eq!(refusal.code(), "request_id_missing");
    let refusal =
        enqueue(&State::new(), &frame(Some("")), &policy_with_cap(200)).expect_err("an empty id");
    assert_eq!(refusal.code(), "request_id_missing");
}

/// ported: `relay.py::reader`, lines 78-82. Measured: a frame that is not an object, a `request` that
/// is not an object, a `withdrawn` value that is not an object and an id that is not text all raise.
/// Here each is a typed refusal (gotcha 6).
#[test]
fn a_malformed_frame_is_refused_by_name() {
    let cases = [
        (Value::array(vec![]), "frame_not_object"),
        (
            Value::object(vec![("request", Value::text("x"))]),
            "request_not_object",
        ),
        (
            Value::object(vec![("withdrawn", Value::text("x"))]),
            "withdrawn_not_object",
        ),
        (
            Value::object(vec![(
                "withdrawn",
                Value::object(vec![("id", Value::number(5))]),
            )]),
            "withdrawn_id_not_text",
        ),
        (
            Value::object(vec![(
                "request",
                Value::object(vec![("id", Value::number(5))]),
            )]),
            "request_id_not_text",
        ),
        (
            Value::object(vec![(
                "request",
                Value::object(vec![("id", Value::text("a")), ("from", Value::text("x"))]),
            )]),
            "frame_field_not_object",
        ),
    ];
    for (value, code) in cases {
        let refusal = Frame::from_value(&value).expect_err("a malformed frame");
        assert_eq!(refusal.code(), code, "{value:?}");
    }
}

/// gotcha 3: a withdrawal that names no id cannot be turned into a `RequestId`, and the reference's
/// behaviour - removing every entry whose id is null - is unreachable because no pending id is null.
#[test]
fn a_withdrawal_without_an_id_names_nothing() {
    let value = Value::object(vec![("withdrawn", Value::object(vec![]))]);
    let Frame::Withdrawn { id } = Frame::from_value(&value).expect("a withdrawal") else {
        panic!("expected a withdrawal");
    };
    assert_eq!(id, None);
    assert_eq!(
        RequestId::new("").expect_err("no id").code(),
        "request_id_missing"
    );
}

/// ported: `relay.py::reader`, lines 108-109. An error frame is logged and changes nothing.
#[test]
fn an_error_frame_changes_nothing() {
    let value = Value::object(vec![("error", Value::text("listen failed"))]);
    assert_eq!(Frame::from_value(&value), Ok(Frame::Error));
    let value = Value::object(vec![("something", Value::Null)]);
    assert_eq!(Frame::from_value(&value), Ok(Frame::Other));
}

/// ported: `relay.py::reader`, line 86: `block.get("text", "")` inside a join. A text block with no
/// `text` field contributes the empty string, so the join keeps its separating space. A text block
/// whose `text` is present and not text would raise inside that join; it is refused here (gotcha 6).
#[test]
fn a_text_block_without_text_contributes_an_empty_string() {
    let value = Value::object(vec![(
        "request",
        Value::object(vec![
            ("id", Value::text("c")),
            (
                "request",
                Value::array(vec![
                    Value::object(vec![
                        ("type", Value::text("text")),
                        ("text", Value::text("x")),
                    ]),
                    Value::object(vec![("type", Value::text("text"))]),
                ]),
            ),
        ]),
    )]);
    let Frame::Request(request) = Frame::from_value(&value).expect("a request frame") else {
        panic!("expected a request frame");
    };
    assert_eq!(request.asked(), "x ");

    let value = Value::object(vec![(
        "request",
        Value::object(vec![(
            "request",
            Value::array(vec![Value::object(vec![
                ("type", Value::text("text")),
                ("text", Value::number(7)),
            ])]),
        )]),
    )]);
    let refusal = Frame::from_value(&value).expect_err("a non-text block");
    assert_eq!(refusal.code(), "frame_field_not_text");
}

/// The block list is joined in order and an empty frame asks nothing, which is the reference's empty
/// string.
#[test]
fn blocks_are_joined_in_order() {
    let request = RequestFrame::new(
        Some("c".to_owned()),
        vec![Block::text("one"), Block::other(), Block::text("two")],
        None,
    );
    assert_eq!(request.asked(), "one two");
    assert_eq!(frame(Some("c")).asked(), "");
}
