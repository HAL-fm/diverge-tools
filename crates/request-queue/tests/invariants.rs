//! The invariants every caller may rely on: inputs are not mutated, a refusal changes nothing, and
//! the same values always give the same answer.
//!
//! Gotcha 10: the crate is a pure state transition, so concurrency - the read, the operation and the
//! write - is the caller's. These tests pin the property that makes that possible: one call has no
//! effect a caller cannot see in its result, and repeating it from the same values repeats it
//! exactly.

mod support;

use request_queue::{
    Answered, Expiry, Instant, Request, SendRequest, State, answer, enqueue, forward, listing,
    send, withdraw,
};
use support::{at, human, id, machine, pending, policy, policy_with_cap};

/// The same state, actor, policy and instant give the same transition, twice.
#[test]
fn the_same_operation_twice_gives_the_same_result() {
    let state = pending(&["r1", "r2"]);
    let answerer = human().answerer(&policy()).expect("a human client");
    let first = answer(&state, &answerer, &id("r1"), "yes", at(1_000)).expect("answered");
    let second = answer(&state, &answerer, &id("r1"), "yes", at(1_000)).expect("answered");
    assert_eq!(first, second);

    let speaker = human().speaker(&policy()).expect("a human client");
    let first = send(
        &state,
        &speaker,
        &policy(),
        SendRequest::new(None, "hi"),
        at(1_000),
    )
    .expect("planned");
    let second = send(
        &state,
        &speaker,
        &policy(),
        SendRequest::new(None, "hi"),
        at(1_000),
    )
    .expect("planned");
    assert_eq!(first, second);

    let first = forward(&state, &policy());
    let second = forward(&state, &policy());
    assert_eq!(first, second);
}

/// No operation writes through the state it was given.
#[test]
fn operations_do_not_mutate_their_inputs() {
    let state = pending(&["r1", "r2"]);
    let before = state.clone();
    let answerer = human().answerer(&policy()).expect("a human client");
    let speaker = human().speaker(&policy()).expect("a human client");
    let _ = answer(&state, &answerer, &id("r1"), "yes", at(1_000));
    let _ = send(
        &state,
        &speaker,
        &policy(),
        SendRequest::new(None, "hi"),
        at(1_000),
    );
    let _ = enqueue(
        &state,
        &request_queue::RequestFrame::new(Some("new".to_owned()), Vec::new(), None),
        &policy_with_cap(200),
    );
    let _ = withdraw(&state, &id("r1"));
    let _ = forward(&state, &policy());
    let _ = listing(&state, at(1_000));
    assert_eq!(state, before);
}

/// A refusal has no next state, so the queue, its history and the send log are exactly as they were.
#[test]
fn a_refused_operation_leaves_the_state_unchanged() {
    let state = State::from_parts(
        vec![Request::new(
            id("live"),
            "asker",
            "now",
            Expiry::at(at(946_684_800)),
        )],
        vec![Answered::new(
            id("done"),
            "before",
            Request::new(id("done"), "asker", "?", Expiry::Never),
            "diverge:client:human",
            "operator",
        )],
        Vec::new(),
        vec![at(1_000), at(1_001), at(1_002)],
    )
    .expect("one of each");
    let before = state.clone();
    let answerer = human().answerer(&policy()).expect("a human client");
    let speaker = human().speaker(&policy()).expect("a human client");

    let refusals = [
        answer(&state, &answerer, &id("missing"), "x", at(1_577_836_800)),
        answer(&state, &answerer, &id("live"), "x", at(1_577_836_800)),
        answer(&state, &answerer, &id("live"), "", at(1_000)),
        send(
            &state,
            &speaker,
            &policy(),
            SendRequest::new(None, "   "),
            at(1_003),
        ),
        send(
            &state,
            &speaker,
            &policy(),
            SendRequest::new(Some("!elsewhere:example"), "hi"),
            at(1_003),
        ),
        enqueue(
            &state,
            &request_queue::RequestFrame::new(Some("done".to_owned()), Vec::new(), None),
            &policy_with_cap(200),
        ),
        withdraw(&state, &id("missing")),
    ];
    for refusal in refusals {
        assert!(refusal.is_err());
        assert_eq!(state, before);
    }
}

/// A caller that never verified its actor cannot answer or send, whatever it claims; the refusal
/// codes are stable and distinct.
#[test]
fn an_unverified_actor_is_refused_for_both_acts() {
    let policy = policy();
    let caller =
        request_queue::Caller::unverified(request_queue::Actor::new(support::HUMAN, "operator"));
    assert_eq!(
        caller.answerer(&policy).expect_err("unverified").code(),
        "actor_unverified"
    );
    assert_eq!(
        caller.speaker(&policy).expect_err("unverified").code(),
        "actor_unverified"
    );
    assert_eq!(listing(&pending(&["r1"]), at(0)).count(), 1);
}

/// An instant that cannot be normalised is refused rather than wrapped.
#[test]
fn an_instant_that_does_not_fit_is_refused() {
    assert_eq!(
        Instant::from_parts(i64::MAX, 1_500_000_000)
            .expect_err("the carry overflows")
            .code(),
        "instant_out_of_range"
    );
    assert_eq!(
        Instant::from_parts(10, 1_500_000_000)
            .expect("the carry fits")
            .secs(),
        11
    );
}

/// The verification gate runs before the client gate: an unverified machine client reports that its
/// identity was not verified, while a verified one reports that its client may not answer. Both are
/// refused, and the codes say which check did it. This is the fail-closed half of gotcha 1.
#[test]
fn the_verification_gate_runs_before_the_client_gate() {
    let policy = policy();
    let caller =
        request_queue::Caller::unverified(request_queue::Actor::new(support::MACHINE, "script"));
    assert_eq!(
        caller.answerer(&policy).expect_err("unverified").code(),
        "actor_unverified"
    );
    assert_eq!(
        machine().answerer(&policy).expect_err("not a human").code(),
        "client_not_answer_client"
    );
}
