//! Fixtures in a deployment's own vocabulary.
//!
//! Every name here is neutral on purpose: the crate never learns one, so a step and a path are
//! strings the caller declares. The recorded order and the path order are the reference's
//! (tests/test_operational_reversal.py, line 111 for the provision order and isolation.py, line 30
//! for the access paths) with its names replaced by neutral ones of the same shape.
#![allow(dead_code)] // each test binary links its own copy and uses a subset of these

use reversal_plan::{
    Instant, IsolationRequest, PathState, PathStatus, Record, Runs, Stamp, StepOutcome, StoreView,
    Vocabulary,
};

/// The tenant every reversal fixture is for.
pub const TENANT: &str = "acme";

/// A second tenant, for the tests that prove one tenant's act leaves another alone.
pub const OTHER: &str = "beta";

/// The run every reversal fixture plans.
pub const RUN: &str = "run-1";

/// The recorded provision order: ten steps.
pub const RECORDED: [&str; 10] = [
    "identity",
    "database",
    "secrets",
    "host",
    "application",
    "mesh",
    "forge",
    "chat",
    "ingress",
    "dns",
];

/// The recorded order reversed: what a plan must name, in this order.
pub const REVERSAL: [&str; 10] = [
    "dns",
    "ingress",
    "chat",
    "forge",
    "mesh",
    "application",
    "host",
    "secrets",
    "database",
    "identity",
];

/// The access paths a tenant has, in the order the deployment declares them. Resume reopens them in
/// the reverse of this order.
pub const PATHS: [&str; 4] = ["host", "ingress", "database", "identity"];

/// A step list as one comma-joined line, so a test can compare it to a literal.
pub fn line(steps: &[String]) -> String {
    steps.join(",")
}

/// A finite instant.
pub fn instant(seconds: f64) -> Instant {
    Instant::new(seconds).expect("a finite instant")
}

/// A stamp carrying a finite instant.
pub fn stamp(seconds: f64) -> Stamp {
    Stamp::at_seconds(seconds).expect("a finite instant")
}

/// The reference's vocabulary: the token after the verb.
pub fn vocabulary() -> Vocabulary {
    Vocabulary::new('.', 1)
}

/// A rebuild of these records, or a panic naming why the fixture is wrong.
pub fn runs_of(records: &[Record]) -> Runs {
    Runs::rebuild(records, &vocabulary()).expect("the fixture rebuilds")
}

/// A run and its ten actions, in recorded order.
pub fn run_records(tenant: &str, run_id: &str, started: f64) -> Vec<Record> {
    let mut records = vec![Record::run_start(tenant, run_id, stamp(started))];
    let mut at = started + 1.0;
    for step in RECORDED {
        records.push(Record::action(
            tenant,
            run_id,
            &format!("provision.{step}"),
            stamp(at),
        ));
        at += 1.0;
    }
    records.push(Record::run_end(tenant, run_id, stamp(started + 50.0)));
    records
}

/// The standard fixture, rebuilt.
pub fn runs() -> Runs {
    runs_of(&run_records(TENANT, RUN, 100.0))
}

/// A tenant's paths, in declared order, with the states given.
pub fn view(states: &[(&str, PathStatus)]) -> StoreView {
    StoreView::read(
        states
            .iter()
            .map(|(name, status)| PathState::new(name, *status))
            .collect(),
    )
    .expect("the fixture's paths are distinct and named")
}

/// All four access paths in the ok state.
pub fn paths_all_ok() -> StoreView {
    StoreView::read(
        PATHS
            .iter()
            .map(|name| PathState::new(name, PathStatus::Ok))
            .collect(),
    )
    .expect("the fixture's paths are distinct and named")
}

/// An isolation request for the standard tenant, with a reason supplied.
pub fn isolation(view: StoreView) -> IsolationRequest {
    IsolationRequest::new(
        TENANT,
        "incident 42",
        "tars",
        view,
        instant(1_700_000_000.0),
    )
    .expect("a reason was supplied")
}

/// One done outcome per step.
pub fn done(count: usize) -> Vec<StepOutcome> {
    vec![StepOutcome::Done; count]
}

/// Outcomes positionally: `None` is done, `Some(reason)` is a failure.
pub fn outcomes(spec: &[Option<&str>]) -> Vec<StepOutcome> {
    spec.iter()
        .map(|entry| match entry {
            Some(reason) => StepOutcome::failed(reason),
            None => StepOutcome::Done,
        })
        .collect()
}
