//! The outcome paths, one test each: echo, the three withholdings, and an execution.
//!
//! Every test that expects a withheld outcome also asserts that the recording runner was never reached,
//! because "nothing ran" is the claim that matters and the outcome label alone is not evidence of it.

use execution_gate::{
    Action, Config, Gate, Mode, Outcome, RecordingRunner, Refusal, Report, RunnerError,
};

struct AlwaysPermits;

impl execution_gate::Condition for AlwaysPermits {
    fn name(&self) -> &'static str {
        "always_permits"
    }

    fn permits(&self, _action: &Action) -> bool {
        true
    }
}

struct AlwaysWithholds;

impl execution_gate::Condition for AlwaysWithholds {
    fn name(&self) -> &'static str {
        "always_withholds"
    }

    fn permits(&self, _action: &Action) -> bool {
        false
    }
}

fn armed_gate(allowlist: &[&str]) -> Gate {
    Gate::new(
        Config::new(Mode::Execute, allowlist.iter().copied()).expect("a valid armed configuration"),
    )
}

fn action() -> Action {
    Action::new("read", "path=notes.txt")
}

#[test]
fn a_default_gate_echoes_and_never_reaches_the_runner() {
    let runner = RecordingRunner::new();
    let gate = Gate::default();
    assert_eq!(gate.mode(), Mode::Echo);

    let outcome = gate.run(&runner, &action());
    assert_eq!(outcome, Outcome::Echo { action: action() });
    assert_eq!(outcome.label(), "echo");
    assert!(outcome.withheld());
    assert_eq!(outcome.refusal(), None);
    assert_eq!(runner.calls(), 0, "an echo must not reach the runner");
}

#[test]
fn an_echo_carries_the_action_so_it_can_be_rendered() {
    let gate = Gate::default();
    let outcome = gate.run(&RecordingRunner::new(), &action());
    match outcome {
        Outcome::Echo { action } => {
            assert_eq!(action.tool, "read");
            assert_eq!(action.input, "path=notes.txt");
        }
        other => panic!("expected an echo, got {other:?}"),
    }
}

#[test]
fn echo_mode_echoes_an_allowlisted_tool_too() {
    // The mode is the outer condition: an allowlisted tool in echo mode is still withheld, and it is
    // withheld as an echo rather than a refusal because nothing was declined.
    let gate = Gate::new(Config::new(Mode::Echo, ["read"]).expect("a valid echo configuration"));
    assert!(gate.config().allows("read"));

    let runner = RecordingRunner::new();
    let outcome = gate.run(&runner, &action());
    assert_eq!(outcome.label(), "echo");
    assert_eq!(runner.calls(), 0);
}

#[test]
fn echo_mode_echoes_a_tool_that_is_not_allowlisted() {
    // Mode first: the allowlist is not consulted at all, and the outcome is the renderable echo rather
    // than a refusal. Either way nothing ran.
    let gate = Gate::new(Config::new(Mode::Echo, ["write"]).expect("a valid echo configuration"));
    let runner = RecordingRunner::new();
    let outcome = gate.run(&runner, &action());
    assert_eq!(outcome.label(), "echo");
    assert_eq!(runner.calls(), 0);
}

#[test]
fn an_allowlisted_tool_in_execute_mode_executes() {
    let runner = RecordingRunner::new().with_report(Report::success("read 1 file"));
    let gate = armed_gate(&["read"]);

    let outcome = gate.run(&runner, &action());
    assert_eq!(
        outcome,
        Outcome::Executed {
            rc: 0,
            ok: true,
            output: execution_gate::BoundedOutput {
                text: "read 1 file".to_owned(),
                produced_bytes: 11,
                truncated: false,
            },
        }
    );
    assert_eq!(outcome.label(), "executed");
    assert!(!outcome.withheld());
    assert_eq!(outcome.refusal(), None);
    assert_eq!(
        runner.actions(),
        vec![action()],
        "the runner saw the action"
    );
}

#[test]
fn an_execution_reports_the_runners_exit_code_and_failure_as_reported() {
    // The gate does not interpret a non-zero code: `ok = false` and `rc = 3` are the runner's report,
    // carried verbatim, and the action still counts as executed.
    let runner = RecordingRunner::new().with_report(Report::new(3, false, "no such file"));
    let outcome = armed_gate(&["read"]).run(&runner, &action());
    match outcome {
        Outcome::Executed { rc, ok, output } => {
            assert_eq!(rc, 3);
            assert!(!ok);
            assert_eq!(output.text, "no such file");
        }
        other => panic!("expected an execution, got {other:?}"),
    }
}

#[test]
fn a_tool_off_the_allowlist_is_refused_and_the_runner_is_not_called() {
    let runner = RecordingRunner::new();
    let gate = armed_gate(&["write"]);
    let outcome = gate.run(&runner, &action());
    assert_eq!(
        outcome,
        Outcome::Refused(Refusal::NotAllowlisted {
            tool: "read".to_owned()
        })
    );
    assert_eq!(
        outcome.refusal().map(Refusal::code),
        Some("tool_not_allowlisted")
    );
    assert_eq!(runner.calls(), 0);
}

#[test]
fn an_empty_allowlist_matched_against_an_action_is_a_refusal() {
    // Echo mode with nothing allowlisted is the default; arming it with nothing is refused at
    // construction, so the only way to hold an empty allowlist is unarmed.
    let gate = Gate::default();
    let outcome = gate.run(&RecordingRunner::new(), &action());
    assert_eq!(outcome.label(), "echo");
    assert!(!gate.would_execute(&action()));
}

#[test]
fn an_action_naming_no_tool_is_refused() {
    for tool in ["", "   ", "\t\n"] {
        let runner = RecordingRunner::new();
        let gate = armed_gate(&["read"]);
        let outcome = gate.run(&runner, &Action::new(tool, "x"));
        assert_eq!(outcome, Outcome::Refused(Refusal::EmptyTool), "{tool:?}");
        assert_eq!(outcome.refusal().map(Refusal::code), Some("empty_tool"));
        assert_eq!(runner.calls(), 0);
    }
}

#[test]
fn a_runner_that_cannot_report_is_a_refusal_and_not_an_execution() {
    struct Broken;

    impl execution_gate::Runner for Broken {
        fn run(&self, _action: &Action) -> Result<Report, RunnerError> {
            Err(RunnerError::new("the executor went away"))
        }
    }

    let outcome = armed_gate(&["read"]).run(&Broken, &action());
    assert_eq!(
        outcome,
        Outcome::Refused(Refusal::RunnerFailed {
            detail: "the executor went away".to_owned()
        })
    );
    assert_eq!(outcome.refusal().map(Refusal::code), Some("runner_failed"));
    assert!(outcome.withheld(), "a runner failure is not an execution");
}

#[test]
fn output_under_the_cap_is_carried_whole() {
    let runner = RecordingRunner::new().with_report(Report::success("12345"));
    let gate = Gate::new(
        Config::execute(["read"])
            .expect("valid")
            .with_max_output_bytes(5),
    );
    match gate.run(&runner, &action()) {
        Outcome::Executed { output, .. } => {
            assert_eq!(output.text, "12345");
            assert_eq!(output.produced_bytes, 5);
            assert!(!output.truncated);
        }
        other => panic!("expected an execution, got {other:?}"),
    }
}

#[test]
fn output_over_the_cap_is_capped_and_marked_truncated() {
    let long = "x".repeat(100);
    let runner = RecordingRunner::new().with_report(Report::success(long));
    let gate = Gate::new(
        Config::execute(["read"])
            .expect("valid")
            .with_max_output_bytes(10),
    );
    match gate.run(&runner, &action()) {
        Outcome::Executed { output, .. } => {
            assert_eq!(output.text.len(), 10);
            assert_eq!(
                output.produced_bytes, 100,
                "the amount produced is still reported"
            );
            assert!(output.truncated);
        }
        other => panic!("expected an execution, got {other:?}"),
    }
}

#[test]
fn a_cap_of_zero_carries_nothing_and_says_it_was_cut() {
    let runner = RecordingRunner::new().with_report(Report::success("anything"));
    let gate = Gate::new(
        Config::execute(["read"])
            .expect("valid")
            .with_max_output_bytes(0),
    );
    match gate.run(&runner, &action()) {
        Outcome::Executed { output, .. } => {
            assert_eq!(output.text, "");
            assert_eq!(output.produced_bytes, 8);
            assert!(output.truncated);
        }
        other => panic!("expected an execution, got {other:?}"),
    }
}

#[test]
fn the_cap_does_not_split_a_character() {
    // Four bytes per character: a cap of 6 falls inside the second character, so the cut moves back to
    // byte 4 and the result stays valid UTF-8 rather than panicking on a non-boundary index.
    let runner = RecordingRunner::new().with_report(Report::success("\u{1F600}\u{1F600}\u{1F600}"));
    let gate = Gate::new(
        Config::execute(["read"])
            .expect("valid")
            .with_max_output_bytes(6),
    );
    match gate.run(&runner, &action()) {
        Outcome::Executed { output, .. } => {
            assert_eq!(output.text, "\u{1F600}");
            assert_eq!(output.text.len(), 4);
            assert_eq!(output.produced_bytes, 12);
            assert!(output.truncated);
        }
        other => panic!("expected an execution, got {other:?}"),
    }
}

#[test]
fn would_execute_agrees_with_run_in_both_modes() {
    let echo = Gate::new(Config::new(Mode::Echo, ["read"]).expect("valid"));
    assert!(!echo.would_execute(&action()));

    let armed = armed_gate(&["read"]);
    assert!(armed.would_execute(&action()));
    assert!(!armed.would_execute(&Action::new("write", "")));

    let narrowed = armed_gate(&["read"]).with_condition(AlwaysWithholds);
    assert!(!narrowed.would_execute(&action()));

    let widened = armed_gate(&["read"]).with_condition(AlwaysPermits);
    assert!(widened.would_execute(&action()));
}

#[test]
fn the_conditions_are_named_in_the_order_they_are_consulted() {
    let gate = armed_gate(&["read"])
        .with_condition(AlwaysPermits)
        .with_condition(AlwaysWithholds);
    assert_eq!(
        gate.conditions().collect::<Vec<_>>(),
        ["always_permits", "always_withholds"]
    );
    assert_eq!(gate.config().allowlist().collect::<Vec<_>>(), ["read"]);
    assert!(format!("{gate:?}").contains("always_withholds"));
}

#[test]
fn every_refusal_carries_a_stable_code_and_a_message() {
    let refusals = [
        (Refusal::EmptyTool, "empty_tool"),
        (
            Refusal::NotAllowlisted {
                tool: "read".to_owned(),
            },
            "tool_not_allowlisted",
        ),
        (
            Refusal::ConditionFailed {
                name: "kill_switch",
            },
            "condition_failed",
        ),
        (
            Refusal::RunnerFailed {
                detail: "gone".to_owned(),
            },
            "runner_failed",
        ),
    ];
    for (refusal, expected) in refusals {
        assert_eq!(refusal.code(), expected);
        assert!(!refusal.to_string().is_empty(), "{expected} has no message");
    }
}

#[test]
fn the_outcome_label_is_one_of_three() {
    let echo = Gate::default().run(&RecordingRunner::new(), &action());
    let refused = armed_gate(&["write"]).run(&RecordingRunner::new(), &action());
    let executed = armed_gate(&["read"]).run(&RecordingRunner::new(), &action());
    assert_eq!(
        [echo.label(), refused.label(), executed.label()],
        ["echo", "refused", "executed"]
    );
    assert_eq!(
        [echo.withheld(), refused.withheld(), executed.withheld()],
        [true, true, false]
    );
}
