//! The retry loop: what earns another attempt, what does not, and what the waits are.
//!
//! Ported from the reference's `tests/test_fanout.py::TestFanOut`. The reference is a coroutine that
//! awaits its sleeps; this port calls a [`Sleeper`] seam, so the same shapes run here with the waits
//! recorded instead of taken. The one property the seam buys is at the bottom of the file: a policy
//! whose delay is an hour finishes a test instantly, which a crate that slept could not do.

use std::cell::Cell;
use std::collections::BTreeMap;
use std::rc::Rc;

use fanout_ledger::{
    BackendWriter, Backoff, Delay, DoublingBackoff, Failure, Markers, Refusal, RetryPolicy,
    Sleeper, Stage, SubmissionStatus, Target, WriterSource, fan_out,
};

type Each = Box<dyn FnMut(&Target, &String) -> Result<String, Failure>>;

struct FnWriter(Each);

impl BackendWriter<String> for FnWriter {
    fn write(&mut self, target: &Target, payload: &String) -> Result<String, Failure> {
        (self.0)(target, payload)
    }
}

/// Writers by target, the calls each was asked for, and the order they were asked in.
#[derive(Default)]
struct Writers {
    each: BTreeMap<String, FnWriter>,
    unavailable: BTreeMap<String, Vec<Failure>>,
    calls: BTreeMap<String, u32>,
    order: Vec<String>,
}

impl Writers {
    fn new() -> Self {
        Self::default()
    }

    fn with(
        mut self,
        name: &str,
        write: impl FnMut(&Target, &String) -> Result<String, Failure> + 'static,
    ) -> Self {
        self.each.insert(name.to_owned(), FnWriter(Box::new(write)));
        self
    }

    fn accepts(self, name: &str, url: &'static str) -> Self {
        self.with(name, move |_, _| Ok(url.to_owned()))
    }

    fn refuses(self, name: &str, detail: &'static str) -> Self {
        self.with(name, move |_, _| Err(Failure::permanent(detail)))
    }

    fn unavailable(mut self, name: &str, failures: Vec<Failure>) -> Self {
        self.unavailable.insert(name.to_owned(), failures);
        self
    }

    fn calls(&self, name: &str) -> u32 {
        self.calls.get(name).copied().unwrap_or(0)
    }
}

impl WriterSource<String> for Writers {
    fn writer_for(&mut self, target: &Target) -> Result<&mut dyn BackendWriter<String>, Failure> {
        let name = target.as_str();
        *self.calls.entry(name.to_owned()).or_insert(0) += 1;
        self.order.push(name.to_owned());
        if let Some(queue) = self.unavailable.get_mut(name)
            && !queue.is_empty()
        {
            return Err(queue.remove(0));
        }
        match self.each.get_mut(name) {
            Some(writer) => Ok(writer),
            None => Err(Failure::permanent(format!(
                "no writer was supplied for target {name}"
            ))),
        }
    }
}

#[derive(Default)]
struct Recorder {
    delays: Vec<u64>,
}

impl Sleeper for Recorder {
    fn sleep(&mut self, delay: Delay) {
        self.delays.push(delay.millis());
    }
}

fn target(name: &str) -> Target {
    Target::parse(name).expect("a well-formed target")
}

fn markers() -> Markers {
    Markers::new(["timeout", "timed out", "connection", "503"]).expect("a marker table")
}

fn policy(max_attempts: u32) -> RetryPolicy<DoublingBackoff> {
    RetryPolicy::new(
        max_attempts,
        DoublingBackoff::new(Delay::from_millis(20)),
        markers(),
    )
    .expect("a retry policy")
}

fn payloads(names: &[&str]) -> BTreeMap<Target, String> {
    names
        .iter()
        .map(|name| (target(name), format!("payload for {name}")))
        .collect()
}

fn code<T>(result: Result<T, Refusal>) -> &'static str {
    match result {
        Ok(_) => panic!("expected a refusal"),
        Err(refusal) => refusal.code(),
    }
}

// ported: tests/test_fanout.py::TestFanOut::test_both_targets_post
#[test]
fn both_targets_accept() {
    let mut writers = Writers::new()
        .accepts("alpha", "https://social.example/1")
        .accepts("beta", "https://forum.example/1");
    let mut sleeper = Recorder::default();

    let ledger = fan_out(
        &[target("alpha"), target("beta")],
        &payloads(&["alpha", "beta"]),
        &mut writers,
        &policy(3),
        &mut sleeper,
    )
    .expect("the fan-out is accepted");

    assert_eq!(ledger.status(), SubmissionStatus::Posted);
    let addresses: Vec<&str> = ledger
        .accepted()
        .filter_map(|row| match row.outcome() {
            fanout_ledger::Outcome::Accepted { url } => Some(url.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(
        addresses,
        ["https://social.example/1", "https://forum.example/1"]
    );
    assert!(sleeper.delays.is_empty(), "success waits for nothing");
}

// ported: tests/test_fanout.py::TestFanOut::test_one_failure_does_not_block_the_other
#[test]
fn one_refusal_does_not_block_the_other() {
    let mut writers = Writers::new()
        .accepts("alpha", "https://social.example/1")
        .refuses("beta", "the target is gone");
    let mut sleeper = Recorder::default();

    let ledger = fan_out(
        &[target("alpha"), target("beta")],
        &payloads(&["alpha", "beta"]),
        &mut writers,
        &policy(3),
        &mut sleeper,
    )
    .expect("the fan-out is accepted");

    assert_eq!(ledger.status(), SubmissionStatus::Partial);

    let alpha = ledger
        .result_for(&target("alpha"))
        .expect("a row for alpha");
    assert_eq!(alpha.outcome().label(), "accepted");
    let beta = ledger.result_for(&target("beta")).expect("a row for beta");
    assert_eq!(beta.outcome().label(), "refused");
    assert_eq!(beta.outcome().detail(), Some("the target is gone"));
    assert_eq!(beta.stage(), Some(Stage::Write));
    assert_eq!(
        writers.calls("beta"),
        1,
        "a permanent refusal is not retried"
    );
}

// ported: tests/test_fanout.py::TestFanOut::test_transient_failure_is_retried_and_succeeds
#[test]
fn a_transient_failure_is_retried_and_succeeds() {
    let attempts = Rc::new(Cell::new(0_u32));
    let counter = Rc::clone(&attempts);
    let mut writers = Writers::new().with("alpha", move |_, _| {
        counter.set(counter.get() + 1);
        if counter.get() < 3 {
            return Err(Failure::transient("connection reset"));
        }
        Ok("https://social.example/ok".to_owned())
    });
    let mut sleeper = Recorder::default();

    let ledger = fan_out(
        &[target("alpha")],
        &payloads(&["alpha"]),
        &mut writers,
        &policy(3),
        &mut sleeper,
    )
    .expect("the fan-out is accepted");

    assert_eq!(ledger.status(), SubmissionStatus::Posted);
    let row = ledger.result_for(&target("alpha")).expect("a row");
    assert_eq!(row.outcome().label(), "accepted");
    assert_eq!(attempts.get(), 3);
    assert_eq!(row.retries(), 2);
    assert_eq!(sleeper.delays, [20, 40], "the base delay, then twice it");
}

// ported: tests/test_fanout.py::TestFanOut::test_permanent_failure_is_not_retried
#[test]
fn a_permanent_failure_is_not_retried() {
    let mut writers = Writers::new().refuses("alpha", "401 unauthorized");
    let mut sleeper = Recorder::default();

    let ledger = fan_out(
        &[target("alpha")],
        &payloads(&["alpha"]),
        &mut writers,
        &policy(3),
        &mut sleeper,
    )
    .expect("the fan-out is accepted");

    assert_eq!(writers.calls("alpha"), 1);
    assert_eq!(ledger.status(), SubmissionStatus::Failed);
    assert!(
        sleeper.delays.is_empty(),
        "a permanent failure is not worth a wait"
    );
}

// ported: tests/test_fanout.py::TestFanOut::test_transient_failure_gives_up_after_max_retries
#[test]
fn an_exhausted_transient_failure_is_abandoned() {
    let mut writers = Writers::new().with("alpha", |_, _| Err(Failure::transient("503")));
    let mut sleeper = Recorder::default();

    let ledger = fan_out(
        &[target("alpha")],
        &payloads(&["alpha"]),
        &mut writers,
        &policy(3),
        &mut sleeper,
    )
    .expect("the fan-out is accepted");

    let row = ledger.result_for(&target("alpha")).expect("a row");
    assert_eq!(
        writers.calls("alpha"),
        3,
        "three attempts, not three retries"
    );
    assert_eq!(row.outcome().label(), "abandoned");
    assert_eq!(row.attempts(), 3);
    assert_eq!(row.retries(), 2);
    assert_eq!(sleeper.delays, [20, 40], "no wait after the last attempt");
    assert_eq!(ledger.status(), SubmissionStatus::Failed);
}

// ported: tests/test_fanout.py::TestFanOut::test_target_without_payload_fails_fast
#[test]
fn a_target_without_a_payload_is_skipped_without_a_write() {
    let mut writers = Writers::new().accepts("alpha", "https://social.example/1");
    let mut sleeper = Recorder::default();

    let ledger = fan_out(
        &[target("alpha")],
        &BTreeMap::new(),
        &mut writers,
        &policy(3),
        &mut sleeper,
    )
    .expect("the fan-out is accepted");

    let row = ledger.result_for(&target("alpha")).expect("a row");
    assert_eq!(writers.calls("alpha"), 0, "the writer was never asked");
    assert_eq!(row.outcome().label(), "skipped");
    assert_eq!(row.attempts(), 0);
    assert!(
        row.outcome()
            .detail()
            .is_some_and(|detail| detail.contains("payload")),
        "the row says why"
    );
    assert_eq!(ledger.status(), SubmissionStatus::Failed);
}

// ported: tests/test_fanout.py::TestFanOut::test_retried_single_target_after_transient_outage
#[test]
fn a_single_target_is_retried_after_an_outage() {
    let up = Rc::new(Cell::new(false));
    let flag = Rc::clone(&up);
    let mut writers = Writers::new().with("alpha", move |_, _| {
        if flag.get() {
            Ok("https://social.example/back".to_owned())
        } else {
            // Declared permanent even though the text would otherwise read as transient.
            Err(Failure::permanent("connection refused"))
        }
    });
    let mut sleeper = Recorder::default();

    let first = fan_out(
        &[target("alpha")],
        &payloads(&["alpha"]),
        &mut writers,
        &policy(3),
        &mut sleeper,
    )
    .expect("the fan-out is accepted");
    assert_eq!(first.status(), SubmissionStatus::Failed);
    assert_eq!(
        writers.calls("alpha"),
        1,
        "a declared permanent failure is not retried, whatever its text says"
    );

    up.set(true);
    let second = fan_out(
        &[target("alpha")],
        &payloads(&["alpha"]),
        &mut writers,
        &policy(3),
        &mut sleeper,
    )
    .expect("the fan-out is accepted");
    assert_eq!(second.status(), SubmissionStatus::Posted);
    assert_eq!(
        second
            .result_for(&target("alpha"))
            .and_then(|row| match row.outcome() {
                fanout_ledger::Outcome::Accepted { url } => Some(url.as_str()),
                _ => None,
            }),
        Some("https://social.example/back")
    );
    assert_eq!(writers.calls("alpha"), 2);
}

/// A writer that cannot be obtained is an attempt that stopped at the wiring, and it is classified
/// and retried exactly like a failed write.
#[test]
fn a_writer_that_cannot_be_obtained_is_a_failed_attempt() {
    let mut writers = Writers::new().unavailable(
        "alpha",
        vec![
            Failure::transient("connection refused"),
            Failure::transient("connection refused"),
            Failure::transient("connection refused"),
        ],
    );
    let mut sleeper = Recorder::default();

    let ledger = fan_out(
        &[target("alpha")],
        &payloads(&["alpha"]),
        &mut writers,
        &policy(2),
        &mut sleeper,
    )
    .expect("the fan-out is accepted");

    let row = ledger.result_for(&target("alpha")).expect("a row");
    assert_eq!(row.outcome().label(), "abandoned");
    assert_eq!(row.stage(), Some(Stage::Writer));
    assert_eq!(row.attempts(), 2);
    assert_eq!(sleeper.delays, [20]);
    assert_eq!(ledger.status(), SubmissionStatus::Failed);
}

#[test]
fn a_writer_that_cannot_be_obtained_permanently_is_refused() {
    let mut writers =
        Writers::new().unavailable("alpha", vec![Failure::permanent("no credentials")]);
    let mut sleeper = Recorder::default();

    let ledger = fan_out(
        &[target("alpha")],
        &payloads(&["alpha"]),
        &mut writers,
        &policy(3),
        &mut sleeper,
    )
    .expect("the fan-out is accepted");

    let row = ledger.result_for(&target("alpha")).expect("a row");
    assert_eq!(row.outcome().label(), "refused");
    assert_eq!(row.stage(), Some(Stage::Writer));
    assert_eq!(row.attempts(), 1);
    assert!(sleeper.delays.is_empty());
}

/// The sleep is a seam, and this is the proof: an hour-long wait costs the test nothing, because
/// the crate asks the recorder and returns instead of waiting.
#[test]
fn a_one_hour_delay_is_never_waited_out() {
    let attempts = Rc::new(Cell::new(0_u32));
    let counter = Rc::clone(&attempts);
    let mut writers = Writers::new().with("alpha", move |_, _| {
        counter.set(counter.get() + 1);
        if counter.get() == 1 {
            return Err(Failure::transient("timed out"));
        }
        Ok("https://social.example/late".to_owned())
    });
    let mut sleeper = Recorder::default();
    let slow = RetryPolicy::new(2, DoublingBackoff::new(Delay::from_secs(3_600)), markers())
        .expect("a retry policy");

    let ledger = fan_out(
        &[target("alpha")],
        &payloads(&["alpha"]),
        &mut writers,
        &slow,
        &mut sleeper,
    )
    .expect("the fan-out is accepted");

    assert_eq!(ledger.status(), SubmissionStatus::Posted);
    assert_eq!(sleeper.delays, [3_600_000]);
}

/// The budget counts attempts. One attempt means one write and no retry, whatever the name of the
/// reference's parameter suggests.
#[test]
fn the_budget_counts_attempts_not_retries() {
    let mut writers = Writers::new().with("alpha", |_, _| Err(Failure::transient("503")));
    let mut sleeper = Recorder::default();

    let ledger = fan_out(
        &[target("alpha")],
        &payloads(&["alpha"]),
        &mut writers,
        &policy(1),
        &mut sleeper,
    )
    .expect("the fan-out is accepted");

    assert_eq!(writers.calls("alpha"), 1);
    assert!(sleeper.delays.is_empty());
    assert_eq!(
        ledger
            .result_for(&target("alpha"))
            .map(|row| row.outcome().label()),
        Some("abandoned")
    );
}

#[test]
fn a_policy_that_permits_no_attempt_is_refused() {
    let result: Result<RetryPolicy<DoublingBackoff>, Refusal> =
        RetryPolicy::new(0, DoublingBackoff::new(Delay::from_millis(20)), markers());
    assert_eq!(code(result), "zero_attempts");
}

/// The shipped curve: base, twice base, twice that, saturating rather than wrapping.
#[test]
fn the_backoff_doubles_and_saturates() {
    let backoff = DoublingBackoff::new(Delay::from_millis(25));
    assert_eq!(backoff.delay(1), Delay::from_millis(25));
    assert_eq!(backoff.delay(2), Delay::from_millis(50));
    assert_eq!(backoff.delay(3), Delay::from_millis(100));
    assert_eq!(backoff.delay(4), Delay::from_millis(200));
    assert_eq!(backoff.delay(0), Delay::from_millis(25));
    assert_eq!(backoff.delay(64), Delay::from_millis(u64::MAX));
    assert_eq!(backoff.delay(u32::MAX), Delay::from_millis(u64::MAX));
    assert_eq!(
        Delay::from_millis(u64::MAX).saturating_double(),
        Delay::from_millis(u64::MAX)
    );
    assert_eq!(Delay::from_secs(2).millis(), 2_000);
}

/// An acceptance with no address is a claim with nothing behind it, so it is not recorded as one
/// and it is not retried: the same writer bug would produce the same blank receipt.
#[test]
fn a_success_with_no_address_is_not_an_acceptance() {
    let mut writers = Writers::new().with("alpha", |_, _| Ok(String::new()));
    let mut sleeper = Recorder::default();

    let ledger = fan_out(
        &[target("alpha")],
        &payloads(&["alpha"]),
        &mut writers,
        &policy(3),
        &mut sleeper,
    )
    .expect("the fan-out is accepted");

    let row = ledger.result_for(&target("alpha")).expect("a row");
    assert_eq!(row.outcome().label(), "refused");
    assert_eq!(row.stage(), Some(Stage::Write));
    assert_eq!(row.attempts(), 1);
    assert_eq!(ledger.status(), SubmissionStatus::Failed);
}

/// A request that names one target twice is refused before the first write, so a refused fan-out
/// has no side effect to undo.
#[test]
fn a_target_requested_twice_is_refused_before_any_write() {
    let mut writers = Writers::new().accepts("alpha", "https://social.example/1");
    let mut sleeper = Recorder::default();

    let result = fan_out(
        &[target("alpha"), target("alpha")],
        &payloads(&["alpha"]),
        &mut writers,
        &policy(3),
        &mut sleeper,
    );

    assert_eq!(code(result), "duplicate_target");
    assert_eq!(writers.calls("alpha"), 0);
}

/// Targets are attempted in sorted order, so the sequence of writes does not depend on the order
/// the caller listed them.
#[test]
fn targets_are_attempted_in_target_order() {
    let mut writers = Writers::new()
        .accepts("alpha", "https://social.example/1")
        .accepts("beta", "https://forum.example/1");
    let mut sleeper = Recorder::default();

    fan_out(
        &[target("beta"), target("alpha")],
        &payloads(&["alpha", "beta"]),
        &mut writers,
        &policy(3),
        &mut sleeper,
    )
    .expect("the fan-out is accepted");

    assert_eq!(writers.order, ["alpha", "beta"]);
}

/// An empty fan-out publishes nothing and says so: no row, and a status that is not a publication.
#[test]
fn an_empty_fan_out_publishes_nothing() {
    let mut writers = Writers::new();
    let mut sleeper = Recorder::default();

    let ledger = fan_out(
        &[],
        &BTreeMap::new(),
        &mut writers,
        &policy(3),
        &mut sleeper,
    )
    .expect("the fan-out is accepted");

    assert!(ledger.results().is_empty());
    assert_eq!(ledger.status(), SubmissionStatus::Pending);
    assert!(!ledger.status().is_complete());
}
