//! The port against the reference's own answers.
//!
//! `tests/vectors/scenarios.json` is a case table: channel declarations, posts and health readings.
//! `tests/vectors/reference.json` records, for each case, what the reference implementation answered
//! when a script outside this repository drove it over that table, and what this crate answered with
//! the same table. Both sides read the same scenarios, so neither has a private set of cases.
//!
//! The test holds three things at once:
//!
//! - every case still answers what the port side of its row says, so behaviour cannot drift without
//!   the row moving with it;
//! - a row where the two answers agree carries no `diverges` field;
//! - a row where they differ carries the reason, and the two answers really do differ - so a
//!   divergence is declared rather than discovered, and a row cannot claim one it does not have.
//!
//! Nothing here loosens: where the reference refused to carry a fact (an omission, a refusal), the
//! port may only differ by saying more, and the row's `diverges` says what it says.

mod support;

use serde_json::Value;

/// Cases the contract names, which the table must keep covering.
const REQUIRED: &[&str] = &[
    "empty_channel",
    "tag_filter_admits",
    "score_at_threshold",
    "epistemic_filter",
    "bots_only",
    "all_four_combined",
    "dedupe_sparse_copy_first",
    "sort_tie_break",
    "offline_bridge_annotate",
    "offline_bridge_drop",
    "degraded_bridge_drop",
    "unmeasured_bridge_annotate",
    "unmeasured_bridge_drop",
    "two_sources_one_annotated",
    "dispatch_healthy",
    "dispatch_degraded",
    "dispatch_offline_reroute",
    "dispatch_offline_refuse",
    "dispatch_unmeasured_reroute",
    "dispatch_unmeasured_refuse",
    "dispatch_mixed",
    "health_unmeasured",
    "health_empty_channel",
];

fn cases(value: &Value) -> &[Value] {
    value["cases"].as_array().expect("a case list")
}

fn name(value: &Value) -> &str {
    value["case"].as_str().expect("a case name")
}

/// Whether the two answers agree in the fields a dispatch row compares.
///
/// The two sides count warnings differently - the reference warns on a reroute and on a degraded
/// bridge, the port states a reroute on the route itself - so a dispatch row compares routes and
/// exclusions, and its warning counts are recorded rather than compared.
fn agrees(kind: &str, reference: &Value, port: &Value) -> bool {
    match kind {
        "dispatch" => {
            reference["routes"] == port["routes"] && reference["excluded"] == port["excluded"]
        }
        _ => reference == port,
    }
}

#[test]
fn the_table_still_covers_every_arm_the_contract_names() {
    let table = support::load("reference.json");
    let present = cases(&table).iter().map(name).collect::<Vec<&str>>();
    let missing = REQUIRED
        .iter()
        .filter(|required| !present.contains(required))
        .collect::<Vec<&&str>>();
    assert!(
        missing.is_empty(),
        "cases missing from the table: {missing:?}"
    );
}

#[test]
fn the_port_answers_every_case_as_recorded_and_states_every_divergence() {
    let scenarios = support::load("scenarios.json");
    let table = support::load("reference.json");
    let scenario_cases = cases(&scenarios);
    let rows = cases(&table);

    assert_eq!(
        scenarios["case_count"].as_u64(),
        Some(scenario_cases.len() as u64),
        "the scenario table's own count disagrees with its rows"
    );
    assert_eq!(
        table["case_count"].as_u64(),
        Some(rows.len() as u64),
        "the answer table's own count disagrees with its rows"
    );
    assert_eq!(
        scenario_cases.len(),
        rows.len(),
        "the scenario table and the answer table describe different case sets"
    );

    let mut problems = Vec::new();
    for (scenario, row) in scenario_cases.iter().zip(rows) {
        let case = name(scenario);
        assert_eq!(case, name(row), "the two tables are not in the same order");

        let computed = support::answer(scenario);
        let port = &row["port"];
        if &computed != port {
            problems.push(format!("{case}: answered {computed}, recorded {port}"));
        }

        let reference = &row["reference"];
        let kind = scenario["kind"].as_str().expect("a kind");
        let same = agrees(kind, reference, port);
        match row.get("diverges").and_then(Value::as_str) {
            Some(reason) => {
                if same {
                    problems.push(format!(
                        "{case}: a divergence is declared, but both answers are {port}"
                    ));
                }
                if reason.trim().is_empty() {
                    problems.push(format!("{case}: the stated reason is empty"));
                }
            }
            None => {
                if !same {
                    problems.push(format!(
                        "{case}: the answers differ and no reason is stated; reference \
                         {reference}, port {port}"
                    ));
                }
            }
        }
    }
    assert!(problems.is_empty(), "\n{}", problems.join("\n"));
}
