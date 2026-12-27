//! The pinned values, checked against the crate.
//!
//! `tests/vectors/reference.txt` holds what the reference implementation answered when it was run
//! over each scenario (the file's header says what was driven, what was stubbed and how the estate's
//! own names were kept out of it). Each test below rebuilds the scenario with generic role names,
//! asks this crate the same question, and compares the answer to the pinned value. A value that
//! moves has to move in the vector and in the port together, which is the whole reason the file
//! exists.
//!
//! Where the two implementations answer differently the line carries both answers - `ref=` and
//! `port=` - and the test asserts the port's side. Where the reference's guard is now the type's
//! job the line says `port=unrepresentable`, and the test asserts that the row still says so, so a
//! guard cannot quietly disappear from the record.

mod support;

use std::collections::BTreeMap;

use action_authorization::{
    Check, GateVerdict, LastAction, Mode, Outcome, Policy, Reading, Request, Severity, State,
    authorize,
};
use support::{ACTION, NOW, holding, policy, refusal};

/// The vector table, keyed by section and key.
type Table = BTreeMap<(String, String), String>;

fn table() -> Table {
    let text = include_str!("vectors/reference.txt");
    let mut rows = BTreeMap::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut parts = line.splitn(3, '|');
        let section = parts.next().expect("a section").to_owned();
        let key = parts.next().expect("a key").to_owned();
        let value = parts.next().unwrap_or("").to_owned();
        rows.insert((section, key), value);
    }
    rows
}

/// The whole pinned value for one row.
fn pinned<'a>(rows: &'a Table, section: &str, key: &str) -> &'a str {
    rows.get(&(section.to_owned(), key.to_owned()))
        .map(String::as_str)
        .unwrap_or_else(|| panic!("the vectors hold no {section}/{key}"))
}

/// The first token of a value, which is the answer when a line carries an explanation.
fn token(value: &str) -> &str {
    value.split_whitespace().next().unwrap_or("")
}

/// What the reference answered for one row, when the line records both answers.
fn reference_answer<'a>(rows: &'a Table, section: &str, key: &str) -> Option<&'a str> {
    let value = pinned(rows, section, key);
    value
        .starts_with("ref=")
        .then(|| token(&value["ref=".len()..]))
}

/// What this crate answers for one row: the `port=` side when the line records a deviation, and
/// the pinned value itself when the two implementations agree.
fn port_answer(rows: &Table, section: &str, key: &str) -> String {
    let value = pinned(rows, section, key);
    match value.find("port=") {
        Some(index) => token(&value[index + "port=".len()..]).to_owned(),
        None => value.to_owned(),
    }
}

/// The rows of one section, so a new line in the file is not silently untested.
fn section_keys(rows: &Table, section: &str) -> Vec<String> {
    rows.keys()
        .filter(|(name, _)| name == section)
        .map(|(_, key)| key.clone())
        .collect()
}

fn refused(section: &str, key: &str) -> String {
    let outcome = authorize(&build(section, key));
    assert!(
        !outcome.is_authorized(),
        "{section}/{key} was expected to refuse"
    );
    assert_eq!(outcome.action(), None, "{section}/{key}");
    outcome.code().to_owned()
}

/// Rebuild the scenario a row names.
fn build(section: &str, key: &str) -> Request {
    let measure = |budget: Reading<u64>, last: Reading<LastAction>| {
        holding()
            .with_actions_this_hour(budget)
            .with_last_action(last)
    };
    let never = Reading::known(LastAction::Never);
    let recent = Reading::known(LastAction::At(NOW - 60));

    match (section, key) {
        ("hold", "all") | ("floor", "reported_critical") => holding(),
        ("policy", "remediation_disabled") => {
            support::request_with(policy().with_remediation(false))
        }
        ("policy", "target_action_none") => {
            support::request_with(Policy::enforcing("none").with_max_actions_per_hour(3))
        }
        ("policy", "target_action_empty") => {
            support::request_with(Policy::enforcing("").with_max_actions_per_hour(3))
        }
        // The reference read the action out of the policy's remediation block; a policy that has
        // no action key and one whose block is absent are the same statement here: no action named.
        ("policy", "target_action_absent") | ("policy", "auto_remediation_absent") => {
            support::request_with(Policy::enforcing("").with_max_actions_per_hour(3))
        }
        ("policy", "policy_none") => {
            support::request_with(Policy::enforcing(ACTION).with_authority(false))
        }
        ("floor", "reported_error") => {
            support::request_of(policy(), support::verdict(), Severity::Error)
        }
        ("floor", "reported_warning") => {
            support::request_of(policy(), support::verdict(), Severity::Warning)
        }
        ("floor", "reported_info") => {
            support::request_of(policy(), support::verdict(), Severity::Info)
        }
        // A reported severity that is null is a severity this crate has no value for, and the
        // nearest constructible statement is the lowest one it does have.
        ("floor", "reported_null") => {
            support::request_of(policy(), support::verdict(), Severity::Info)
        }
        ("gate", "decision_none") | ("gate", "unavailable") => {
            support::request_of(policy(), GateVerdict::unavailable(), Severity::Critical)
        }
        ("gate", "action_none") => {
            support::request_of(policy(), GateVerdict::satisfied("none"), Severity::Critical)
        }
        ("gate", "threshold_failed") => support::request_of(
            policy(),
            GateVerdict::satisfied(ACTION).with_satisfied(false),
            Severity::Critical,
        ),
        ("gate", "other_action") => support::request_of(
            policy(),
            GateVerdict::satisfied("scale_out"),
            Severity::Critical,
        ),
        ("cooldown", "suppressed") => measure(Reading::known(0), recent),
        ("cooldown", "clear") => measure(Reading::known(0), never),
        ("cooldown", "no_store")
        | ("cooldown", "no_container")
        | ("cooldown", "no_fault_class") => measure(Reading::known(0), Reading::unread()),
        ("cooldown", "store_consulted") => measure(Reading::known(0), never),
        ("budget", "at_cap") => measure(Reading::known(3), never),
        ("budget", "over_cap") => measure(Reading::known(4), never),
        ("budget", "under_cap") | ("budget", "cap_1_count_0") => measure(Reading::known(0), never),
        ("budget", "cap_0_count_0") | ("budget", "cap_0_count_1") => {
            support::request_with(Policy::enforcing(ACTION).with_max_actions_per_hour(0))
                .with_actions_this_hour(Reading::known(0))
                .with_last_action(never)
        }
        ("budget", "count_null") => measure(Reading::unread(), never),
        ("budget", "count_string")
        | ("budget", "count_bool_true")
        | ("budget", "count_bool_false")
        | ("budget", "count_negative")
        | ("budget", "count_float") => measure(Reading::unread(), never),
        ("budget", "cap_absent") | ("budget", "cap_null") => {
            support::request_with(Policy::enforcing(ACTION))
                .with_actions_this_hour(Reading::known(0))
                .with_last_action(never)
        }
        ("budget", "cap_string")
        | ("budget", "cap_negative")
        | ("budget", "cap_bool")
        | ("budget", "cap_float") => support::request_with(Policy::enforcing(ACTION))
            .with_actions_this_hour(Reading::known(0))
            .with_last_action(never),
        ("order", "all_four") => support::request_of(
            policy().with_remediation(false),
            GateVerdict::satisfied("scale_out"),
            Severity::Error,
        )
        .with_actions_this_hour(Reading::known(3))
        .with_last_action(recent),
        ("order", "floor_gate_budget") => support::request_of(
            policy(),
            GateVerdict::satisfied("scale_out"),
            Severity::Error,
        )
        .with_actions_this_hour(Reading::known(3))
        .with_last_action(never),
        ("order", "gate_cooldown_budget") => support::request_of(
            policy(),
            GateVerdict::satisfied("scale_out"),
            Severity::Critical,
        )
        .with_actions_this_hour(Reading::known(3))
        .with_last_action(recent),
        ("order", "cooldown_budget") | ("order", "cooldown_before_budget") => {
            measure(Reading::known(3), recent)
        }
        ("order", "budget_only") => measure(Reading::known(3), never),
        ("order", "cooldown_only") => measure(Reading::known(0), recent),
        ("order", "floor_only") => {
            support::request_of(policy(), support::verdict(), Severity::Error)
        }
        ("order", "gate_only") => support::request_of(
            policy(),
            GateVerdict::satisfied("scale_out"),
            Severity::Critical,
        ),
        (section, key) => {
            panic!("the vectors hold {section}/{key}, which this test does not build")
        }
    }
}

// --------------------------------------------------------------------------- #
// A. every condition holding
// --------------------------------------------------------------------------- #

// ported: tests/test_enforce_semantics.py::"happy: exactly one restart call"
#[test]
fn the_all_holding_scenario_matches_its_pinned_values() {
    let rows = table();
    let outcome: Outcome = authorize(&build("hold", "all"));

    assert_eq!(
        pinned(&rows, "hold", "all.fire") == "True",
        outcome.is_authorized()
    );
    assert_eq!(pinned(&rows, "hold", "all.reason"), outcome.code());
    assert_eq!(
        Some(pinned(&rows, "hold", "all.action")),
        outcome.action(),
        "the action is the policy's"
    );
    assert!(outcome.checks().is_authorized());
    for check in Check::ORDER {
        assert_eq!(
            outcome.checks().state(check),
            State::Held,
            "{} was pinned as holding",
            check
        );
    }
}

// --------------------------------------------------------------------------- #
// B. one condition failing alone
// --------------------------------------------------------------------------- #

// ported: tests/test_enforce_semantics.py::"remediation disabled: no restart even if the stub would approve"
#[test]
fn the_policy_section_matches_its_pinned_values() {
    let rows = table();
    for key in section_keys(&rows, "policy") {
        if let Some(reason) = key.strip_suffix(".reason") {
            assert_eq!(
                port_answer(&rows, "policy", &format!("{reason}.reason")),
                refused("policy", reason),
                "policy/{reason}"
            );
            assert_eq!(
                reference_answer(&rows, "policy", &format!("{reason}.reason")),
                None,
                "the two implementations agree on policy/{reason}"
            );
        }
    }
    // The reference echoed the action as the string "none" on a refusal; this crate answers no
    // action at all.
    assert_eq!(pinned(&rows, "policy", "target_action_none.action"), "none");
    assert_eq!(
        authorize(&build("policy", "target_action_none")).action(),
        None
    );
}

#[test]
fn the_floor_section_matches_its_pinned_values() {
    let rows = table();
    for key in section_keys(&rows, "floor") {
        let Some(name) = key.strip_suffix(".reason") else {
            continue;
        };
        let outcome = authorize(&build("floor", name));
        if port_answer(&rows, "floor", &format!("{name}.reason")) == "authorized" {
            assert!(outcome.is_authorized(), "floor/{name}");
            assert_eq!(outcome.code(), "authorized");
        } else {
            assert_eq!(
                port_answer(&rows, "floor", &format!("{name}.reason")),
                outcome.code(),
                "floor/{name}"
            );
            assert_eq!(
                reference_answer(&rows, "floor", &format!("{name}.reason")),
                Some("reported_severity_not_critical"),
                "floor/{name} records both answers"
            );
        }
        // Whatever the code, the decision is the reference's: only a reported critical fires.
        assert_eq!(
            name == "reported_critical",
            outcome.is_authorized(),
            "floor/{name}"
        );
    }
}

// ported: tests/test_enforce_semantics.py::"model contradicts policy"
#[test]
fn the_gate_section_matches_its_pinned_values() {
    let rows = table();
    for key in section_keys(&rows, "gate") {
        let Some(name) = key.strip_suffix(".reason") else {
            continue;
        };
        assert_eq!(
            port_answer(&rows, "gate", &format!("{name}.reason")),
            refused("gate", name),
            "gate/{name}"
        );
    }
    assert_eq!(pinned(&rows, "gate", "other_action.action"), "none");
    assert_eq!(authorize(&build("gate", "other_action")).action(), None);
}

#[test]
fn the_cooldown_section_matches_its_pinned_values() {
    let rows = table();
    for key in section_keys(&rows, "cooldown") {
        let Some(name) = key.strip_suffix(".reason") else {
            continue;
        };
        let outcome = authorize(&build("cooldown", name));
        let expected = port_answer(&rows, "cooldown", &format!("{name}.reason"));
        match expected.as_str() {
            "authorized" => assert!(outcome.is_authorized(), "cooldown/{name}"),
            // A scenario the port has no equivalent for: the reference keyed its cooldown on a
            // fault class, and this crate is handed a reading.
            "not_applicable" => continue,
            stricter => {
                assert_eq!(stricter, outcome.code(), "cooldown/{name}");
                // The line records both answers, and they differ: this is where the port is
                // stricter than the reference. For the two no-store arms the reference allowed
                // the action; for the suppressed arm it refused for the same reason under another
                // name.
                let recorded = reference_answer(&rows, "cooldown", &format!("{name}.reason"))
                    .expect("a deviation records the reference's answer too");
                assert_ne!(recorded, stricter, "cooldown/{name} is a real deviation");
                if name.starts_with("no_") {
                    assert_eq!(recorded, "authorized", "cooldown/{name}");
                }
            }
        }
    }
    // The reference asked a store and keyed on a fault class; this crate is handed a reading and
    // calls nothing.
    assert_eq!(
        port_answer(&rows, "cooldown", "no_fault_class.reason"),
        "not_applicable"
    );
    assert_eq!(port_answer(&rows, "cooldown", "store_consulted"), "none");
}

// ported: tests/test_enforce_semantics.py::"gate check: count == cap does not fire"
// ported: tests/test_enforce_semantics.py::"gate check: a missing cap is not assumed unlimited"
#[test]
fn the_budget_section_matches_its_pinned_values() {
    let rows = table();
    for key in section_keys(&rows, "budget") {
        let Some(name) = key.strip_suffix(".reason") else {
            continue;
        };
        let outcome = authorize(&build("budget", name));
        let expected = port_answer(&rows, "budget", &format!("{name}.reason"));
        match expected.as_str() {
            "authorized" => assert!(outcome.is_authorized(), "budget/{name}"),
            "unrepresentable" => {
                // The reference's run-time guard is the type's job: a count that is not a
                // non-negative integer cannot be handed to this crate at all. What is assertable
                // is that the row still records the guard, and that the nearest constructible
                // state refuses rather than passing - an unread count for a count, an undeclared
                // cap for a cap - so a broken value never becomes a generous one.
                assert_eq!(
                    reference_answer(&rows, "budget", &format!("{name}.reason")),
                    Some("budget_exhausted"),
                    "budget/{name} records both answers"
                );
                let nearest = if name.starts_with("cap_") {
                    "budget_cap_missing"
                } else {
                    "budget_unread"
                };
                assert_eq!(outcome.code(), nearest, "budget/{name}");
            }
            other => assert_eq!(other, outcome.code(), "budget/{name}"),
        }
    }
    // The two deviations the story names, on the record.
    assert_eq!(
        reference_answer(&rows, "budget", "count_null.reason"),
        Some("budget_exhausted")
    );
    assert_eq!(
        port_answer(&rows, "budget", "count_null.reason"),
        "budget_unread"
    );
    assert_eq!(
        reference_answer(&rows, "budget", "cap_absent.reason"),
        Some("budget_exhausted")
    );
    assert_eq!(
        port_answer(&rows, "budget", "cap_absent.reason"),
        "budget_cap_missing"
    );
}

// --------------------------------------------------------------------------- #
// C. which refusal comes back
// --------------------------------------------------------------------------- #

#[test]
fn the_order_section_matches_its_pinned_values() {
    let rows = table();
    for key in section_keys(&rows, "order") {
        if let Some(name) = key.strip_suffix(".reason") {
            let outcome = authorize(&build("order", name));
            assert_eq!(
                port_answer(&rows, "order", &format!("{name}.reason")),
                outcome.code(),
                "order/{name}"
            );
            assert_eq!(outcome.action(), None, "order/{name}");
        } else if key == "all_four.action" {
            // The reference echoed the action as the string "none" on a refusal; this crate
            // answers no action at all.
            assert_eq!(pinned(&rows, "order", &key), "none");
            assert_eq!(authorize(&build("order", "all_four")).action(), None);
        } else if key == "cooldown_before_budget" {
            // The order row itself: the cooldown is answered before the budget.
            assert_eq!(pinned(&rows, "order", &key), "True");
            let outcome = authorize(&build("order", "cooldown_before_budget"));
            assert_eq!(outcome.code(), "cooldown_active");
            assert_eq!(refusal(&outcome).check(), Check::Cooldown);
        } else {
            panic!("the vectors hold order/{key}, which this test does not know");
        }
    }
}

// --------------------------------------------------------------------------- #
// D. whether the gate has authority at all
// --------------------------------------------------------------------------- #

// ported: tests/test_primary_input.py::"reason names the missing authority"
#[test]
fn the_authority_section_matches_its_pinned_values() {
    let rows = table();
    let enforcing = || Policy::enforcing(ACTION);
    for key in section_keys(&rows, "authority") {
        let policy = match key.as_str() {
            "enforce_no_shadow" => enforcing(),
            "enforce_shadow" | "shadow_mode" => enforcing().with_shadow(true),
            "observe_no_shadow" => enforcing().with_mode(Mode::Shadow),
            "disabled_enforce" | "policy_none" | "absent" => enforcing().with_authority(false),
            // The reference's policy carried no mode key at all, which is not `enforce`.
            "enforce_only" | "enabled_only" => enforcing().with_mode(Mode::Shadow),
            other => panic!("the vectors hold authority/{other}, which this test does not build"),
        };
        assert_eq!(
            (pinned(&rows, "authority", &key) == "True"),
            policy.authority_granted(),
            "authority/{key}"
        );
    }
}

// --------------------------------------------------------------------------- #
// E. the hourly counter the caller loads
// --------------------------------------------------------------------------- #

// ported: tests/test_enforce_semantics.py::"file counter: second call in the same hour does not fire"
#[test]
fn the_counter_section_matches_its_pinned_values() {
    let rows = table();
    for key in section_keys(&rows, "counter") {
        let value = pinned(&rows, "counter", &key);
        let budget = if value == "None" {
            // A store that could not be read is not a store that answered zero.
            Reading::unread()
        } else {
            Reading::known(
                value
                    .parse::<u64>()
                    .unwrap_or_else(|_| panic!("counter/{key} is not a count: {value:?}")),
            )
        };
        let outcome = authorize(&holding().with_actions_this_hour(budget));
        if value == "None" {
            assert_eq!(outcome.code(), "budget_unread", "counter/{key}");
        } else {
            assert!(
                outcome.is_authorized(),
                "counter/{key}: {value} is below the cap"
            );
        }
    }
}

// --------------------------------------------------------------------------- #
// F. the file itself
// --------------------------------------------------------------------------- #

#[test]
fn every_line_is_well_formed_and_every_deviation_records_both_answers() {
    let rows = table();
    assert!(rows.len() > 60, "the table lost rows: {}", rows.len());
    for (section, _) in rows.keys() {
        assert!(
            [
                "hold",
                "policy",
                "floor",
                "gate",
                "cooldown",
                "budget",
                "order",
                "authority",
                "counter"
            ]
            .contains(&section.as_str()),
            "unknown section {section}"
        );
    }
    for ((section, key), value) in &rows {
        assert!(!value.is_empty(), "{section}/{key} has no value");
        if value.starts_with("ref=") {
            assert!(
                value.contains("port="),
                "{section}/{key} records the reference's answer without the port's"
            );
        }
    }
    // The three deviations the story names are all on the record.
    let deviations: Vec<&str> = rows
        .iter()
        .filter(|(_, value)| value.contains("port=unrepresentable"))
        .map(|((_, key), _)| key.as_str())
        .collect();
    assert_eq!(
        deviations.len(),
        9,
        "nine type-level guards: {deviations:?}"
    );
    assert!(deviations.contains(&"count_negative.reason"));
    assert!(deviations.contains(&"cap_bool.reason"));
}
