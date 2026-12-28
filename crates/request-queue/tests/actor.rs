//! Who the door reads, and which act that identity may perform.
//!
//! ported: `server.py::ANSWER_CLIENTS` and `SEND_CLIENTS` (lines 54-62) and `SEND_RPM` (line 64);
//! ported: `server.py::actor_of` (lines 213-219); ported: the `requests_answer` client gate
//! (lines 681-687) and the send handler's client gate (lines 400-403).
//!
//! The measurements quoted beside a test were taken by driving those functions; the crate's answer
//! is the test body.

mod support;

use request_queue::{
    Actor, Caller, Claim, ClaimSet, Policy, PolicySpec, Refusal, Value, Verification, listing,
};
use support::{CONSOLE, HUMAN, MACHINE, at, machine, pending};

/// ported: `server.py`, lines 54-64. Measured: the answer set is the two human sign-in clients, the
/// send set defaults to the answer set, and the limit is three a minute.
#[test]
fn the_default_policy_answers_and_sends_as_the_human_clients() {
    let policy = Policy::standard();
    assert_eq!(policy.answer_clients(), vec![CONSOLE, HUMAN]);
    assert_eq!(policy.send_clients(), policy.answer_clients());
    assert_eq!(policy.send_limit(), 3);
    assert_eq!(policy.queue_cap(), 200);
    assert_eq!(policy.max_text(), 32_000);
    assert_eq!(policy.room(), Some("!room:example"));
    assert_eq!(policy.never_expires(), "when the asker gives up");
    assert_eq!(Policy::default(), policy);
}

/// ported: `server.py::actor_of`, line 215. Measured: `azp` wins over `client_id`, and
/// `preferred_username` wins over `sub`.
#[test]
fn the_authorized_party_is_the_client_and_the_name_is_the_subject() {
    let claims = ClaimSet::new(
        Claim::text(HUMAN),
        Claim::text("ignored-client"),
        Claim::text("preferred-name"),
        Claim::text("ignored-subject"),
    );
    let actor = claims.actor().expect("text claims");
    assert_eq!(actor.client(), HUMAN);
    assert_eq!(actor.subject(), "preferred-name");
}

/// ported: `server.py::actor_of`, line 215. Measured: an empty `azp` falls back to `client_id`, and
/// an empty `preferred_username` falls back to `sub`.
#[test]
fn an_empty_claim_falls_back_to_the_next_one() {
    let claims = ClaimSet::new(
        Claim::text(""),
        Claim::text("backup-client"),
        Claim::text(""),
        Claim::text("subject"),
    );
    let actor = claims.actor().expect("text claims");
    assert_eq!(actor.client(), "backup-client");
    assert_eq!(actor.subject(), "subject");
}

/// ported: `server.py::actor_of`, line 215. Measured: no claims at all give an empty client and an
/// empty subject, which is the reference's unnamed client.
#[test]
fn no_claims_give_an_unnamed_actor() {
    let actor = ClaimSet::empty().actor().expect("absent claims");
    assert_eq!(actor.client(), "");
    assert_eq!(actor.subject(), "");
}

/// ported: `server.py::actor_of`, line 215. Measured: a numeric `azp` of `5` passes through as the
/// client, not as the string `"5"`. This is gotcha 2: claims arrive as values, so the shape is
/// refused instead.
#[test]
fn a_claim_that_is_not_text_is_refused() {
    let claims = ClaimSet::new(
        Claim::other("number"),
        Claim::text("backup-client"),
        Claim::text("name"),
        Claim::text("subject"),
    );
    let refusal = claims.actor().expect_err("a numeric claim is malformed");
    assert_eq!(refusal.code(), "claim_not_text");
    assert!(refusal.to_string().contains("azp"));
}

/// gotcha 2: a payload that is a JSON array or a string raises `AttributeError` from `actor_of`
/// (`server.py`, line 215). Measured for both shapes; here it is a typed refusal.
#[test]
fn claims_that_are_not_an_object_are_refused() {
    for payload in [
        Value::array(vec![Value::text(HUMAN)]),
        Value::text(HUMAN),
        Value::number(5),
    ] {
        let refusal = ClaimSet::from_value(&payload).expect_err("not a claims object");
        assert_eq!(refusal.code(), "claims_not_object", "{payload:?}");
    }
    let claims = ClaimSet::from_value(&Value::object(vec![
        ("azp", Value::text(HUMAN)),
        ("sub", Value::text("subject")),
    ]))
    .expect("an object reads as claims");
    let actor = claims.actor().expect("text claims");
    assert_eq!(actor.client(), HUMAN);
    assert_eq!(actor.subject(), "subject");
}

/// ported: `server.py::call_tool`, lines 681-687. Measured: a machine client is refused before the
/// queue is read, and the message names the clients and says the machine client may list only.
#[test]
fn a_machine_client_is_refused_for_answering() {
    let policy = Policy::standard();
    let refusal = machine()
        .answerer(&policy)
        .expect_err("a machine client may not answer");
    assert_eq!(refusal.code(), "client_not_answer_client");
    let message = refusal.to_string();
    assert!(message.contains("A machine client can list, never answer."));
    assert!(message.contains(MACHINE));
    assert!(message.contains(HUMAN));
    assert!(message.contains(CONSOLE));
}

/// ported: `server.py`, the send handler, lines 400-403. Measured: the machine client is refused for
/// sending as well.
#[test]
fn a_machine_client_is_refused_for_sending() {
    let policy = Policy::standard();
    let refusal = machine()
        .speaker(&policy)
        .expect_err("a machine client may not send");
    assert_eq!(refusal.code(), "client_not_send_client");
    assert!(refusal.to_string().contains(MACHINE));
}

/// gotcha 1: the reference decodes the token and trusts it, so an unverified claim that names a human
/// client answers and sends. Measured by calling `call_tool` and the send handler with an actor built
/// from an unverified payload: both succeed. Here the same claim is refused for both acts and may
/// still list.
#[test]
fn an_unverified_human_client_may_list_but_may_not_answer_or_send() {
    let policy = Policy::standard();
    let caller = Caller::unverified(Actor::new(HUMAN, "operator"));
    assert_eq!(
        caller.answerer(&policy).expect_err("unverified").code(),
        "actor_unverified"
    );
    assert_eq!(
        caller.speaker(&policy).expect_err("unverified").code(),
        "actor_unverified"
    );
    let state = pending(&["r1"]);
    assert_eq!(listing(&state, at(0)).count(), 1);
}

/// gotcha 1: with no caller at all the reference still reads whatever claims the token carried; this
/// crate refuses both acts and names the absent identity.
#[test]
fn no_caller_may_list_but_may_not_answer_or_send() {
    let policy = Policy::standard();
    let caller = Caller::anonymous();
    assert_eq!(
        caller.answerer(&policy).expect_err("anonymous").code(),
        "actor_anonymous"
    );
    assert_eq!(
        caller.speaker(&policy).expect_err("anonymous").code(),
        "actor_anonymous"
    );
    assert_eq!(listing(&pending(&["r1"]), at(0)).count(), 1);
}

/// gotcha 1: a verified token that names no client is the reference's `an unnamed client`, and no
/// policy list contains the empty string.
#[test]
fn a_verified_caller_that_names_no_client_is_refused() {
    let policy = Policy::standard();
    let caller = Caller::verified(Actor::new("", ""));
    assert_eq!(
        caller.answerer(&policy).expect_err("unnamed").code(),
        "client_unnamed"
    );
    assert_eq!(
        caller.speaker(&policy).expect_err("unnamed").code(),
        "client_unnamed"
    );
}

/// gotcha 12: the client lists are deployment data, and a blank entry would authorize the unnamed
/// client, so it is refused when the policy is built.
#[test]
fn a_policy_that_names_a_blank_client_is_refused() {
    let refusal = Policy::from_spec(PolicySpec {
        answer_clients: vec![HUMAN.to_owned(), "  ".to_owned()],
        ..PolicySpec::default()
    })
    .expect_err("a blank client");
    assert_eq!(refusal.code(), "client_id_blank");
    assert!(refusal.to_string().contains("answer_clients"));

    let refusal = Policy::from_spec(PolicySpec {
        send_clients: Some(vec![String::new()]),
        ..PolicySpec::default()
    })
    .expect_err("a blank client");
    assert_eq!(refusal.code(), "client_id_blank");
    assert!(refusal.to_string().contains("send_clients"));
}

/// gotcha 12: a deployment that names only its own clients gets exactly those, and the send set
/// follows the answer set unless it says otherwise.
#[test]
fn a_policy_can_name_its_own_clients() {
    let policy = Policy::from_spec(PolicySpec {
        answer_clients: vec!["answer-a".to_owned(), "answer-b".to_owned()],
        send_clients: Some(vec!["send-a".to_owned()]),
        ..PolicySpec::default()
    })
    .expect("distinct non-blank clients");
    assert_eq!(policy.answer_clients(), vec!["answer-a", "answer-b"]);
    assert_eq!(policy.send_clients(), vec!["send-a"]);
    let caller = Caller::verified(Actor::new("answer-a", "someone"));
    assert!(caller.answerer(&policy).is_ok());
    assert_eq!(
        caller
            .speaker(&policy)
            .expect_err("not a send client")
            .code(),
        "client_not_send_client"
    );
}

/// gotcha 1: the verdict is a type the caller states, and claims plus verdict make a caller.
#[test]
fn a_verdict_turns_claims_into_a_caller() {
    let claims = ClaimSet::new(
        Claim::text(HUMAN),
        Claim::ABSENT,
        Claim::ABSENT,
        Claim::text("subject"),
    );
    let verified = claims.caller(Verification::Verified).expect("text claims");
    assert!(verified.answerer(&Policy::standard()).is_ok());
    let unverified = claims
        .caller(Verification::Unverified)
        .expect("text claims");
    assert_eq!(
        unverified
            .answerer(&Policy::standard())
            .expect_err("x")
            .code(),
        "actor_unverified"
    );
    let refusal = ClaimSet::new(
        Claim::other("array"),
        Claim::ABSENT,
        Claim::ABSENT,
        Claim::ABSENT,
    )
    .caller(Verification::Verified)
    .expect_err("a malformed claim");
    assert_eq!(
        refusal,
        Refusal::ClaimNotText {
            field: "azp",
            found: "array"
        }
    );
}
