//! The state machine, graded against the reference's probe and against the invariants the probe
//! cannot reach: a real race, a restart, a fence that has to hold, and a receipt that has to verify.
//!
//! `// ported:` notes name the reference assertion each test stands in for
//! (`tests/probe_loop_state.py`, sections 1-7).

use std::sync::{Arc, Barrier};

use naming_profile::Profile;
use story_session_lease::{
    Clock, CloseRequest, Error, LeaseEngine, LeaseStore, LeaseToken, ManualClock, MemoryQueue,
    MemoryStore, NullQueue, OutboxState, RedirectRequest, Refusal, SessionState, SqliteStore,
    StoryQueue, Timestamp,
};

const A: &str = "story-a";
const B: &str = "story-b";

/// 2026-01-01T00:00:00Z. Fixed so every test agrees on "now".
const T0: Timestamp = Timestamp::from_seconds(1_767_225_600);

struct Fixture {
    store: MemoryStore,
    clock: ManualClock,
    queue: MemoryQueue,
    profile: Profile,
}

impl Fixture {
    fn new() -> Self {
        Self {
            store: MemoryStore::new(),
            clock: ManualClock::at(T0),
            queue: MemoryQueue::new(),
            profile: Profile::default_profile(),
        }
    }

    fn engine(&self) -> LeaseEngine<'_> {
        LeaseEngine::new(
            &self.store,
            &self.clock,
            &self.profile,
            &self.queue,
            "alice",
        )
    }

    fn enqueued(&self, story_id: &str) -> LeaseEngine<'_> {
        let engine = self.engine();
        engine
            .enqueue(story_id, "worker/loop@abc123", "", "probe")
            .expect("enqueues");
        engine
    }
}

fn close_request<'a>(
    story_id: &'a str,
    state: &'a str,
    reason: &'a str,
    token: Option<&'a LeaseToken>,
) -> CloseRequest<'a> {
    CloseRequest {
        story_id,
        state,
        reason,
        external_ref: "",
        target: "",
        note: "",
        token,
    }
}

fn redirect_request<'a>(story: &'a str, guidance: &'a str, cause: &'a str) -> RedirectRequest<'a> {
    RedirectRequest {
        story_id: story,
        guidance,
        max_turns: 3,
        who: "alice",
        cause,
    }
}

// --- 1. idempotent enqueue ---------------------------------------------------

// ported: probe_loop_state.py::results["idempotent_enqueue"]
#[test]
fn enqueueing_twice_yields_one_session() {
    let fixture = Fixture::new();
    let first = fixture
        .engine()
        .enqueue(A, "worker/loop@abc123", "", "probe")
        .expect("first enqueue");
    let second = fixture
        .engine()
        .enqueue(A, "worker/loop@abc123", "", "")
        .expect("second enqueue");

    assert!(first.created, "the first call creates");
    assert!(!second.created, "the second call does not");
    assert_eq!(
        first.session, second.session,
        "the two calls name one session"
    );
    assert_eq!(second.state, SessionState::Pending);
    assert_eq!(second.attempt, 0);
}

#[test]
fn a_session_identifier_is_minted_from_the_story_under_the_profile() {
    let fixture = Fixture::new();
    let enqueued = fixture
        .engine()
        .enqueue("SM-TEST-006", "worker/loop@abc123", "", "")
        .expect("enqueues");
    assert!(
        enqueued
            .session
            .starts_with("diverge:procedure:sm-test-006-"),
        "{}",
        enqueued.session
    );
    assert_eq!(
        fixture
            .engine()
            .history("SM-TEST-006", 10)
            .expect("history")
            .len(),
        1
    );
}

#[test]
fn a_profile_without_the_session_role_refuses_to_mint() {
    let fixture = Fixture::new();
    let mut bare = Profile::default_profile();
    bare.roles.remove(story_session_lease::SESSION_ROLE);
    let engine = LeaseEngine::new(
        &fixture.store,
        &fixture.clock,
        &bare,
        &fixture.queue,
        "alice",
    );
    match engine.enqueue(A, "worker/loop@abc123", "", "") {
        Err(Error::Profile(message)) => assert!(message.contains("procedure"), "{message}"),
        other => panic!("expected a profile refusal, got {other:?}"),
    }
}

// --- 2. atomic claim ---------------------------------------------------------

// ported: probe_loop_state.py::results["claim"]
#[test]
fn the_second_claimer_is_refused() {
    let fixture = Fixture::new();
    let engine = fixture.enqueued(A);
    let first = engine.claim(A, "sparky", 30).expect("the first claim wins");
    assert_eq!(first.state, SessionState::Claimed);
    assert_eq!(first.attempt, 1);
    assert_eq!(first.lease_expires_at, T0.plus_seconds(30 * 60));
    assert_eq!(first.token, LeaseToken::new("sparky", 1));

    match engine.claim(A, "tars", 30) {
        Err(Error::Refused(Refusal::NotClaimable { state })) => {
            assert_eq!(state, SessionState::Claimed);
        }
        other => panic!("expected the second claim to be refused, got {other:?}"),
    }
    assert_eq!(
        engine.session(A).expect("session").claimed_by.as_deref(),
        Some("sparky"),
        "the loser does not take the lease"
    );
}

#[test]
fn a_claim_on_a_missing_session_is_refused() {
    let fixture = Fixture::new();
    match fixture.engine().claim("no-such-story", "sparky", 30) {
        Err(Error::Refused(Refusal::MissingSession)) => {}
        other => panic!("expected a missing-session refusal, got {other:?}"),
    }
}

// --- 3. start and heartbeat --------------------------------------------------

// ported: probe_loop_state.py::results["start"], results["heartbeat"]
#[test]
fn start_moves_a_claimed_session_to_running_and_a_heartbeat_extends_the_lease() {
    let fixture = Fixture::new();
    let engine = fixture.enqueued(A);
    let claimed = engine.claim(A, "sparky", 30).expect("claims");

    let started = engine
        .start(A, &claimed.token, "running the probe")
        .expect("starts");
    assert_eq!(started.state, SessionState::Running);
    assert_eq!(started.heartbeat_at, Some(T0));

    fixture.clock.advance(600);
    let lease = engine.heartbeat(A, &claimed.token, 30).expect("heartbeats");
    assert_eq!(lease, T0.plus_seconds(600 + 30 * 60));

    let history = engine.history(A, 10).expect("history");
    let states: Vec<(&str, &str, &str)> = history
        .iter()
        .map(|t| (t.from_state.as_str(), t.to_state.as_str(), t.actor.as_str()))
        .collect();
    assert_eq!(
        states,
        vec![
            ("", "pending", "alice"),
            ("pending", "claimed", "sparky"),
            ("claimed", "running", "sparky"),
        ],
        "the log records who moved it and why, in order"
    );
}

#[test]
fn start_and_heartbeat_are_refused_out_of_their_states() {
    let fixture = Fixture::new();
    let engine = fixture.enqueued(A);
    let token = LeaseToken::new("sparky", 1);
    match engine.start(A, &token, "") {
        Err(Error::Refused(Refusal::NotClaimed { state })) => {
            assert_eq!(state, SessionState::Pending);
        }
        other => panic!("expected start to be refused, got {other:?}"),
    }
    match engine.heartbeat(A, &token, 20) {
        Err(Error::Refused(Refusal::NotWorking { state })) => {
            assert_eq!(state, SessionState::Pending);
        }
        other => panic!("expected heartbeat to be refused, got {other:?}"),
    }
}

// --- 4. closure is a contract ------------------------------------------------

// ported: probe_loop_state.py::results["close_without_reason"], results["close"],
// results["close_twice"]
#[test]
fn a_closure_requires_a_reason_and_happens_once() {
    let fixture = Fixture::new();
    let engine = fixture.enqueued(A);
    let claimed = engine.claim(A, "sparky", 30).expect("claims");

    match engine.close(&close_request(A, "done", "", Some(&claimed.token))) {
        Err(Error::Refused(Refusal::ClosureRequiresReason)) => {}
        other => panic!("expected the empty reason to be refused, got {other:?}"),
    }
    match engine.close(&close_request(
        A,
        "pending",
        "not terminal",
        Some(&claimed.token),
    )) {
        Err(Error::Refused(Refusal::NotTerminalState { state })) => {
            assert_eq!(state, "pending");
        }
        other => panic!("expected a non-terminal state to be refused, got {other:?}"),
    }

    let closed = engine
        .close(&CloseRequest {
            story_id: A,
            state: "done",
            reason: "completed",
            external_ref: "TASK-2026-00325",
            target: "",
            note: "probe passed",
            token: Some(&claimed.token),
        })
        .expect("closes");
    assert_eq!(closed.state, SessionState::Done);
    assert_eq!(closed.closure_at, T0);

    match engine.close(&close_request(A, "done", "completed", Some(&claimed.token))) {
        Err(Error::Refused(Refusal::AlreadyClosed { state })) => {
            assert_eq!(state, SessionState::Done);
        }
        other => panic!("expected the second close to be refused, got {other:?}"),
    }
}

#[test]
fn a_closure_emits_a_receipt_that_verifies() {
    let fixture = Fixture::new();
    let engine = fixture.enqueued(A);
    let claimed = engine.claim(A, "sparky", 30).expect("claims");
    engine.start(A, &claimed.token, "working").expect("starts");

    let closed = engine
        .close(&CloseRequest {
            story_id: A,
            state: "done",
            reason: "completed",
            external_ref: "TASK-2026-00325",
            target: "",
            note: "probe passed",
            token: Some(&claimed.token),
        })
        .expect("closes");

    let session = engine.session(A).expect("session");
    let document = session
        .receipt
        .clone()
        .expect("a closure carries a receipt");
    assert_eq!(
        session.receipt_digest.as_deref(),
        Some(closed.receipt.as_str())
    );

    let value = canonical_json::from_json(&document).expect("the receipt is JSON");
    assert_eq!(
        canonical_json::canonical_sha256(&value).expect("digests"),
        closed.receipt
    );
    assert_eq!(
        canonical_json::canonical_string(&value).expect("canonical"),
        document,
        "the stored document is already canonical"
    );
    assert_eq!(closed.receipt.len(), 64, "a sha256, in hex");

    let receipt: serde_json::Value = serde_json::from_str(&document).expect("receipt json");
    assert_eq!(receipt["session"], session.session_id.as_str());
    assert_eq!(receipt["story_id"], A);
    assert_eq!(receipt["state"], "done");
    assert_eq!(receipt["reason"], "completed");
    assert_eq!(receipt["closure_at"], T0.to_rfc3339().as_str());
    assert_eq!(receipt["external_ref"], "TASK-2026-00325");
    assert_eq!(receipt["attempt"], 1);
    assert_eq!(receipt["note"], "probe passed");
}

#[test]
fn two_closures_of_the_same_turn_digest_the_same() {
    let digest = |fixture: &Fixture| {
        let engine = fixture.enqueued(A);
        let claimed = engine.claim(A, "sparky", 30).expect("claims");
        engine
            .close(&CloseRequest {
                story_id: A,
                state: "done",
                reason: "completed",
                external_ref: "TASK-1",
                target: "",
                note: "same",
                token: Some(&claimed.token),
            })
            .expect("closes")
            .receipt
    };
    let (left, right) = (Fixture::new(), Fixture::new());
    assert_eq!(
        digest(&left),
        digest(&right),
        "the receipt is a function of the record"
    );
}

#[test]
fn a_pending_session_may_be_closed_without_a_token() {
    // Nothing is leased, so there is nothing to fence: an operator may cancel work nobody has started.
    let fixture = Fixture::new();
    let engine = fixture.enqueued(A);
    let closed = engine
        .close(&close_request(A, "canceled", "withdrawn", None))
        .expect("closes");
    assert_eq!(closed.state, SessionState::Canceled);
}

#[test]
fn a_leased_session_may_not_be_closed_without_its_token() {
    let fixture = Fixture::new();
    let engine = fixture.enqueued(A);
    engine.claim(A, "sparky", 30).expect("claims");
    match engine.close(&close_request(A, "canceled", "withdrawn", None)) {
        Err(Error::Refused(Refusal::LeaseRequired { state })) => {
            assert_eq!(state, SessionState::Claimed);
        }
        other => panic!("expected a token to be required, got {other:?}"),
    }
    assert_eq!(
        engine.session(A).expect("session").state,
        SessionState::Claimed,
        "the refusal changed nothing"
    );
}

// --- 5. lease expiry ---------------------------------------------------------

// ported: probe_loop_state.py::results["claim_zero"], results["tick"], results["after_tick"]
#[test]
fn an_expired_lease_returns_the_session_to_pending() {
    let fixture = Fixture::new();
    let engine = fixture.enqueued(B);
    engine
        .claim(B, "sparky", 0)
        .expect("a zero-minute lease is still a claim");
    assert_eq!(
        engine.session(B).expect("session").state,
        SessionState::Claimed
    );

    fixture.clock.advance(1);
    let tick = engine.tick().expect("ticks");
    assert_eq!(tick.stories, vec![B.to_owned()]);
    assert_eq!(tick.expired(), 1);

    let session = engine.session(B).expect("session");
    assert_eq!(session.state, SessionState::Pending);
    assert_eq!(session.claimed_by, None);
    assert_eq!(session.lease_expires_at, None);
    assert_eq!(
        session.last_error.as_deref(),
        Some("lease expired in claimed (attempt 1)")
    );

    let history = engine.history(B, 10).expect("history");
    let last = history.last().expect("a transition");
    assert_eq!(
        (last.from_state.as_str(), last.to_state.as_str()),
        ("claimed", "pending")
    );
    assert_eq!(last.actor, "tick");
    assert_eq!(last.reason, "lease expired");
}

#[test]
fn a_live_lease_is_not_expired() {
    let fixture = Fixture::new();
    let engine = fixture.enqueued(A);
    let claimed = engine.claim(A, "sparky", 30).expect("claims");
    fixture.clock.advance(60);
    engine.heartbeat(A, &claimed.token, 30).expect("heartbeats");
    fixture.clock.advance(60);
    assert_eq!(engine.tick().expect("ticks").expired(), 0);
    assert_eq!(
        engine.session(A).expect("session").state,
        SessionState::Claimed
    );
}

#[test]
fn the_sweep_returns_an_abandoned_story_to_the_queue() {
    let fixture = Fixture::new();
    fixture.queue.seed(A, "Running");
    let engine = fixture.enqueued(A);
    engine.claim(A, "sparky", 0).expect("claims");

    fixture.clock.advance(1);
    let tick = engine.tick().expect("ticks");
    assert_eq!(
        tick.requeued,
        vec![story_session_lease::Requeued {
            story: A.to_owned(),
            from: "Running".to_owned(),
            reason: "reaper: lease expired, story requeued",
        }]
    );
    assert_eq!(
        fixture.queue.workflow_state(A).expect("queue"),
        Some("Ready".to_owned())
    );
}

/// A story record that accepts a write and ignores it — a workflow rule, a read-only deployment, a
/// field this process may not set.
struct StubbornQueue;

impl StoryQueue for StubbornQueue {
    fn workflow_state(
        &self,
        _story_id: &str,
    ) -> Result<Option<String>, story_session_lease::StoreError> {
        Ok(Some("Running".to_owned()))
    }

    fn set_workflow_state(
        &self,
        _story_id: &str,
        _state: &str,
        _assignee: Option<&str>,
    ) -> Result<(), story_session_lease::StoreError> {
        Ok(())
    }

    fn dead_letter(
        &self,
        _story_id: &str,
        _guidance: &str,
        _turns: u32,
    ) -> Result<(), story_session_lease::StoreError> {
        Ok(())
    }
}

#[test]
fn the_sweep_records_the_story_moving_not_the_session() {
    // The reaper returns the *story* to the queue; the session was already pending when it ran. A log
    // that recorded `running -> pending` would say a session changed state when the thing that moved
    // was the story record — and `Ready` is not a session state at all, which is the tell.
    let fixture = Fixture::new();
    fixture.queue.seed(A, "Running");
    let engine = fixture.enqueued(A);
    engine.claim(A, "sparky", 0).expect("claims");
    fixture.clock.advance(1);

    let tick = engine.tick().expect("ticks");
    assert_eq!(tick.requeued.len(), 1, "one story, one report");

    let history = engine.history(A, 100).expect("history");
    let last = history.last().expect("a transition");
    assert_eq!(last.from_state, "Running");
    assert_eq!(last.to_state, "Ready");
    assert_eq!(last.actor, "tick");
    assert_eq!(last.reason, story_session_lease::REQUEUED_AFTER_EXPIRY);
    assert_eq!(
        SessionState::parse(&last.to_state),
        None,
        "`Ready` is the story record's state, not this machine's"
    );

    // And the session's own move is recorded separately, before it.
    assert_eq!(
        history
            .iter()
            .map(|t| (t.from_state.as_str(), t.to_state.as_str()))
            .collect::<Vec<_>>(),
        vec![
            ("", "pending"),
            ("pending", "claimed"),
            ("claimed", "pending"),
            ("Running", "Ready"),
        ]
    );
}

#[test]
fn a_sweep_does_not_report_a_story_the_record_refused_to_move() {
    // The queue accepts the write and keeps reporting Running. The session is still returned to
    // pending — that part is this crate's row — but the sweep must not claim it requeued a story that
    // did not move, in its result or in the log.
    let fixture = Fixture::new();
    let engine = LeaseEngine::new(
        &fixture.store,
        &fixture.clock,
        &fixture.profile,
        &StubbornQueue,
        "alice",
    );
    engine
        .enqueue(A, "worker/loop@abc123", "", "")
        .expect("enqueues");
    engine.claim(A, "sparky", 0).expect("claims");
    fixture.clock.advance(1);

    let tick = engine.tick().expect("ticks");
    assert_eq!(tick.expired(), 1, "the lease did lapse");
    assert!(tick.requeued.is_empty(), "{:?}", tick.requeued);
    assert_eq!(
        engine.session(A).expect("session").state,
        SessionState::Pending
    );
    let history = engine.history(A, 100).expect("history");
    assert!(
        !history.iter().any(|t| t.to_state == "Ready"),
        "no story move was recorded: {history:?}"
    );
}

#[test]
fn the_sweep_reconciles_a_session_against_the_story_record() {
    let fixture = Fixture::new();
    fixture.queue.seed(A, "Merged");
    let engine = fixture.enqueued(A);
    engine.claim(A, "sparky", 30).expect("claims");

    let tick = engine.tick().expect("ticks");
    assert_eq!(tick.reconciled.len(), 1);
    assert_eq!(tick.reconciled[0].to, SessionState::Done);

    let session = engine.session(A).expect("session");
    assert_eq!(session.state, SessionState::Done);
    assert_eq!(session.closure_reason.as_deref(), Some("completed"));
    assert_eq!(session.external_ref.as_deref(), Some("task:story-a"));
    assert_eq!(
        session.receipt_digest.as_deref(),
        Some(tick.reconciled[0].receipt.as_str()),
        "a reconciliation closes a turn too, so it emits a receipt"
    );
}

#[test]
fn the_sweep_leaves_a_review_handoff_for_a_reviewer() {
    let fixture = Fixture::new();
    fixture.queue.seed(A, "Review");
    let engine = fixture.enqueued(A);
    engine.claim(A, "sparky", 30).expect("claims");
    engine.tick().expect("ticks");
    let session = engine.session(A).expect("session");
    assert_eq!(session.state, SessionState::HandedOff);
    assert_eq!(session.closure_reason.as_deref(), Some("worker-returned"));
}

// --- the fence ---------------------------------------------------------------

#[test]
fn a_stale_owner_cannot_write_after_its_lease_was_reclaimed() {
    // The whole point of the token: A's lease lapses, B claims and starts, and A — which still knows
    // its own name — must not be able to extend or close B's session.
    let fixture = Fixture::new();
    let engine = fixture.enqueued(A);
    let a = engine.claim(A, "sparky", 0).expect("A claims");

    fixture.clock.advance(60);
    engine
        .tick()
        .expect("the sweep returns A's session to pending");
    let b = engine.claim(A, "tars", 30).expect("B claims");
    engine.start(A, &b.token, "B is working").expect("B starts");
    assert_eq!(b.token, LeaseToken::new("tars", 2));
    assert_ne!(a.token, b.token);

    match engine.heartbeat(A, &a.token, 30) {
        Err(Error::Refused(Refusal::LeaseLost {
            claimed_by,
            attempt,
        })) => {
            assert_eq!(claimed_by.as_deref(), Some("tars"));
            assert_eq!(attempt, 2);
        }
        other => panic!("expected A's heartbeat to be refused, got {other:?}"),
    }
    match engine.close(&close_request(
        A,
        "done",
        "A thinks it is done",
        Some(&a.token),
    )) {
        Err(Error::Refused(Refusal::LeaseLost {
            claimed_by,
            attempt,
        })) => {
            assert_eq!(claimed_by.as_deref(), Some("tars"));
            assert_eq!(attempt, 2);
        }
        other => panic!("expected A's close to be refused, got {other:?}"),
    }

    let session = engine.session(A).expect("session");
    assert_eq!(
        session.state,
        SessionState::Running,
        "B's session is untouched"
    );
    assert_eq!(session.claimed_by.as_deref(), Some("tars"));
    assert_eq!(session.attempt, 2);
    assert_eq!(session.receipt, None, "A's closure wrote nothing");
    assert_eq!(
        engine.history(A, 100).expect("history").len(),
        5,
        "enqueue, A's claim, the expiry, B's claim, B's start — and nothing from A's refused writes"
    );
}

#[test]
fn the_same_owner_claiming_again_invalidates_its_earlier_token() {
    // The attempt is why the fence is a fence. An owner that loses its lease and takes it again still
    // holds its own name, so a token carrying only the name would be reusable — the token it held two
    // turns ago would open the row it holds now. This is the case a name check cannot separate.
    let fixture = Fixture::new();
    let engine = fixture.enqueued(A);
    let first = engine.claim(A, "sparky", 0).expect("the first claim");
    assert_eq!(first.token, LeaseToken::new("sparky", 1));

    fixture.clock.advance(60);
    engine.tick().expect("the sweep takes the lapsed lease");
    let second = engine
        .claim(A, "sparky", 30)
        .expect("the same owner claims again");
    assert_eq!(second.token, LeaseToken::new("sparky", 2));
    assert_ne!(first.token, second.token);

    match engine.heartbeat(A, &first.token, 30) {
        Err(Error::Refused(Refusal::LeaseLost {
            claimed_by,
            attempt,
        })) => {
            assert_eq!(
                claimed_by.as_deref(),
                Some("sparky"),
                "the name still matches"
            );
            assert_eq!(attempt, 2, "the attempt does not");
        }
        other => panic!("expected the earlier token to be refused, got {other:?}"),
    }
    // The current token works, so the refusal above is about the token and not about the session.
    let lease = engine
        .heartbeat(A, &second.token, 30)
        .expect("the live token still works");
    assert_eq!(lease, fixture.clock.now().plus_seconds(30 * 60));
}

#[test]
fn an_expired_lease_refuses_a_heartbeat_before_the_sweep_runs() {
    // The lease stops protecting its owner the instant it lapses, not when the sweep notices.
    let fixture = Fixture::new();
    let engine = fixture.enqueued(A);
    let claimed = engine.claim(A, "sparky", 0).expect("claims");

    fixture.clock.advance(1);
    match engine.heartbeat(A, &claimed.token, 30) {
        Err(Error::Refused(Refusal::LeaseExpired { state, expired_at })) => {
            assert_eq!(state, SessionState::Claimed);
            assert_eq!(expired_at, T0);
        }
        other => panic!("expected the heartbeat to be refused, got {other:?}"),
    }
    match engine.close(&close_request(A, "done", "done", Some(&claimed.token))) {
        Err(Error::Refused(Refusal::LeaseExpired { .. })) => {}
        other => panic!("expected the close to be refused, got {other:?}"),
    }

    let session = engine.session(A).expect("session");
    assert_eq!(
        session.state,
        SessionState::Claimed,
        "no sweep ran, no row moved"
    );
    assert_eq!(session.lease_expires_at, Some(T0));
    assert_eq!(session.receipt, None);
    assert_eq!(
        engine.tick().expect("ticks").expired(),
        1,
        "and the sweep still can"
    );
}

#[test]
fn a_stale_write_does_not_overwrite_a_newer_claim() {
    // Straight at the store: a writer holding a row it read earlier must not be able to write it back
    // once somebody else has claimed. This is the compare-and-swap itself, without the engine's help.
    let fixture = Fixture::new();
    let engine = fixture.enqueued(A);
    let a = engine.claim(A, "sparky", 0).expect("A claims");
    let stale = fixture
        .store
        .session_by_story(A)
        .expect("reads")
        .expect("a row");

    fixture.clock.advance(60);
    engine.tick().expect("expires");
    let b = engine.claim(A, "tars", 30).expect("B claims");

    let mut stale = stale;
    stale.heartbeat_at = Some(T0);
    stale.updated_at = T0;
    assert!(
        !fixture
            .store
            .save_if(&stale, SessionState::Claimed, a.attempt)
            .expect("the store answers"),
        "a stale snapshot must not be written back"
    );

    let row = fixture
        .store
        .session_by_story(A)
        .expect("reads")
        .expect("a row");
    assert_eq!(row.claimed_by.as_deref(), Some("tars"));
    assert_eq!(row.attempt, 2);
    assert_eq!(row, engine.session(A).expect("session"));
    assert_eq!(b.token.attempt, 2);
    assert_ne!(a.token.attempt, b.token.attempt);
}

#[test]
fn the_sweep_only_expires_a_lease_that_has_actually_lapsed() {
    // Three properties of the expiry write, all at the store, because they are all about the predicate
    // the SQL carries rather than about anything the engine decides beforehand.
    let fixture = Fixture::new();
    let engine = fixture.enqueued(A);
    let claimed = engine.claim(A, "sparky", 30).expect("claims");
    let snapshot = fixture
        .store
        .session_by_story(A)
        .expect("reads")
        .expect("a row");
    let mut expired = snapshot.clone();
    expired.state = SessionState::Pending;
    expired.claimed_by = None;
    expired.lease_expires_at = None;

    // Not yet lapsed: the write is refused even though the sweep believes it has a stale row.
    assert!(
        !fixture
            .store
            .expire_if(&expired, SessionState::Claimed, snapshot.attempt, T0)
            .expect("the store answers"),
        "a lease that has not lapsed cannot be swept"
    );
    assert_eq!(
        engine.session(A).expect("session").state,
        SessionState::Claimed,
        "and the row is untouched"
    );

    // Lapsed: the write lands once.
    fixture.clock.advance(30 * 60 + 1);
    assert!(
        fixture
            .store
            .expire_if(
                &expired,
                SessionState::Claimed,
                snapshot.attempt,
                fixture.clock.now()
            )
            .expect("the store answers"),
        "the first sweep takes the row"
    );
    // A second sweep holding the same snapshot — another process that read before the first wrote —
    // must not write it again: the row is no longer claimed at that attempt.
    assert!(
        !fixture
            .store
            .expire_if(
                &expired,
                SessionState::Claimed,
                snapshot.attempt,
                fixture.clock.now()
            )
            .expect("the store answers"),
        "the second sweep is skipped, so its transition is never appended"
    );
    assert_eq!(
        engine.session(A).expect("session").state,
        SessionState::Pending
    );
    assert_eq!(claimed.token.attempt, snapshot.attempt);
}

// --- 6. the outbox -----------------------------------------------------------

// ported: probe_loop_state.py::results["outbox_idempotent"], results["outbox_claim"],
// results["outbox_mark"]
#[test]
fn the_outbox_is_idempotent_and_delivers() {
    let fixture = Fixture::new();
    let engine = fixture.enqueued(A);
    let first = engine
        .outbox_add(
            "room_receipt",
            "story-a:receipt",
            r#"{"text":"probe"}"#,
            None,
            Some(A),
        )
        .expect("adds");
    let second = engine
        .outbox_add(
            "room_receipt",
            "story-a:receipt",
            r#"{"text":"probe"}"#,
            None,
            None,
        )
        .expect("adds again");
    assert!(first, "the first add creates");
    assert!(!second, "the second is the same message");

    let claimed = engine.outbox_claim(5).expect("claims");
    assert_eq!(claimed.len(), 1);
    assert_eq!(claimed[0].state, OutboxState::Sending);
    assert_eq!(claimed[0].attempts, 1);
    assert_eq!(engine.outbox_claim(5).expect("claims again").len(), 0);

    engine
        .outbox_mark("story-a:receipt", OutboxState::Delivered, None)
        .expect("marks");
    let row = fixture
        .store
        .outbox("story-a:receipt")
        .expect("row")
        .expect("a row");
    assert_eq!(row.state, OutboxState::Delivered);
    assert_eq!(row.delivered_at, Some(T0));

    match engine.outbox_mark("no-such-key", OutboxState::Delivered, None) {
        Err(Error::Refused(Refusal::MissingOutbox { key })) => assert_eq!(key, "no-such-key"),
        other => panic!("expected a missing-outbox refusal, got {other:?}"),
    }
}

#[test]
fn a_failed_message_is_held_for_another_attempt() {
    let fixture = Fixture::new();
    let engine = fixture.enqueued(A);
    engine
        .outbox_add("room_receipt", "k", "{}", None, Some(A))
        .expect("adds");
    engine.outbox_claim(5).expect("claims");
    engine
        .outbox_mark("k", OutboxState::Retained, Some("transport refused"))
        .expect("retains");
    assert_eq!(
        engine.outbox_claim(5).expect("too early").len(),
        0,
        "a retained message waits five minutes"
    );
    fixture.clock.advance(301);
    assert_eq!(engine.outbox_claim(5).expect("due again").len(), 1);
}

// --- 7. redirect, reopen, and three strikes ---------------------------------

#[test]
fn a_redirect_needs_guidance_and_a_turn_to_redirect() {
    let fixture = Fixture::new();
    let engine = fixture.enqueued(A);
    match engine.redirect(&redirect_request(A, "", "work")) {
        Err(Error::Refused(Refusal::RedirectRequiresGuidance)) => {}
        other => panic!("expected a guidance refusal, got {other:?}"),
    }
    match engine.redirect(&redirect_request(A, "do it again", "work")) {
        Err(Error::Refused(Refusal::NoTurnToRedirect { state })) => {
            assert_eq!(state, SessionState::Pending);
        }
        other => panic!("expected nothing to redirect, got {other:?}"),
    }
}

#[test]
fn a_redirect_reuses_the_session_and_counts_turns() {
    let fixture = Fixture::new();
    let engine = fixture.enqueued(A);
    let claimed = engine.claim(A, "sparky", 30).expect("claims");
    engine.start(A, &claimed.token, "").expect("starts");

    let outcome = engine
        .redirect(&redirect_request(A, "the tests do not run", "work"))
        .expect("redirects");
    assert_eq!(
        outcome,
        story_session_lease::Redirected::Reused {
            session: engine.session(A).expect("session").session_id,
            turn: 2,
            max_turns: 3,
        }
    );
    let session = engine.session(A).expect("session");
    assert_eq!(session.state, SessionState::Pending);
    assert_eq!(session.claimed_by, None);
    assert_eq!(session.guidance.as_deref(), Some("the tests do not run"));
    assert_eq!(
        fixture.queue.workflow_state(A).expect("queue"),
        Some("Ready".to_owned())
    );
}

#[test]
fn three_strikes_hands_the_story_to_research() {
    let fixture = Fixture::new();
    let engine = fixture.enqueued(A);
    for turn in 0..3 {
        let claimed = engine.claim(A, "sparky", 30).expect("claims");
        engine.start(A, &claimed.token, "").expect("starts");
        if turn < 2 {
            engine
                .redirect(&redirect_request(A, "still wrong", "work"))
                .expect("redirects");
        }
    }
    let outcome = engine
        .redirect(&redirect_request(A, "still wrong", "work"))
        .expect("escalates");
    assert_eq!(
        outcome,
        story_session_lease::Redirected::Escalated {
            to: story_session_lease::ESCALATION_TARGET.to_owned(),
            turns: 3,
        }
    );
    let session = engine.session(A).expect("session");
    assert_eq!(session.state, SessionState::HandedOff);
    assert_eq!(session.closure_reason.as_deref(), Some("redirect-limit"));
    assert_eq!(
        session.closure_target.as_deref(),
        Some(story_session_lease::ESCALATION_TARGET)
    );
    assert!(
        session.receipt_digest.is_some(),
        "an escalation is a closure"
    );
    assert_eq!(
        fixture.queue.workflow_state(A).expect("queue"),
        Some("Assigned".to_owned())
    );
}

#[test]
fn turns_spent_on_infrastructure_go_to_the_dead_letter_queue() {
    // A worker that never got to work has not missed three times; sending that to research asks for a
    // study of a fault nobody there can see.
    let fixture = Fixture::new();
    let engine = fixture.enqueued(A);
    for _ in 0..3 {
        let claimed = engine.claim(A, "sparky", 30).expect("claims");
        engine.start(A, &claimed.token, "").expect("starts");
        engine
            .redirect(&redirect_request(A, "capacity refused", "infra"))
            .expect("redirects");
    }
    let session = engine.session(A).expect("session");
    assert_eq!(session.state, SessionState::HandedOff);
    assert_eq!(
        session.closure_target.as_deref(),
        Some(story_session_lease::DEAD_LETTER_TARGET)
    );
    let writes = fixture.queue.writes();
    assert!(
        writes.iter().any(|(_, state, _)| state == "dead-letter"),
        "{writes:?}"
    );
}

#[test]
fn a_reopen_returns_review_work_to_the_queue_and_clears_the_closure() {
    let fixture = Fixture::new();
    let engine = fixture.enqueued(A);
    let claimed = engine.claim(A, "sparky", 30).expect("claims");
    engine.start(A, &claimed.token, "").expect("starts");
    engine
        .close(&CloseRequest {
            story_id: A,
            state: "handed-off",
            reason: "worker-returned",
            external_ref: "pr-1",
            target: "review",
            note: "",
            token: Some(&claimed.token),
        })
        .expect("hands off");

    let outcome = engine
        .reopen(&redirect_request(A, "one more pass", "work"))
        .expect("reopens");
    assert!(matches!(
        outcome,
        story_session_lease::Redirected::Reused { turn: 2, .. }
    ));
    let session = engine.session(A).expect("session");
    assert_eq!(session.state, SessionState::Pending);
    assert_eq!(session.closure_reason, None);
    assert_eq!(session.closure_target, None);
    assert_eq!(
        session.receipt, None,
        "the previous receipt belongs to the previous turn"
    );
    assert_eq!(session.attempt, 2);
}

#[test]
fn a_reopen_of_work_closed_somewhere_else_is_refused() {
    let fixture = Fixture::new();
    let engine = fixture.enqueued(A);
    let claimed = engine.claim(A, "sparky", 30).expect("claims");
    engine
        .close(&close_request(A, "done", "completed", Some(&claimed.token)))
        .expect("closes");
    match engine.reopen(&redirect_request(A, "again", "work")) {
        Err(Error::Refused(Refusal::ClosedForTarget { target })) => assert_eq!(target, None),
        other => panic!("expected a closed-for-target refusal, got {other:?}"),
    }
}

// --- the invariants the probe cannot reach ----------------------------------

/// One winner, however many claimers. The lease is what makes a story single-owner, and the whole
/// point of the conditional claim is that the answer does not depend on how the callers were timed.
///
/// Each claimer asks the factory for its own handle *before* the barrier, so whatever a handle costs
/// to set up is paid before the race starts: what races is the claim, not the constructor.
fn race(claimers: usize, make: impl Fn() -> Arc<dyn LeaseStore> + Sync) -> (usize, usize) {
    let clock = Arc::new(ManualClock::at(T0));
    let barrier = Arc::new(Barrier::new(claimers));
    let mut handles = Vec::new();
    for index in 0..claimers {
        let store = make();
        let clock = Arc::clone(&clock);
        let barrier = Arc::clone(&barrier);
        handles.push(std::thread::spawn(move || {
            let profile = Profile::default_profile();
            let queue = NullQueue;
            let engine =
                LeaseEngine::new(store.as_ref(), clock.as_ref(), &profile, &queue, "racer");
            barrier.wait();
            engine.claim(A, &format!("worker-{index}"), 30).is_ok()
        }));
    }
    let mut winners = 0;
    let mut refused = 0;
    for handle in handles {
        if handle.join().expect("the thread did not panic") {
            winners += 1;
        } else {
            refused += 1;
        }
    }
    (winners, refused)
}

#[test]
fn the_memory_store_yields_exactly_one_winner() {
    let store: Arc<dyn LeaseStore> = Arc::new(MemoryStore::new());
    let clock = ManualClock::at(T0);
    let profile = Profile::default_profile();
    let queue = NullQueue;
    LeaseEngine::new(store.as_ref(), &clock, &profile, &queue, "alice")
        .enqueue(A, "worker/loop@abc123", "", "")
        .expect("enqueues");

    assert_eq!(race(16, || Arc::clone(&store)), (1, 15));
    let session = store
        .session_by_story(A)
        .expect("reads")
        .expect("a session");
    assert_eq!(session.attempt, 1, "one claim, not sixteen");
}

#[test]
fn the_sqlite_store_yields_exactly_one_winner() {
    let path = temp_path("race");
    {
        let store = SqliteStore::open(&path).expect("opens");
        let clock = ManualClock::at(T0);
        let profile = Profile::default_profile();
        let queue = NullQueue;
        LeaseEngine::new(&store, &clock, &profile, &queue, "alice")
            .enqueue(A, "worker/loop@abc123", "", "")
            .expect("enqueues");
    }

    // A handle per claimer: two processes claiming at once is what the store has to survive, and it is
    // what gives this test teeth. A single shared handle would only prove that a mutex works.
    assert_eq!(
        race(16, || Arc::new(SqliteStore::open(&path).expect("opens"))
            as Arc<dyn LeaseStore>),
        (1, 15)
    );

    let store = SqliteStore::open(&path).expect("reopens");
    let session = store
        .session_by_story(A)
        .expect("reads")
        .expect("a session");
    assert_eq!(session.state, SessionState::Claimed);
    assert_eq!(session.attempt, 1, "one claim, not sixteen");
    let _ = std::fs::remove_file(&path);
}

// --- the compare-and-swap, on the store where it is SQL -------------------

#[test]
fn the_sqlite_store_refuses_a_stale_write() {
    // Two handles on one file: the first reads a row, the second moves it on, and the first must not be
    // able to write its snapshot back. This is the predicate in the `UPDATE`, not a lock above it.
    let path = temp_path("cas-stale");
    let writer = SqliteStore::open(&path).expect("opens");
    let other = SqliteStore::open(&path).expect("opens");
    let clock = ManualClock::at(T0);
    let profile = Profile::default_profile();
    let queue = NullQueue;
    {
        let engine = LeaseEngine::new(&writer, &clock, &profile, &queue, "alice");
        engine
            .enqueue(A, "worker/loop@abc123", "", "")
            .expect("enqueues");
        engine.claim(A, "sparky", 0).expect("A claims");
    }
    let snapshot = writer.session_by_story(A).expect("reads").expect("a row");
    assert_eq!(snapshot.attempt, 1);

    clock.advance(60);
    {
        let engine = LeaseEngine::new(&other, &clock, &profile, &queue, "alice");
        engine.tick().expect("expires A's lease");
        engine.claim(A, "tars", 30).expect("B claims");
    }

    let mut stale = snapshot.clone();
    stale.heartbeat_at = Some(T0);
    stale.updated_at = T0;
    assert!(
        !writer
            .save_if(&stale, SessionState::Claimed, snapshot.attempt)
            .expect("the store answers"),
        "a stale snapshot must affect no row"
    );
    let row = writer.session_by_story(A).expect("reads").expect("a row");
    assert_eq!(row.claimed_by.as_deref(), Some("tars"));
    assert_eq!(row.attempt, 2);
    assert_eq!(row.heartbeat_at, Some(T0.plus_seconds(60)));

    // The same write with the values the row actually carries does apply, so the refusal above is the
    // predicate and not a broken statement.
    let mut current = row.clone();
    current.last_error = Some("written through the current values".to_owned());
    assert!(
        writer
            .save_if(&current, SessionState::Claimed, current.attempt)
            .expect("the store answers")
    );
    assert_eq!(
        writer
            .session_by_story(A)
            .expect("reads")
            .expect("a row")
            .last_error
            .as_deref(),
        Some("written through the current values")
    );
    let _ = std::fs::remove_file(&path);
}

#[test]
fn the_sqlite_store_only_expires_a_lease_that_has_lapsed() {
    let path = temp_path("cas-expire");
    let store = SqliteStore::open(&path).expect("opens");
    let clock = ManualClock::at(T0);
    let profile = Profile::default_profile();
    let queue = NullQueue;
    let engine = LeaseEngine::new(&store, &clock, &profile, &queue, "alice");
    engine
        .enqueue(A, "worker/loop@abc123", "", "")
        .expect("enqueues");
    engine.claim(A, "sparky", 30).expect("claims");
    let snapshot = store.session_by_story(A).expect("reads").expect("a row");
    let mut expired = snapshot.clone();
    expired.state = SessionState::Pending;
    expired.claimed_by = None;
    expired.lease_expires_at = None;

    assert!(
        !store
            .expire_if(&expired, SessionState::Claimed, snapshot.attempt, T0)
            .expect("the store answers"),
        "the lease has not lapsed"
    );
    clock.advance(30 * 60 + 1);
    assert!(
        store
            .expire_if(
                &expired,
                SessionState::Claimed,
                snapshot.attempt,
                clock.now()
            )
            .expect("the store answers"),
        "the first sweep takes the row"
    );
    assert!(
        !store
            .expire_if(
                &expired,
                SessionState::Claimed,
                snapshot.attempt,
                clock.now()
            )
            .expect("the store answers"),
        "a second sweep holding the same snapshot writes nothing"
    );
    assert_eq!(
        engine.session(A).expect("session").state,
        SessionState::Pending
    );
    // Two entries — the enqueue and the claim. The store moves rows; the engine writes the log, and
    // this test drives the store directly, which is why the expiry adds no entry of its own.
    assert_eq!(store.transitions(A, 100).expect("history").len(), 2);
    let _ = std::fs::remove_file(&path);
}

#[test]
fn a_stale_sweep_cannot_expire_a_session_that_started_after_it_read() {
    // The state predicate, on its own: the attempt is unchanged and the lease has lapsed, so nothing but
    // the state the write expects separates the sweep's snapshot from the live row. Without it, a sweep
    // would drag a running session back to pending.
    let path = temp_path("cas-state");
    let store = SqliteStore::open(&path).expect("opens");
    let clock = ManualClock::at(T0);
    let profile = Profile::default_profile();
    let engine = LeaseEngine::new(&store, &clock, &profile, &NullQueue, "alice");
    engine
        .enqueue(A, "worker/loop@abc123", "", "")
        .expect("enqueues");
    let claimed = engine.claim(A, "sparky", 30).expect("claims");
    let snapshot = store.session_by_story(A).expect("reads").expect("a row");
    assert_eq!(snapshot.state, SessionState::Claimed);

    clock.advance(60);
    engine.start(A, &claimed.token, "working").expect("starts");
    clock.advance(30 * 60);

    let live = store.session_by_story(A).expect("reads").expect("a row");
    assert_eq!(live.state, SessionState::Running);
    assert_eq!(live.attempt, snapshot.attempt, "the attempt is unchanged");
    assert!(
        live.lease_expires_at
            .is_some_and(|expires| expires < clock.now()),
        "and the lease has lapsed, so the lease predicate alone would allow the write"
    );

    let mut expired = snapshot.clone();
    expired.state = SessionState::Pending;
    expired.claimed_by = None;
    expired.lease_expires_at = None;
    assert!(
        !store
            .expire_if(
                &expired,
                SessionState::Claimed,
                snapshot.attempt,
                clock.now()
            )
            .expect("the store answers"),
        "a sweep holding the claimed snapshot cannot expire the running row"
    );
    assert_eq!(
        store
            .session_by_story(A)
            .expect("reads")
            .expect("a row")
            .state,
        SessionState::Running
    );
    let _ = std::fs::remove_file(&path);
}

#[test]
fn a_stale_sweep_cannot_expire_a_later_claim() {
    // The attempt is load-bearing on its own. Here the lease predicate cannot save the new owner: its
    // zero-minute lease has already lapsed by the time the stale sweep writes, so the only thing that
    // separates the sweep's snapshot from the live row is the attempt it carries.
    let path = temp_path("cas-attempt");
    let store = SqliteStore::open(&path).expect("opens");
    let clock = ManualClock::at(T0);
    let profile = Profile::default_profile();
    let engine = LeaseEngine::new(&store, &clock, &profile, &NullQueue, "alice");
    engine
        .enqueue(A, "worker/loop@abc123", "", "")
        .expect("enqueues");
    engine.claim(A, "sparky", 0).expect("A claims");
    let stale = store.session_by_story(A).expect("reads").expect("a row");
    assert_eq!(stale.attempt, 1);

    clock.advance(1);
    engine.tick().expect("expires A");
    engine
        .claim(A, "tars", 0)
        .expect("B claims, with a lease that lapses at once");
    clock.advance(1);

    let live = store.session_by_story(A).expect("reads").expect("a row");
    assert_eq!(live.attempt, 2);
    assert_eq!(live.claimed_by.as_deref(), Some("tars"));
    assert!(
        live.lease_expires_at
            .is_some_and(|expires| expires < clock.now()),
        "B's lease has lapsed too, so the lease predicate alone would allow the write"
    );

    let mut expired = stale.clone();
    expired.state = SessionState::Pending;
    expired.claimed_by = None;
    expired.lease_expires_at = None;
    assert!(
        !store
            .expire_if(&expired, SessionState::Claimed, stale.attempt, clock.now())
            .expect("the store answers"),
        "a sweep holding attempt 1 cannot expire attempt 2"
    );
    assert_eq!(
        store
            .session_by_story(A)
            .expect("reads")
            .expect("a row")
            .claimed_by
            .as_deref(),
        Some("tars")
    );
    let _ = std::fs::remove_file(&path);
}

#[test]
fn two_sweeps_that_read_before_either_writes_expire_the_lease_once() {
    // The race, deterministic: both handles read the same expired row, then both try to write it. This is
    // the only shape in which the predicate is actually exercised — a thread that reads after the other
    // has written is not racing, it is just late — and it is what the engine-level test below cannot
    // guarantee on its own.
    let path = temp_path("cas-read-then-write");
    let clock = ManualClock::at(T0);
    {
        let store = SqliteStore::open(&path).expect("opens");
        let profile = Profile::default_profile();
        let engine = LeaseEngine::new(&store, &clock, &profile, &NullQueue, "alice");
        engine
            .enqueue(A, "worker/loop@abc123", "", "")
            .expect("enqueues");
        engine.claim(A, "sparky", 0).expect("claims");
    }
    clock.advance(1);
    let now = clock.now();

    let barrier = Arc::new(Barrier::new(2));
    let mut handles = Vec::new();
    for _ in 0..2 {
        let path = path.clone();
        let barrier = Arc::clone(&barrier);
        handles.push(std::thread::spawn(move || {
            let store = SqliteStore::open(&path).expect("opens");
            let stale = store.working_with_expired_lease(now).expect("reads");
            assert_eq!(stale.len(), 1, "both sweeps see the expired row");
            let session = stale.into_iter().next().expect("a row");
            let mut expired = session.clone();
            expired.state = SessionState::Pending;
            expired.claimed_by = None;
            expired.lease_expires_at = None;
            barrier.wait();
            store
                .expire_if(&expired, session.state, session.attempt, now)
                .expect("the store answers")
        }));
    }
    let applied: Vec<bool> = handles
        .into_iter()
        .map(|handle| handle.join().expect("the thread did not panic"))
        .collect();
    assert_eq!(
        applied.iter().filter(|won| **won).count(),
        1,
        "exactly one of two holders of the same snapshot writes: {applied:?}"
    );

    let store = SqliteStore::open(&path).expect("reopens");
    assert_eq!(
        store
            .session_by_story(A)
            .expect("reads")
            .expect("a row")
            .state,
        SessionState::Pending
    );
    let _ = std::fs::remove_file(&path);
}

#[test]
fn two_sweeps_racing_on_sqlite_expire_a_lease_once() {
    // Two processes sweeping at the same instant: one expiry, one transition. The loser reads the same
    // stale row and must not write it, because the write carries state, attempt and the lease condition.
    let path = temp_path("cas-sweep");
    let clock = Arc::new(ManualClock::at(T0));
    {
        let store = SqliteStore::open(&path).expect("opens");
        let profile = Profile::default_profile();
        let queue = NullQueue;
        let engine = LeaseEngine::new(&store, clock.as_ref(), &profile, &queue, "alice");
        engine
            .enqueue(A, "worker/loop@abc123", "", "")
            .expect("enqueues");
        engine.claim(A, "sparky", 0).expect("claims");
    }
    clock.advance(1);

    let barrier = Arc::new(Barrier::new(2));
    let mut handles = Vec::new();
    for _ in 0..2 {
        let path = path.clone();
        let clock = Arc::clone(&clock);
        let barrier = Arc::clone(&barrier);
        handles.push(std::thread::spawn(move || {
            let store = SqliteStore::open(&path).expect("opens");
            let profile = Profile::default_profile();
            let queue = NullQueue;
            let engine = LeaseEngine::new(&store, clock.as_ref(), &profile, &queue, "sweeper");
            barrier.wait();
            engine.tick().expect("ticks")
        }));
    }
    let mut expired = 0;
    for handle in handles {
        let tick = handle.join().expect("the thread did not panic");
        expired += tick.expired();
        assert!(
            tick.requeued.is_empty(),
            "no story record, nothing to requeue"
        );
    }
    assert_eq!(expired, 1, "exactly one sweep reports the expiry");

    let store = SqliteStore::open(&path).expect("reopens");
    let expiries = store
        .transitions(A, 100)
        .expect("history")
        .into_iter()
        .filter(|t| t.from_state == "claimed" && t.to_state == "pending")
        .count();
    assert_eq!(expiries, 1, "and exactly one transition was appended");
    let _ = std::fs::remove_file(&path);
}

#[test]
fn a_sqlite_session_survives_a_restart() {
    let path = temp_path("restart");
    let session_id;
    let receipt;
    {
        let store = SqliteStore::open(&path).expect("opens");
        let clock = ManualClock::at(T0);
        let queue = MemoryQueue::new();
        queue.seed(A, "Running");
        let profile = Profile::default_profile();
        let engine = LeaseEngine::new(&store, &clock, &profile, &queue, "alice");
        let enqueued = engine
            .enqueue(A, "worker/loop@abc123", "", "payload")
            .expect("enqueues");
        let claimed = engine.claim(A, "sparky", 30).expect("claims");
        engine.start(A, &claimed.token, "working").expect("starts");
        engine.heartbeat(A, &claimed.token, 60).expect("heartbeats");
        let closed = engine
            .close(&CloseRequest {
                story_id: A,
                state: "done",
                reason: "completed",
                external_ref: "TASK-1",
                target: "",
                note: "survives",
                token: Some(&claimed.token),
            })
            .expect("closes");
        engine
            .outbox_add("room_receipt", "story-a:receipt", "{}", None, Some(A))
            .expect("adds");
        session_id = enqueued.session;
        receipt = closed.receipt;
    }

    // A new handle on the same file: nothing carried over in memory.
    let store = SqliteStore::open(&path).expect("reopens");
    let session = store
        .session_by_story(A)
        .expect("reads")
        .expect("a session");
    assert_eq!(session.session_id, session_id);
    assert_eq!(session.state, SessionState::Done);
    assert_eq!(session.attempt, 1);
    assert_eq!(session.closure_reason.as_deref(), Some("completed"));
    assert_eq!(session.external_ref.as_deref(), Some("TASK-1"));
    assert_eq!(session.receipt_digest.as_deref(), Some(receipt.as_str()));
    assert_eq!(session.payload, "payload");

    let document = session.receipt.expect("a receipt");
    let value = canonical_json::from_json(&document).expect("json");
    assert_eq!(
        canonical_json::canonical_sha256(&value).expect("digests"),
        receipt
    );

    let transitions = store.transitions(A, 100).expect("history");
    assert_eq!(
        transitions
            .iter()
            .map(|t| (t.from_state.as_str(), t.to_state.as_str()))
            .collect::<Vec<_>>(),
        vec![
            ("", "pending"),
            ("pending", "claimed"),
            ("claimed", "running"),
            ("running", "done"),
        ]
    );
    let outbox = store
        .outbox("story-a:receipt")
        .expect("reads")
        .expect("a row");
    assert_eq!(outbox.state, OutboxState::Pending);
    let _ = std::fs::remove_file(&path);
}

#[test]
fn a_stored_state_this_build_does_not_know_is_an_error() {
    // Decoding an unknown state as `pending` would hand a row back to the queue on the strength of a
    // guess. The store refuses instead.
    let path = temp_path("unknown-state");
    {
        let store = SqliteStore::open(&path).expect("opens");
        let clock = ManualClock::at(T0);
        let profile = Profile::default_profile();
        let queue = NullQueue;
        LeaseEngine::new(&store, &clock, &profile, &queue, "alice")
            .enqueue(A, "worker/loop@abc123", "", "")
            .expect("enqueues");
    }
    {
        let connection = rusqlite::Connection::open(&path).expect("opens");
        connection
            .execute(
                "UPDATE sessions SET state = 'teleported' WHERE story_id = ?1",
                [A],
            )
            .expect("writes a state this build does not know");
    }
    let store = SqliteStore::open(&path).expect("reopens");
    let error = store
        .session_by_story(A)
        .expect_err("an unknown state is an error");
    assert!(
        error.to_string().contains("teleported"),
        "the error names the state it could not read: {error}"
    );
    let _ = std::fs::remove_file(&path);
}

#[test]
fn the_transition_log_is_append_only() {
    // The log is evidence: nothing in the store's surface can change a row it already wrote. This test
    // asserts the property the trait promises, and it stays honest because `LeaseStore` offers no
    // update or delete for a transition at all — the assertion is on behaviour, not on a comment.
    let fixture = Fixture::new();
    let engine = fixture.enqueued(A);
    let claimed = engine.claim(A, "sparky", 30).expect("claims");
    engine.start(A, &claimed.token, "").expect("starts");
    let first = engine.history(A, 100).expect("history");
    engine.heartbeat(A, &claimed.token, 30).expect("heartbeats");
    engine
        .start(A, &claimed.token, "")
        .expect_err("start is refused from running");
    let second = engine.history(A, 100).expect("history");
    assert_eq!(second, first, "a refusal writes nothing");
    assert_eq!(
        second.iter().map(|t| t.seq).collect::<Vec<_>>(),
        vec![1, 2, 3],
        "sequence numbers are dense and increasing"
    );
}

fn temp_path(label: &str) -> std::path::PathBuf {
    let directory = std::path::Path::new(env!("CARGO_TARGET_TMPDIR"));
    std::fs::create_dir_all(directory).expect("creates the temp directory");
    directory.join(format!("lease-{label}-{}.sqlite", std::process::id()))
}
