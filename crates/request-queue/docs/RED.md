# RED evidence: the verification gate (gotcha 1)

The reference decodes a token itself and never verifies it (`server.py::_claims`, lines 196-210),
then trusts whatever client the payload names (`server.py::actor_of`, lines 213-219). Measured: a
payload signed by nobody still answers a request and still posts into the room, because the client
gate (`server.py::call_tool`, lines 681-687; `server.py`, the send handler, line 400) checks only the
client name.

This crate refuses to decode a token. Claims arrive as a `ClaimSet`, the caller states its verdict
with `Verification`, and only `Caller::Verified` can produce an `Answerer` or a `Speaker`. An
unverified caller may list and is refused for both acts.

The regression tests are
`tests/actor.rs::an_unverified_human_client_may_list_but_may_not_answer_or_send` and
`tests/invariants.rs::an_unverified_actor_is_refused_for_both_acts`.

## RED, with the gate replaced by the reference's behaviour

`Caller::admit` in `src/actor.rs` was changed from

```rust
Self::Unverified(actor) => Err(Refusal::ActorUnverified {
    client: actor.client().to_owned(),
}),
```

to

```rust
Self::Unverified(actor) => Ok(actor),
```

which accepts an unverified actor exactly as the reference does. Both tests were run:

```
running 1 test
test an_unverified_human_client_may_list_but_may_not_answer_or_send ... FAILED

failures:

---- an_unverified_human_client_may_list_but_may_not_answer_or_send stdout ----

thread 'an_unverified_human_client_may_list_but_may_not_answer_or_send' panicked at
crates/request-queue/tests/actor.rs:146:34:
unverified: Answerer { actor: Actor { client: "diverge:client:human", subject: "operator" } }

test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 13 filtered out
```

```
running 1 test
test an_unverified_actor_is_refused_for_both_acts ... FAILED

failures:

---- an_unverified_actor_is_refused_for_both_acts stdout ----

thread 'an_unverified_actor_is_refused_for_both_acts' (250506) panicked at
crates/request-queue/tests/invariants.rs:140:34:
unverified: Answerer { actor: Actor { client: "diverge:client:human", subject: "operator" } }

test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 5 filtered out
```

Each failure is a capability that exists for an actor nothing verified: with it, that actor can
answer as the human client, which is the reference's behaviour and the reason the gate exists.

The gate was then restored, and both suites are green:

```
running 14 tests
test result: ok. 14 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out

running 6 tests
test result: ok. 6 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
```
