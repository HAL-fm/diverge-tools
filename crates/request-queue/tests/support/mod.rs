//! Values the tests share: actors, instants and queues built from typed parts.

#![allow(dead_code)]

use request_queue::{
    Actor, Caller, Expiry, Instant, Policy, PolicySpec, Request, RequestId, State,
};

/// A human sign-in client, in the neutral spelling the defaults use.
pub const HUMAN: &str = "diverge:client:human";

/// The second human sign-in client.
pub const CONSOLE: &str = "diverge:client:console";

/// A machine client: it may list and must never answer or send.
pub const MACHINE: &str = "diverge:client:machine";

/// An id, for tests only.
pub fn id(text: &str) -> RequestId {
    RequestId::new(text).expect("a non-empty test id")
}

/// An instant at whole seconds.
pub fn at(secs: i64) -> Instant {
    Instant::from_secs(secs)
}

/// A verified human caller.
pub fn human() -> Caller {
    Caller::verified(Actor::new(HUMAN, "operator"))
}

/// A verified human caller with a chosen subject.
pub fn human_as(subject: &str) -> Caller {
    Caller::verified(Actor::new(HUMAN, subject))
}

/// A verified machine caller.
pub fn machine() -> Caller {
    Caller::verified(Actor::new(MACHINE, "script"))
}

/// The standard policy.
pub fn policy() -> Policy {
    Policy::standard()
}

/// A policy with a chosen queue cap.
pub fn policy_with_cap(cap: usize) -> Policy {
    Policy::from_spec(PolicySpec {
        queue_cap: cap,
        ..PolicySpec::default()
    })
    .expect("a policy with a non-zero cap")
}

/// A queue of live requests, in the order given.
pub fn pending(ids: &[&str]) -> State {
    State::from_parts(
        ids.iter()
            .map(|text| Request::new(id(text), "asker", "what now?", Expiry::Never))
            .collect(),
        Vec::new(),
        Vec::new(),
        Vec::new(),
    )
    .expect("distinct ids")
}
