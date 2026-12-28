//! The relay's outbound direction: which answers are forwarded, and what is recorded.
//!
//! ported: `relay.py::writer` (lines 112-140).

mod support;

use request_queue::{Answered, Expiry, PolicySpec, Relayed, Request, State, forward};
use support::{id, policy};

/// An answered record for `text`, answered by the human client as `operator`.
fn answered(text: &str) -> Answered {
    Answered::new(
        id(text),
        format!("answer for {text}"),
        Request::new(id(text), "asker", "what now?", Expiry::Never),
        "diverge:client:human",
        "operator",
    )
}

/// A state holding the answered records in the order given.
fn history(texts: &[&str]) -> State {
    State::from_parts(
        Vec::new(),
        texts.iter().map(|text| answered(text)).collect(),
        Vec::new(),
        Vec::new(),
    )
    .expect("distinct answered ids")
}

/// ported: `relay.py::writer`, lines 116-124. Measured: answers whose id is not already relayed are
/// forwarded in the order they were recorded.
#[test]
fn answers_are_forwarded_in_order() {
    let state = history(&["a", "b"]);
    let plan = forward(&state, &policy());
    let ids: Vec<&str> = plan
        .frames()
        .iter()
        .map(|frame| frame.id().as_str())
        .collect();
    assert_eq!(ids, vec!["a", "b"]);
    assert_eq!(
        plan.frames().first().map(|frame| frame.text()),
        Some("answer for a")
    );
}

/// ported: `relay.py::writer`, lines 128-132. Measured: the record keeps exactly the id,
/// `answered_by` and `answered_as`, not the body.
#[test]
fn a_relayed_record_keeps_the_id_the_client_and_the_subject() {
    let plan = forward(&history(&["a"]), &policy());
    assert_eq!(
        plan.records(),
        &[Relayed::new(id("a"), "diverge:client:human", "operator")]
    );
    assert_eq!(
        plan.records()
            .first()
            .map(|record| (record.answered_by(), record.answered_as())),
        Some(("diverge:client:human", "operator"))
    );
}

/// ported: `relay.py::writer`, lines 117-119. Measured: an answer whose id is already in the relayed
/// list is not forwarded again, whatever it holds. That is gotcha 9, kept and pinned.
#[test]
fn an_answer_that_is_already_relayed_is_not_forwarded() {
    let state = history(&["a"]);
    let first = forward(&state, &policy());
    let committed = first.commit(&state, 1).expect("one frame written");
    assert_eq!(committed.relayed().len(), 1);
    let second = forward(&committed, &policy());
    assert!(second.is_empty());
    assert_eq!(second.frames(), &[]);
}

/// ported: `relay.py::writer`, lines 125-137. Measured: a write that raises breaks out before the
/// record is appended, so the answer is retried on the next pass. Here the caller reports how many
/// frames it wrote and only those are recorded.
#[test]
fn a_write_that_fails_leaves_the_answer_to_be_retried() {
    let state = history(&["a", "b"]);
    let plan = forward(&state, &policy());
    let committed = plan.commit(&state, 1).expect("one frame written");
    let relayed: Vec<&str> = committed
        .relayed()
        .iter()
        .map(|record| record.id().as_str())
        .collect();
    assert_eq!(relayed, vec!["a"]);
    let retry = forward(&committed, &policy());
    assert_eq!(retry.frames().len(), 1);
    assert_eq!(
        retry.frames().first().map(|frame| frame.id().as_str()),
        Some("b")
    );
    let done = retry.commit(&committed, 1).expect("the retry wrote");
    let relayed: Vec<&str> = done
        .relayed()
        .iter()
        .map(|record| record.id().as_str())
        .collect();
    assert_eq!(relayed, vec!["a", "b"]);
}

/// ported: `relay.py::writer`, line 139. Measured: the relayed list is stored as `relayed[-500:]`,
/// so the newest five hundred are kept and the oldest is dropped.
#[test]
fn the_relayed_list_keeps_the_newest_five_hundred() {
    let ids: Vec<String> = (1..=501).map(|index| format!("a{index}")).collect();
    let texts: Vec<&str> = ids.iter().map(String::as_str).collect();
    let state = history(&texts);
    let plan = forward(&state, &policy());
    assert_eq!(plan.frames().len(), 501);
    let committed = plan.commit(&state, 501).expect("all written");
    assert_eq!(committed.relayed().len(), 500);
    assert_eq!(
        committed
            .relayed()
            .first()
            .map(|record| record.id().as_str()),
        Some("a2")
    );
    assert_eq!(
        committed
            .relayed()
            .last()
            .map(|record| record.id().as_str()),
        Some("a501")
    );
}

/// ported: `relay.py::writer`, lines 138-139. `store(RELAYED, ...)` runs only when something was
/// fresh. With nothing answered, nothing is forwarded and the state is unchanged.
#[test]
fn nothing_is_forwarded_when_nothing_was_answered() {
    let state = State::new();
    let plan = forward(&state, &policy());
    assert!(plan.is_empty());
    assert_eq!(plan.commit(&state, 0).expect("nothing to write"), state);
}

/// A cap is deployment policy, so a caller that keeps fewer records says so.
#[test]
fn the_kept_count_is_the_policy() {
    let policy = request_queue::Policy::from_spec(PolicySpec {
        relayed_cap: 2,
        ..PolicySpec::default()
    })
    .expect("a cap of two");
    let state = history(&["a", "b", "c"]);
    let plan = forward(&state, &policy);
    let committed = plan.commit(&state, 3).expect("all written");
    let relayed: Vec<&str> = committed
        .relayed()
        .iter()
        .map(|record| record.id().as_str())
        .collect();
    assert_eq!(relayed, vec!["b", "c"]);
}

/// A caller cannot report writing more than it was given.
#[test]
fn committing_more_than_the_plan_holds_is_refused() {
    let state = history(&["a"]);
    let plan = forward(&state, &policy());
    let refusal = plan.commit(&state, 2).expect_err("one frame planned");
    assert_eq!(
        refusal,
        request_queue::Refusal::WrittenBeyondPlan {
            written: 2,
            planned: 1
        }
    );
}

/// ported: `relay.py::writer`, lines 117-119. The set of relayed ids is read once, so two answered
/// records with one id are both forwarded in a single pass. Reachable here only through a stored
/// duplicate, which the snapshot decoder allows for the answered list; the queue itself cannot
/// record one request twice.
#[test]
fn two_answered_records_with_one_id_are_both_forwarded_in_one_pass() {
    let state = State::from_parts(
        Vec::new(),
        vec![answered("dup"), answered("dup")],
        Vec::new(),
        Vec::new(),
    )
    .expect("an answered list may repeat an id");
    let plan = forward(&state, &policy());
    assert_eq!(plan.frames().len(), 2);
    assert_eq!(plan.records().len(), 2);
    let committed = plan.commit(&state, 2).expect("both written");
    assert_eq!(committed.relayed().len(), 2);
}
