//! The two mechanisms used together, and the fact that they stay out of each other's way.
//!
//! An agent's pass over the faults it can see reads like this: if the pair is cooling down, answer
//! from the decision already made; otherwise make the decision, cache it, and arm the cooldown. The
//! cache and the cooldown are separate values because they answer separate questions - "what did I
//! decide" and "may I act yet" - and neither is derived from the other. A cached decision is not
//! permission to act, and a cooldown record is not a decision.
//!
//! The cases below show the intended wiring and then try to break it: an eviction from the cache
//! must not end a cooldown, and arming a cooldown must not touch the cache.

use std::time::Duration;

use decision_cache_hysteresis::{DecisionCache, Hysteresis, Instant, TestClock};

const COOLDOWN: Duration = Duration::from_secs(60);
const SUBJECT: &str = "subject-7";

/// A decision that was answered in no round at all.
const NO_DECISION: u32 = 0;

/// One agent pass over a set of `(subject, fault)` observations.
struct Agent {
    cache: DecisionCache<String, u32>,
    hysteresis: Hysteresis,
    round: u32,
    decisions: u32,
}

impl Agent {
    fn new(bound: usize) -> Self {
        Self {
            cache: DecisionCache::new(bound),
            hysteresis: Hysteresis::new(COOLDOWN, 16).expect("a usable cooldown"),
            round: 0,
            decisions: 0,
        }
    }

    /// The round in which the decision for `(subject, fault)` was made, or [`NO_DECISION`] when the
    /// pair is cooling down and no decision for it is held.
    fn observe(&mut self, clock: &TestClock, subject: &str, fault: &str) -> u32 {
        let key = format!("{subject}/{fault}");
        if self
            .hysteresis
            .is_action_suppressed_by_hysteresis(clock, subject, fault)
        {
            return match self.cache.get(&key) {
                Some(round) => *round,
                None => NO_DECISION,
            };
        }
        self.round += 1;
        self.decisions += 1;
        let decision = self.round;
        self.cache.put(key, decision);
        self.hysteresis.record_action(clock, subject, fault);
        decision
    }
}

fn clock() -> TestClock {
    TestClock::from_duration(Duration::ZERO)
}

#[test]
fn a_pair_is_answered_once_and_reused_inside_its_cooldown() {
    let clock = clock();
    let mut agent = Agent::new(4);
    let mut answers = Vec::new();
    for tick in 0..10 {
        clock.set(Instant::from_duration(Duration::from_secs(tick)));
        answers.push(agent.observe(&clock, SUBJECT, "fault:a"));
    }
    assert!(
        answers.iter().all(|answer| *answer == 1),
        "every pass inside the cooldown should reuse the decision made in round 1"
    );
    assert_eq!(agent.decisions, 1);
}

#[test]
fn a_different_fault_is_answered_while_the_first_is_cooling_down() {
    let clock = clock();
    let mut agent = Agent::new(4);
    assert_eq!(agent.observe(&clock, SUBJECT, "fault:a"), 1);
    clock.advance(Duration::from_secs(1));
    assert_eq!(
        agent.observe(&clock, SUBJECT, "fault:b"),
        2,
        "the second fault class must get its own decision, not the first one's"
    );
    assert_eq!(agent.decisions, 2);
    assert_eq!(agent.cache.len(), 2);
}

#[test]
fn an_evicted_decision_does_not_end_a_cooldown() {
    // The cache holds one decision, so the second pair pushes the first one out. The cooldown for
    // the first pair is not the cache's business and must survive the eviction.
    let clock = clock();
    let mut agent = Agent::new(1);
    assert_eq!(agent.observe(&clock, SUBJECT, "fault:a"), 1);
    assert_eq!(agent.observe(&clock, SUBJECT, "fault:b"), 2);
    assert_eq!(agent.cache.len(), 1);

    assert!(
        agent
            .hysteresis
            .is_action_suppressed_by_hysteresis(&clock, SUBJECT, "fault:a"),
        "an eviction from the cache must not release the cooldown"
    );
    assert_eq!(
        agent.observe(&clock, SUBJECT, "fault:a"),
        NO_DECISION,
        "the decision is gone but the pair is still suppressed, and the agent says so"
    );
    assert_eq!(agent.decisions, 2, "no action was taken while suppressed");
}

#[test]
fn arming_a_cooldown_leaves_the_cache_untouched() {
    let clock = clock();
    let mut agent = Agent::new(4);
    agent.observe(&clock, SUBJECT, "fault:a");
    let before = agent.cache.len();
    agent.hysteresis.record_action(&clock, SUBJECT, "fault:b");
    assert_eq!(agent.cache.len(), before);
    assert_eq!(agent.cache.get(&format!("{SUBJECT}/fault:b")), None);
    assert_eq!(agent.decisions, 1);
}

#[test]
fn the_decision_is_made_again_once_the_cooldown_lapses() {
    let clock = clock();
    let mut agent = Agent::new(4);
    assert_eq!(agent.observe(&clock, SUBJECT, "fault:a"), 1);
    clock.advance(COOLDOWN - Duration::from_nanos(1));
    assert_eq!(agent.observe(&clock, SUBJECT, "fault:a"), 1);
    clock.advance(Duration::from_nanos(1));
    assert_eq!(
        agent.observe(&clock, SUBJECT, "fault:a"),
        2,
        "the cooldown elapsed, so the pair is answered again"
    );
    assert_eq!(agent.decisions, 2);
    assert_eq!(agent.cache.len(), 1);
}
