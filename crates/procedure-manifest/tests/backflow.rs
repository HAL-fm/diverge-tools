//! Queueing a failed step, draining it, and the order the drain answers in.
//!
//! Three properties, each tested against the public surface:
//!
//! * a failed step queues one entry, and a successful one queues none;
//! * draining answers the entries and empties the queue, so a second drain answers nothing;
//! * the answer is in ascending byte order of the entry's identity, which is derived from the
//!   failure and not from the order entries were queued in.
//!
//! The order test is the interesting one: two queues are filled in opposite orders and have to drain
//! to the same list, because an order that depended on arrival would make a drain unreproducible.

use procedure_manifest::{
    BackflowEntry, BackflowStore, Fault, Hook, HookRunner, MemoryBackflow, Procedure, Refusal,
    Runner, Stage, Step, StepBody, StepOutcome, StepRef, StoreError,
};

fn step(name: &str) -> Step {
    Step::new(name).expect("a declared step")
}

fn declaration() -> Procedure {
    let first = step("collect")
        .with_post_hook(Hook::new("evidence", "record").expect("a hook"))
        .expect("a post-hook");
    let second = step("audit")
        .with_post_hook(Hook::new("evidence", "seal").expect("a hook"))
        .expect("a post-hook");
    let third = step("publish");
    Procedure::new("onboarding", [first, second, third]).expect("a declaration")
}

struct QuietHooks;

impl HookRunner for QuietHooks {
    fn run(&self, _step: &StepRef<'_>, _stage: Stage, _hook: &Hook) -> Result<(), Fault> {
        Ok(())
    }
}

/// A body that faults under a code chosen by the step it is run for.
struct FaultsFor;

impl StepBody for FaultsFor {
    fn perform(&self, step: &StepRef<'_>) -> Result<(), Fault> {
        let fault = Fault::detailed(
            "no_readings",
            format!("{} had nothing to read", step.name()),
        )
        .expect("a fault");
        Err(fault)
    }
}

struct Works;

impl StepBody for Works {
    fn perform(&self, _step: &StepRef<'_>) -> Result<(), Fault> {
        Ok(())
    }
}

fn failed(queue: &MemoryBackflow, name: &str) -> StepOutcome {
    let procedure = declaration();
    let runner = Runner::new(&procedure, queue);
    runner
        .run(name, &QuietHooks, &FaultsFor)
        .expect("a recorded failure")
}

/// A failed step queues one entry, and the entry says what the evidence said.
#[test]
fn a_failed_step_is_queued() {
    let queue = MemoryBackflow::new();
    let outcome = failed(&queue, "collect");

    assert_eq!(queue.queued().expect("a readable queue"), 1);
    let waiting = queue.snapshot().expect("a readable queue");
    assert_eq!(waiting.len(), 1);
    assert_eq!(waiting[0].code(), outcome.evidence().code());
    assert_eq!(waiting[0].detail(), outcome.evidence().detail());
    assert_eq!(waiting[0].step(), outcome.evidence().step());
    assert_eq!(waiting[0].hook(), None);
    assert!(waiting[0].to_string().contains("no_readings"));
}

/// A successful step queues nothing: an entry cannot name a step that did not fail.
#[test]
fn a_successful_step_queues_nothing() {
    let procedure = declaration();
    let queue = MemoryBackflow::new();
    let runner = Runner::new(&procedure, &queue);

    let outcome = runner.run("publish", &QuietHooks, &Works).expect("a run");
    assert!(!outcome.is_failure());
    assert_eq!(queue.queued().expect("a readable queue"), 0);
    assert_eq!(BackflowEntry::from_outcome(&outcome), None);
}

/// Draining answers the entry once: the second drain has nothing to answer.
#[test]
fn draining_twice_returns_the_entries_once() {
    let queue = MemoryBackflow::new();
    failed(&queue, "collect");

    let first = queue.drain().expect("a drain");
    assert_eq!(first.len(), 1);
    assert_eq!(first[0].code(), "no_readings");
    assert_eq!(queue.queued().expect("a readable queue"), 0);

    let second = queue.drain().expect("a drain");
    assert!(second.is_empty(), "the entries came back once");
    assert!(queue.snapshot().expect("a readable queue").is_empty());
}

/// One shape of failure is one entry, however many times it happens.
#[test]
fn the_same_failure_twice_is_one_entry() {
    let queue = MemoryBackflow::new();
    failed(&queue, "collect");
    failed(&queue, "collect");
    assert_eq!(queue.queued().expect("a readable queue"), 1);

    let drained = queue.drain().expect("a drain");
    assert_eq!(drained.len(), 1);
}

/// Two failures of one step under different codes are two entries, and both are answered.
#[test]
fn different_failures_of_one_step_are_different_entries() {
    struct ByStep<'a> {
        codes: &'a [&'a str],
        calls: std::cell::Cell<usize>,
    }

    impl StepBody for ByStep<'_> {
        fn perform(&self, _step: &StepRef<'_>) -> Result<(), Fault> {
            let count = self.calls.get();
            self.calls.set(count + 1);
            let code = self.codes[count.min(self.codes.len() - 1)];
            Err(Fault::new(code).expect("a fault"))
        }
    }

    let procedure = declaration();
    let queue = MemoryBackflow::new();
    let runner = Runner::new(&procedure, &queue);
    let body = ByStep {
        codes: &["no_readings", "stale_readings"],
        calls: std::cell::Cell::new(0),
    };

    runner
        .run("collect", &QuietHooks, &body)
        .expect("a failure");
    runner
        .run("collect", &QuietHooks, &body)
        .expect("a failure");
    assert_eq!(queue.queued().expect("a readable queue"), 2);

    let drained = queue.drain().expect("a drain");
    let codes: Vec<&str> = drained.iter().map(BackflowEntry::code).collect();
    assert_eq!(codes, vec!["no_readings", "stale_readings"]);
}

/// The drain order is the identity order, whatever order the entries were queued in.
#[test]
fn the_drain_order_is_the_identity_order() {
    let forwards = MemoryBackflow::new();
    for name in ["collect", "audit", "publish"] {
        failed(&forwards, name);
    }

    let backwards = MemoryBackflow::new();
    for name in ["publish", "audit", "collect"] {
        failed(&backwards, name);
    }

    let first = forwards.drain().expect("a drain");
    let second = backwards.drain().expect("a drain");

    let identities = |entries: &[BackflowEntry]| -> Vec<String> {
        entries
            .iter()
            .map(|entry| entry.identity().as_str().to_owned())
            .collect()
    };
    assert_eq!(
        identities(&first),
        identities(&second),
        "the order depends on the entries and not on arrival"
    );
    assert_eq!(first.len(), 3);

    // Ascending byte order of the identity, checked as an order and not only as equality.
    let sorted = identities(&first);
    let mut expected = sorted.clone();
    expected.sort();
    assert_eq!(sorted, expected);
    assert!(
        sorted.windows(2).all(|pair| pair[0] < pair[1]),
        "no two entries share an identity"
    );
}

/// A hook refusal and a work fault are different entries for one step, and the entry says which.
#[test]
fn a_hook_refusal_is_its_own_entry() {
    struct Refusing;

    impl HookRunner for Refusing {
        fn run(&self, _step: &StepRef<'_>, _stage: Stage, hook: &Hook) -> Result<(), Fault> {
            let fault = Fault::detailed("hook_refused", format!("{} refused", hook.name()))
                .expect("a fault");
            Err(fault)
        }
    }

    let procedure = declaration();
    let queue = MemoryBackflow::new();
    let runner = Runner::new(&procedure, &queue);

    let outcome = runner
        .run("audit", &Refusing, &Works)
        .expect("a recorded failure");
    let drained = queue.drain().expect("a drain");

    assert_eq!(drained.len(), 1);
    assert_eq!(drained[0].code(), "hook_refused");
    let record = drained[0].hook().expect("the hook that refused");
    assert_eq!(record.hook().name(), "seal");
    assert_eq!(record.stage(), Stage::Post);
    assert_eq!(drained[0].step(), outcome.evidence().step());

    // The work fault for the same step is a second entry, because its identity differs.
    let fault = failed(&queue, "audit");
    let drained = queue.drain().expect("a drain");
    assert_eq!(drained.len(), 1);
    assert_eq!(drained[0].code(), fault.evidence().code());
}

/// A store that cannot be written refuses the run, and the outcome travels out with the refusal so
/// the step's evidence is not lost.
#[test]
fn a_store_failure_keeps_the_evidence() {
    struct Broken;

    impl BackflowStore for Broken {
        fn enqueue(&self, _entry: BackflowEntry) -> Result<(), StoreError> {
            Err(StoreError::new("the queue is unreachable"))
        }

        fn drain(&self) -> Result<Vec<BackflowEntry>, StoreError> {
            Err(StoreError::new("the queue is unreachable"))
        }

        fn queued(&self) -> Result<usize, StoreError> {
            Err(StoreError::new("the queue is unreachable"))
        }
    }

    let procedure = declaration();
    let broken = Broken;
    let runner = Runner::new(&procedure, &broken);

    let refused = runner
        .run("collect", &QuietHooks, &FaultsFor)
        .expect_err("a refusal");
    assert_eq!(refused.code(), "backflow_unrecorded");
    match refused {
        Refusal::BackflowUnrecorded { outcome, error } => {
            assert!(outcome.is_failure());
            assert_eq!(outcome.evidence().code(), "no_readings");
            assert_eq!(
                outcome.evidence().step(),
                procedure
                    .plan("collect")
                    .expect("a declared step")
                    .identity()
            );
            assert_eq!(error.message(), "the queue is unreachable");
        }
        other => panic!("expected a queue refusal, got {other:?}"),
    }
}
