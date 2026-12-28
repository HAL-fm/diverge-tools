//! Speaking into the one room: the client gate, the room, the text and the minute.
//!
//! ported: the send handler in `server.py` (lines 399-440), `server.py::_room` (lines 274-285) and
//! `server.py::_rate_limit` (lines 350-358).

mod support;

use request_queue::{Instant, Policy, PolicySpec, Refusal, SendRequest, State, send};
use support::{at, human, machine, policy};

/// `_room` (line 276): with no configured room the reference refuses with this sentence. Measured.
#[test]
fn no_configured_room_refuses_a_send() {
    let policy = Policy::from_spec(PolicySpec {
        room: None,
        ..PolicySpec::default()
    })
    .expect("a policy without a room");
    let speaker = human().speaker(&policy).expect("a human client");
    let refusal = send(
        &State::new(),
        &speaker,
        &policy,
        SendRequest::new(None, "hi"),
        at(1_000),
    )
    .expect_err("no room");
    assert_eq!(refusal.code(), "no_room_configured");
    assert_eq!(refusal.to_string(), "no room is configured for this bridge");

    let empty = Policy::from_spec(PolicySpec {
        room: Some(String::new()),
        ..PolicySpec::default()
    })
    .expect("an empty room is no room");
    assert_eq!(empty.room(), None);
}

/// `_room` (lines 278-284). Measured: a missing or empty requested room means the configured one.
#[test]
fn a_missing_or_empty_room_means_the_configured_room() {
    let policy = policy();
    let speaker = human().speaker(&policy).expect("a human client");
    for room in [None, Some("")] {
        let turn = send(
            &State::new(),
            &speaker,
            &policy,
            SendRequest::new(room, "hi"),
            at(1_000),
        )
        .expect("the configured room");
        match turn.outcome() {
            request_queue::Outcome::Sent(plan) => {
                assert_eq!(plan.room(), "!room:example");
                assert_eq!(plan.text(), "hi");
            }
            other => panic!("expected a send plan, got {other:?}"),
        }
    }
}

/// `_room` (lines 279-284). Measured: another room is refused, including one that differs only by a
/// leading space.
#[test]
fn another_room_is_refused() {
    let policy = policy();
    let speaker = human().speaker(&policy).expect("a human client");
    for room in ["!other:example", " !room:example", "!room:example "] {
        let refusal = send(
            &State::new(),
            &speaker,
            &policy,
            SendRequest::new(Some(room), "hi"),
            at(1_000),
        )
        .expect_err("not the allowlisted room");
        assert_eq!(refusal.code(), "room_not_allowlisted", "{room:?}");
        assert!(refusal.to_string().contains("!room:example"));
    }
}

/// the send handler (line 400). Measured: a machine client is refused before the room is read.
#[test]
fn a_machine_client_is_refused_before_the_room_is_read() {
    let policy = Policy::from_spec(PolicySpec {
        room: None,
        ..PolicySpec::default()
    })
    .expect("a policy without a room");
    let refusal = machine()
        .speaker(&policy)
        .expect_err("a machine client may not send");
    assert_eq!(refusal.code(), "client_not_send_client");
}

/// the send handler (lines 406-409). Measured: blank text and whitespace-only text refuse with
/// `text is required`.
#[test]
fn blank_text_is_refused() {
    let policy = policy();
    let speaker = human().speaker(&policy).expect("a human client");
    for text in ["", "   ", "\n\t "] {
        let refusal = send(
            &State::new(),
            &speaker,
            &policy,
            SendRequest::new(None, text),
            at(1_000),
        )
        .expect_err("no text");
        assert_eq!(refusal.code(), "text_required", "{text:?}");
        assert_eq!(refusal.to_string(), "text is required");
    }
}

/// the send handler (lines 406-417). Measured: 32,001 characters refuse, 32,000 are allowed, and the
/// count is characters, as Python's `len` is, not bytes.
#[test]
fn the_text_bound_is_characters() {
    let policy = policy();
    let speaker = human().speaker(&policy).expect("a human client");
    let at_limit = "x".repeat(32_000);
    let turn = send(
        &State::new(),
        &speaker,
        &policy,
        SendRequest::new(None, &at_limit),
        at(1_000),
    )
    .expect("exactly the limit");
    assert_eq!(turn.state().sends(), &[at(1_000)]);

    let over = "x".repeat(32_001);
    let refusal = send(
        &State::new(),
        &speaker,
        &policy,
        SendRequest::new(None, &over),
        at(1_000),
    )
    .expect_err("one character over");
    assert_eq!(
        refusal,
        Refusal::TextTooLong {
            limit: 32_000,
            found: 32_001
        }
    );
    assert_eq!(
        refusal.to_string(),
        "text is too long for one message (32000 characters); got 32001"
    );

    let wide = "\u{e9}".repeat(32_000);
    assert_eq!(wide.len(), 64_000, "the test text is two bytes a character");
    send(
        &State::new(),
        &speaker,
        &policy,
        SendRequest::new(None, &wide),
        at(1_000),
    )
    .expect("32,000 characters, whatever their width");
}

/// the send handler (line 403). Measured: the text is stripped at its ends before it is measured and
/// before it is posted.
#[test]
fn the_text_is_trimmed_before_it_is_planned() {
    let policy = policy();
    let speaker = human().speaker(&policy).expect("a human client");
    let turn = send(
        &State::new(),
        &speaker,
        &policy,
        SendRequest::new(None, "  hello  "),
        at(1_000),
    )
    .expect("text with ends");
    match turn.outcome() {
        request_queue::Outcome::Sent(plan) => assert_eq!(plan.text(), "hello"),
        other => panic!("expected a send plan, got {other:?}"),
    }
}

/// `_rate_limit` (lines 350-358). Measured: three sends pass, the fourth refuses with exactly this
/// sentence, and the wait is one more than the remaining whole seconds of the oldest send's minute.
#[test]
fn three_sends_pass_and_the_fourth_is_refused() {
    let policy = policy();
    let speaker = human().speaker(&policy).expect("a human client");
    let mut state = State::new();
    for _ in 0..3 {
        let turn = send(
            &state,
            &speaker,
            &policy,
            SendRequest::new(None, "hi"),
            at(1_000),
        )
        .expect("inside the limit");
        state = turn.into_state();
    }
    assert_eq!(state.sends(), &[at(1_000), at(1_000), at(1_000)]);
    let refusal = send(
        &state,
        &speaker,
        &policy,
        SendRequest::new(None, "hi"),
        at(1_000),
    )
    .expect_err("the fourth in the minute");
    assert_eq!(
        refusal,
        Refusal::RateLimited {
            limit: 3,
            retry_after: 61
        }
    );
    assert_eq!(
        refusal.to_string(),
        "rate limit: at most 3 messages a minute; try again in 61s"
    );
}

/// `_rate_limit` (line 354). Measured: an entry exactly sixty seconds old is dropped by
/// `now - t < 60`, and the new send is then recorded, so a log of three ends with three different
/// entries, not four. This is gotcha 8's boundary.
#[test]
fn an_entry_exactly_sixty_seconds_old_is_dropped() {
    let policy = policy();
    let speaker = human().speaker(&policy).expect("a human client");
    let state = State::from_parts(
        Vec::new(),
        Vec::new(),
        Vec::new(),
        vec![at(1_000), at(1_030), at(1_050)],
    )
    .expect("an ordered log");
    let turn = send(
        &state,
        &speaker,
        &policy,
        SendRequest::new(None, "hi"),
        at(1_060),
    )
    .expect("the oldest entry has left the window");
    assert_eq!(turn.state().sends(), &[at(1_030), at(1_050), at(1_060)]);

    let state = State::from_parts(
        Vec::new(),
        Vec::new(),
        Vec::new(),
        vec![at(1_001), at(1_030), at(1_050)],
    )
    .expect("an ordered log");
    assert_eq!(
        send(
            &state,
            &speaker,
            &policy,
            SendRequest::new(None, "hi"),
            at(1_060)
        )
        .expect_err("fifty-nine seconds old still counts")
        .code(),
        "rate_limited"
    );
}

/// `_rate_limit` (line 356). Measured: the wait is `int(60 - (now - t)) + 1`, which truncates the
/// remaining fraction before adding one. Half a second into the oldest send's minute the wait is 60,
/// not 61.
#[test]
fn the_retry_wait_truncates_the_remaining_fraction() {
    let policy = policy();
    let speaker = human().speaker(&policy).expect("a human client");
    let state = State::from_parts(
        Vec::new(),
        Vec::new(),
        Vec::new(),
        vec![at(1_000), at(1_000), at(1_000)],
    )
    .expect("an ordered log");
    let half = Instant::from_parts(1_000, 500_000_000).expect("in range");
    let refusal = send(
        &state,
        &speaker,
        &policy,
        SendRequest::new(None, "hi"),
        half,
    )
    .expect_err("the minute has not passed");
    assert_eq!(
        refusal,
        Refusal::RateLimited {
            limit: 3,
            retry_after: 60
        }
    );
}

/// the send handler (lines 406-417). Measured: a refused send records nothing in the log. Here a
/// refusal returns no state at all, and the state it was given is unchanged.
#[test]
fn a_refused_send_records_nothing() {
    let policy = policy();
    let speaker = human().speaker(&policy).expect("a human client");
    let state = State::from_parts(
        Vec::new(),
        Vec::new(),
        Vec::new(),
        vec![at(1_000), at(1_001), at(1_002)],
    )
    .expect("an ordered log");
    assert!(
        send(
            &state,
            &speaker,
            &policy,
            SendRequest::new(None, "   "),
            at(1_003)
        )
        .is_err()
    );
    assert!(
        send(
            &state,
            &speaker,
            &policy,
            SendRequest::new(None, "hi"),
            at(1_003)
        )
        .is_err()
    );
    assert_eq!(state.sends(), &[at(1_000), at(1_001), at(1_002)]);
}

/// gotcha 8. Measured: a limit of zero indexes an empty log (`_SEND_LOG[0]`, line 356) and raises
/// `IndexError`. Here the policy is refused instead.
#[test]
fn a_zero_limit_is_refused_by_the_policy() {
    let cases = [
        PolicySpec {
            send_limit: 0,
            ..PolicySpec::default()
        },
        PolicySpec {
            queue_cap: 0,
            ..PolicySpec::default()
        },
        PolicySpec {
            max_text: 0,
            ..PolicySpec::default()
        },
        PolicySpec {
            relayed_cap: 0,
            ..PolicySpec::default()
        },
    ];
    let codes = [
        "send_limit_zero",
        "queue_cap_zero",
        "max_text_zero",
        "relayed_cap_zero",
    ];
    for (spec, code) in cases.into_iter().zip(codes) {
        let refusal = Policy::from_spec(spec).expect_err("a zero bound");
        assert_eq!(refusal.code(), code);
    }
}
