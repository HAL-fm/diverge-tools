//! A bad message from one writer must not erase the record of the ones that worked.
//!
//! `TargetResult` refuses a blank detail, because a row carrying no reason is not evidence. That
//! refusal is right at the row, and wrong at the loop: propagating it would drop every acceptance
//! already recorded and skip every target after the failure, so a single backend answering with an
//! empty message would destroy the record of a submission that mostly worked. These tests hold the
//! loop to keeping the row, and hold the ledger to reporting its faults in one stated order.

use std::collections::BTreeMap;

use fanout_ledger::{
    BackendWriter, Delay, DoublingBackoff, Failure, Ledger, Markers, Outcome, RetryPolicy, Sleeper,
    Stage, SubmissionStatus, Target, TargetResult, WriterSource, fan_out,
};

fn target(name: &str) -> Target {
    Target::parse(name).expect("a well-formed target")
}

fn payloads(names: &[&str]) -> BTreeMap<Target, String> {
    names
        .iter()
        .map(|name| (target(name), format!("body for {name}")))
        .collect()
}

fn policy(max_attempts: u32) -> RetryPolicy<DoublingBackoff> {
    RetryPolicy::new(
        max_attempts,
        DoublingBackoff::new(Delay::from_millis(10)),
        Markers::new(["timeout"]).expect("a marker table"),
    )
    .expect("a policy")
}

/// A sleeper that records the waits instead of taking them.
#[derive(Default)]
struct NoSleep {
    waits: Vec<Delay>,
}

impl Sleeper for NoSleep {
    fn sleep(&mut self, delay: Delay) {
        self.waits.push(delay);
    }
}

/// What one target does when it is asked to write.
#[derive(Clone)]
enum Script {
    Accept,
    Fail(String),
}

impl BackendWriter<String> for Script {
    fn write(&mut self, target: &Target, _payload: &String) -> Result<String, Failure> {
        match self {
            Self::Accept => Ok(format!("https://{}.example/1", target.as_str())),
            Self::Fail(detail) => Err(Failure::permanent(detail.clone())),
        }
    }
}

/// Writers by target name.
struct Publishers(BTreeMap<String, Script>);

impl Publishers {
    fn new(scripts: &[(&str, Script)]) -> Self {
        Self(
            scripts
                .iter()
                .map(|(name, script)| ((*name).to_owned(), script.clone()))
                .collect(),
        )
    }
}

impl WriterSource<String> for Publishers {
    fn writer_for(&mut self, target: &Target) -> Result<&mut dyn BackendWriter<String>, Failure> {
        match self.0.get_mut(target.as_str()) {
            Some(script) => Ok(script),
            None => Err(Failure::permanent(
                "no writer is registered for this target",
            )),
        }
    }
}

/// A blank failure detail is a row, not the end of the fan-out.
///
/// alpha accepts, beta fails with an empty message, gamma accepts. Before this, beta's blank detail
/// made `TargetResult::refused` fail, the `?` carried it out of `fan_out`, and the caller learned
/// nothing about alpha or gamma - two of three writes had succeeded and the ledger said only that the
/// submission was refused.
#[test]
fn a_blank_failure_detail_is_recorded_rather_than_refusing_the_whole_fan_out() {
    for blank in ["", "   "] {
        let mut writers = Publishers::new(&[
            ("alpha", Script::Accept),
            ("beta", Script::Fail(blank.to_owned())),
            ("gamma", Script::Accept),
        ]);
        let mut sleeper = NoSleep::default();
        let names = ["alpha", "beta", "gamma"];

        let ledger = fan_out(
            &[target("alpha"), target("beta"), target("gamma")],
            &payloads(&names),
            &mut writers,
            &policy(1),
            &mut sleeper,
        )
        .expect("a blank detail is a row, not a refusal of the submission");

        assert_eq!(ledger.status(), SubmissionStatus::Partial);
        let rows: BTreeMap<String, &Outcome> = ledger
            .results()
            .iter()
            .map(|row| (row.target().as_str().to_owned(), row.outcome()))
            .collect();
        assert!(
            matches!(rows.get("alpha"), Some(Outcome::Accepted { .. })),
            "alpha accepted before the failure and is still recorded: {rows:?}"
        );
        assert!(
            matches!(rows.get("gamma"), Some(Outcome::Accepted { .. })),
            "gamma was never skipped: {rows:?}"
        );
        match rows.get("beta") {
            Some(Outcome::Refused { detail, .. }) => {
                assert!(
                    !detail.trim().is_empty(),
                    "the kept row states why, in place of the blank message"
                );
                assert_eq!(detail, "the writer reported a failure with no detail");
            }
            other => panic!("beta must be refused, and is {other:?}"),
        }
    }
}

/// The same faults in either order earn the same refusal and the same text.
///
/// This drives `Ledger::from_results` directly: `fan_out` has its own duplicate check over a sorted
/// request, so a test that went through the loop would pass without the ledger being fixed at all.
#[test]
fn the_ledger_reports_the_alphabetically_first_duplicated_target_in_either_order() {
    let forward = Ledger::from_results(
        &[
            target("zeta"),
            target("alpha"),
            target("zeta"),
            target("alpha"),
        ],
        Vec::new(),
    )
    .expect_err("a duplicated target is refused");
    let backward = Ledger::from_results(
        &[
            target("alpha"),
            target("zeta"),
            target("alpha"),
            target("zeta"),
        ],
        Vec::new(),
    )
    .expect_err("a duplicated target is refused");

    assert_eq!(forward.code(), "duplicate_target");
    assert_eq!(forward.code(), backward.code());
    assert_eq!(forward.to_string(), backward.to_string());
    assert!(
        forward.to_string().contains("alpha"),
        "the alphabetically first duplicated target is named: {forward}"
    );
}

/// Row faults are chosen by the stated order, not by the order the rows arrived in.
#[test]
fn row_faults_are_reported_in_one_stated_order_in_either_order() {
    fn refused_row(name: &str) -> TargetResult {
        TargetResult::refused(target(name), Stage::Write, "the target refused it", 1)
            .expect("a consistent row")
    }

    // An unexpected result outranks a duplicate result, whichever arrives first.
    let forward = Ledger::from_results(
        &[target("alpha")],
        vec![
            refused_row("alpha"),
            refused_row("alpha"),
            refused_row("zeta"),
        ],
    )
    .expect_err("two faults, so a refusal");
    let backward = Ledger::from_results(
        &[target("alpha")],
        vec![
            refused_row("zeta"),
            refused_row("alpha"),
            refused_row("alpha"),
        ],
    )
    .expect_err("two faults, so a refusal");
    assert_eq!(forward.code(), "unexpected_result");
    assert_eq!(forward.code(), backward.code());
    assert_eq!(forward.to_string(), backward.to_string());

    // And within one kind, the alphabetically first target wins.
    let forward = Ledger::from_results(
        &[target("alpha")],
        vec![refused_row("zeta"), refused_row("beta")],
    )
    .expect_err("two unexpected results, so a refusal");
    let backward = Ledger::from_results(
        &[target("alpha")],
        vec![refused_row("beta"), refused_row("zeta")],
    )
    .expect_err("two unexpected results, so a refusal");
    assert_eq!(forward.code(), "unexpected_result");
    assert_eq!(forward.to_string(), backward.to_string());
    assert!(
        forward.to_string().contains("beta"),
        "beta sorts before zeta: {forward}"
    );
}

/// The control: one fault still refuses, and a clean fan-out still reports posted.
#[test]
fn the_controls_still_hold() {
    let refused = Ledger::from_results(
        &[target("alpha")],
        vec![TargetResult::refused(target("zeta"), Stage::Write, "no", 1).expect("a row")],
    )
    .expect_err("an unrequested row is refused");
    assert_eq!(refused.code(), "unexpected_result");

    let mut writers = Publishers::new(&[("alpha", Script::Accept), ("beta", Script::Accept)]);
    let ledger = fan_out(
        &[target("alpha"), target("beta")],
        &payloads(&["alpha", "beta"]),
        &mut writers,
        &policy(1),
        &mut NoSleep::default(),
    )
    .expect("a clean fan-out");
    assert_eq!(ledger.status(), SubmissionStatus::Posted);
}
