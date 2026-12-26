//! Extra conditions can only withhold, never grant.
//!
//! Three kinds of evidence, because "cannot grant" is a claim about a whole composition:
//!
//! 1. an extra condition beside a failing base condition leaves the action withheld, in both base
//!    conditions, and the runner is never reached;
//! 2. the truth table over (mode, allowlist, condition) is a strict conjunction -- executed exactly when
//!    all three hold, and nothing else;
//! 3. a condition is not even consulted unless the base conditions have already permitted the action, so
//!    there is no path on which a condition's answer is the one that lets something run.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use execution_gate::{Action, Condition, Config, Gate, Mode, Outcome, RecordingRunner, Refusal};

/// A condition with a fixed answer and a fixed name.
struct Fixed {
    name: &'static str,
    permits: bool,
}

impl Condition for Fixed {
    fn name(&self) -> &'static str {
        self.name
    }

    fn permits(&self, _action: &Action) -> bool {
        self.permits
    }
}

/// A condition that counts how often it was asked.
struct Counting {
    permits: bool,
    consulted: Arc<AtomicUsize>,
}

impl Condition for Counting {
    fn name(&self) -> &'static str {
        "counting"
    }

    fn permits(&self, _action: &Action) -> bool {
        self.consulted.fetch_add(1, Ordering::SeqCst);
        self.permits
    }
}

/// A deployment's second allowlist, narrow on top of the first.
struct SecondAllowlist(Vec<String>);

impl Condition for SecondAllowlist {
    fn name(&self) -> &'static str {
        "second_allowlist"
    }

    fn permits(&self, action: &Action) -> bool {
        self.0.contains(&action.tool)
    }
}

/// A deployment's kill switch: engaged means withhold, whatever else is true.
struct KillSwitch(bool);

impl Condition for KillSwitch {
    fn name(&self) -> &'static str {
        "kill_switch"
    }

    fn permits(&self, _action: &Action) -> bool {
        !self.0
    }
}

fn action() -> Action {
    Action::new("read", "path=notes.txt")
}

fn armed(permits: bool) -> Gate {
    Gate::new(Config::execute(["read"]).expect("a valid armed configuration")).with_condition(
        Fixed {
            name: "test_permit",
            permits,
        },
    )
}

#[test]
fn an_extra_condition_beside_a_failing_mode_is_still_withheld() {
    // The mode is not execute, so the action is echoed, and an extra condition that would have permitted
    // it changes nothing. Additive conditions cannot arm a gate.
    let runner = RecordingRunner::new();
    let gate = Gate::new(Config::new(Mode::Echo, ["read"]).expect("a valid echo configuration"))
        .with_condition(Fixed {
            name: "kill_switch_open",
            permits: true,
        });

    let outcome = gate.run(&runner, &action());
    assert!(outcome.withheld());
    assert_eq!(outcome.label(), "echo");
    assert_eq!(
        runner.calls(),
        0,
        "the runner was reached from an unarmed gate"
    );
}

#[test]
fn an_extra_condition_beside_a_failing_allowlist_is_still_withheld() {
    // Execute mode, the tool is not allowlisted, and the extra condition permits. Strictly conjunctive:
    // the base condition that failed keeps the action withheld and the runner is never called.
    let runner = RecordingRunner::new();
    let gate = Gate::new(Config::execute(["write"]).expect("a valid armed configuration"))
        .with_condition(Fixed {
            name: "kill_switch_open",
            permits: true,
        });

    let outcome = gate.run(&runner, &action());
    assert!(outcome.withheld());
    assert_eq!(
        outcome,
        Outcome::Refused(Refusal::NotAllowlisted {
            tool: "read".to_owned()
        })
    );
    assert_eq!(
        runner.calls(),
        0,
        "the runner was reached despite a failing allowlist"
    );
}

#[test]
fn two_permitting_extras_do_not_arm_an_unarmed_gate() {
    let gate = Gate::new(Config::new(Mode::Echo, ["read"]).expect("valid"))
        .with_condition(Fixed {
            name: "first",
            permits: true,
        })
        .with_condition(Fixed {
            name: "second",
            permits: true,
        });
    let runner = RecordingRunner::new();
    assert!(gate.run(&runner, &action()).withheld());
    assert_eq!(runner.calls(), 0);
}

#[test]
fn a_condition_that_does_not_permit_withholds_an_otherwise_permitted_action() {
    let runner = RecordingRunner::new();
    let outcome = armed(false).run(&runner, &action());
    assert_eq!(
        outcome,
        Outcome::Refused(Refusal::ConditionFailed {
            name: "test_permit"
        })
    );
    assert_eq!(
        outcome.refusal().map(Refusal::code),
        Some("condition_failed")
    );
    assert_eq!(runner.calls(), 0);
}

#[test]
fn a_permitting_condition_changes_nothing() {
    let runner = RecordingRunner::new();
    let outcome = armed(true).run(&runner, &action());
    assert_eq!(outcome.label(), "executed");
    assert_eq!(runner.calls(), 1);
}

#[test]
fn executed_exactly_when_armed_and_allowlisted_and_permitted() {
    // The full truth table. If any single input being false failed to withhold, one of these eight rows
    // would execute when it should not, and a condition combination could never widen the rest.
    for mode in [Mode::Echo, Mode::Execute] {
        for allowlisted in [true, false] {
            for permits in [true, false] {
                let allowlist = if allowlisted { "read" } else { "write" };
                let gate =
                    Gate::new(Config::new(mode, [allowlist]).expect("a valid configuration"))
                        .with_condition(Fixed {
                            name: "test_permit",
                            permits,
                        });
                let runner = RecordingRunner::new();
                let outcome = gate.run(&runner, &action());

                let expected = mode.is_armed() && allowlisted && permits;
                let context = format!("mode={mode} allowlisted={allowlisted} permits={permits}");
                assert_eq!(outcome.label() == "executed", expected, "{context}");
                assert_eq!(outcome.withheld(), !expected, "{context}");
                assert_eq!(runner.calls(), usize::from(expected), "{context}");
                // An echo happens only when the gate is not armed, never because of an allowlist or a
                // condition: those are refusals.
                assert_eq!(outcome.label() == "echo", !mode.is_armed(), "{context}");
            }
        }
    }
}

#[test]
fn a_condition_is_not_consulted_unless_the_base_conditions_permit() {
    let consulted = Arc::new(AtomicUsize::new(0));

    let unarmed =
        Gate::new(Config::new(Mode::Echo, ["read"]).expect("valid")).with_condition(Counting {
            permits: false,
            consulted: Arc::clone(&consulted),
        });
    assert!(unarmed.run(&RecordingRunner::new(), &action()).withheld());
    assert_eq!(
        consulted.load(Ordering::SeqCst),
        0,
        "consulted in echo mode"
    );

    let off_list = Gate::new(Config::execute(["write"]).expect("valid")).with_condition(Counting {
        permits: false,
        consulted: Arc::clone(&consulted),
    });
    assert!(off_list.run(&RecordingRunner::new(), &action()).withheld());
    assert_eq!(
        consulted.load(Ordering::SeqCst),
        0,
        "consulted for a tool that is not allowlisted"
    );

    let permitted = armed(true);
    assert_eq!(
        permitted.run(&RecordingRunner::new(), &action()).label(),
        "executed"
    );
    assert_eq!(
        consulted.load(Ordering::SeqCst),
        0,
        "the guarded gate asked nothing"
    );
}

#[test]
fn conditions_stop_at_the_first_that_withholds() {
    let second = Arc::new(AtomicUsize::new(0));
    let gate = Gate::new(Config::execute(["read"]).expect("valid"))
        .with_condition(Fixed {
            name: "first_no",
            permits: false,
        })
        .with_condition(Counting {
            permits: true,
            consulted: Arc::clone(&second),
        });

    let outcome = gate.run(&RecordingRunner::new(), &action());
    assert_eq!(
        outcome,
        Outcome::Refused(Refusal::ConditionFailed { name: "first_no" })
    );
    assert_eq!(
        second.load(Ordering::SeqCst),
        0,
        "the conjunction must short-circuit, not evaluate and then discard"
    );
}

#[test]
fn a_second_allowlist_can_only_narrow() {
    let gate = Gate::new(Config::execute(["read", "write"]).expect("valid"))
        .with_condition(SecondAllowlist(vec!["read".to_owned()]));

    let runner = RecordingRunner::new();
    assert_eq!(gate.run(&runner, &action()).label(), "executed");

    // `write` passes the base allowlist and fails the second one: narrowed, not widened.
    let write = Action::new("write", "path=notes.txt");
    assert_eq!(
        gate.run(&runner, &write),
        Outcome::Refused(Refusal::ConditionFailed {
            name: "second_allowlist"
        })
    );
    assert_eq!(
        runner.calls(),
        1,
        "only the action both allowlists permitted ran"
    );
}

#[test]
fn a_kill_switch_withholds_everything_even_when_everything_else_permits() {
    let runner = RecordingRunner::new();
    let gate =
        Gate::new(Config::execute(["read"]).expect("valid")).with_condition(KillSwitch(true));
    let outcome = gate.run(&runner, &action());
    assert_eq!(
        outcome,
        Outcome::Refused(Refusal::ConditionFailed {
            name: "kill_switch"
        })
    );
    assert_eq!(runner.calls(), 0);

    // A disengaged switch is a no-op, not a grant: it leaves the base decision exactly as it was.
    let open =
        Gate::new(Config::execute(["read"]).expect("valid")).with_condition(KillSwitch(false));
    assert_eq!(open.run(&runner, &action()).label(), "executed");
}

#[test]
fn a_withheld_action_stays_withheld_with_many_extra_conditions_present() {
    // The order a deployment happens to add them in does not matter: withheld is withheld.
    let runner = RecordingRunner::new();
    let gate = Gate::new(Config::new(Mode::Echo, ["read"]).expect("valid"))
        .with_condition(KillSwitch(false))
        .with_condition(SecondAllowlist(vec!["read".to_owned()]))
        .with_condition(Fixed {
            name: "window_open",
            permits: true,
        });
    let outcome = gate.run(&runner, &action());
    assert!(outcome.withheld());
    assert_eq!(outcome.label(), "echo");
    assert_eq!(runner.calls(), 0);
}
