//! The pinned vectors, driven against this crate.
//!
//! Every value in `tests/vectors/fanout.json` was produced by running the reference fan-out under
//! `asyncio.run` with a fake writer, a recording sleep and a fixed marker table, so the vectors are
//! the reference's answers and not this port's guesses. One scenario per reference test shape in
//! `tests/test_fanout.py`, plus the marker table and the aggregate table.
//!
//! Where the port answers differently from the reference, the entry carries both answers on one
//! line: `reference_status` beside `port_status` in a scenario, `reference` beside `port` in the
//! aggregate table, with a `why` for the difference. Everywhere else the two agree and the entry
//! carries one answer.

use std::collections::BTreeMap;

use fanout_ledger::{
    BackendWriter, Delay, DoublingBackoff, Failure, Ledger, Markers, RetryPolicy, Sleeper, Stage,
    Target, TargetResult, WriterSource, fan_out,
};
use serde_json::Value;

fn document() -> Value {
    serde_json::from_str(include_str!("vectors/fanout.json")).expect("the vector file parses")
}

fn field<'a>(value: &'a Value, key: &str) -> &'a Value {
    value.get(key).expect("the vector carries this field")
}

fn text<'a>(value: &'a Value, key: &str) -> &'a str {
    field(value, key)
        .as_str()
        .expect("the vector field is a string")
}

fn strings(value: &Value) -> Vec<&str> {
    value
        .as_array()
        .expect("an array of strings")
        .iter()
        .map(|item| item.as_str().expect("a string"))
        .collect()
}

fn expected_answer(entry: &Value) -> &str {
    // The port's answer when the vector records one, the reference's otherwise.
    entry
        .get("port")
        .and_then(Value::as_str)
        .unwrap_or_else(|| text(entry, "reference"))
}

fn target(name: &str) -> Target {
    Target::parse(name).expect("a well-formed target")
}

/// One scripted step of a fake writer.
#[derive(Debug, Clone)]
enum Step {
    Accept(String),
    Fail(Failure),
}

fn step(raw: &str) -> Step {
    if let Some(url) = raw.strip_prefix("accept ") {
        Step::Accept(url.to_owned())
    } else if let Some(rest) = raw.strip_prefix("fail transient ") {
        Step::Fail(Failure::transient(rest))
    } else if let Some(rest) = raw.strip_prefix("fail permanent ") {
        Step::Fail(Failure::permanent(rest))
    } else if let Some(rest) = raw.strip_prefix("fail unclassified ") {
        Step::Fail(Failure::unclassified(rest))
    } else {
        panic!("the vector holds a step this harness does not know: {raw:?}")
    }
}

/// A writer that plays its script, repeating the last step once the script runs out.
struct Script {
    steps: Vec<Step>,
    cursor: usize,
}

impl Script {
    fn new(steps: Vec<Step>) -> Self {
        Self { steps, cursor: 0 }
    }

    fn next(&mut self) -> Step {
        let index = self.cursor.min(self.steps.len().saturating_sub(1));
        self.cursor += 1;
        self.steps
            .get(index)
            .cloned()
            .unwrap_or_else(|| Step::Accept("https://unscripted.example/no-vector".to_owned()))
    }
}

impl BackendWriter<String> for Script {
    fn write(&mut self, _target: &Target, _payload: &String) -> Result<String, Failure> {
        match self.next() {
            Step::Accept(url) => Ok(url),
            Step::Fail(failure) => Err(failure),
        }
    }
}

/// The writer source a scenario is driven through, with the calls it made counted.
struct Source {
    scripts: BTreeMap<String, Script>,
    unavailable: BTreeMap<String, Vec<Failure>>,
    calls: BTreeMap<String, u32>,
}

impl Source {
    fn from_vector(scenario: &Value) -> Self {
        let mut scripts = BTreeMap::new();
        if let Some(map) = field(scenario, "steps").as_object() {
            for (name, steps) in map {
                let steps: Vec<Step> = strings(steps).into_iter().map(step).collect();
                scripts.insert(name.clone(), Script::new(steps));
            }
        }
        let mut unavailable = BTreeMap::new();
        if let Some(map) = field(scenario, "writer_failures").as_object() {
            for (name, failures) in map {
                let failures: Vec<Failure> = strings(failures)
                    .into_iter()
                    .map(|raw| match step(&format!("fail {raw}")) {
                        Step::Fail(failure) => failure,
                        Step::Accept(_) => panic!("a writer failure is not an acceptance"),
                    })
                    .collect();
                unavailable.insert(name.clone(), failures);
            }
        }
        Self {
            scripts,
            unavailable,
            calls: BTreeMap::new(),
        }
    }

    fn calls(&self, name: &str) -> u32 {
        self.calls.get(name).copied().unwrap_or(0)
    }
}

impl WriterSource<String> for Source {
    fn writer_for(&mut self, target: &Target) -> Result<&mut dyn BackendWriter<String>, Failure> {
        let name = target.as_str();
        *self.calls.entry(name.to_owned()).or_insert(0) += 1;
        if let Some(queue) = self.unavailable.get_mut(name)
            && !queue.is_empty()
        {
            return Err(queue.remove(0));
        }
        match self.scripts.get_mut(name) {
            Some(script) => Ok(script),
            None => Err(Failure::permanent(format!(
                "no writer is scripted for target {name}"
            ))),
        }
    }
}

/// The sleep seam, recording what the crate asked for.
#[derive(Debug, Default)]
struct Recorder {
    delays: Vec<u64>,
}

impl Sleeper for Recorder {
    fn sleep(&mut self, delay: Delay) {
        self.delays.push(delay.millis());
    }
}

fn markers(scenario: &Value, doc: &Value) -> Markers {
    if text(scenario, "markers") == "empty" {
        Markers::new(Vec::<String>::new()).expect("an empty marker table")
    } else {
        Markers::new(strings(field(doc, "markers_default"))).expect("the reference's marker table")
    }
}

fn run(scenario: &Value, doc: &Value) -> (Ledger, Source, Recorder) {
    let wanted: Vec<Target> = strings(field(scenario, "targets"))
        .into_iter()
        .map(target)
        .collect();
    let payload_targets = strings(field(scenario, "payloads"));
    let mut payloads: BTreeMap<Target, String> = BTreeMap::new();
    for one in &wanted {
        if payload_targets.contains(&one.as_str()) {
            payloads.insert(one.clone(), format!("payload for {one}"));
        }
    }

    let policy = field(scenario, "policy");
    let attempts = field(policy, "max_attempts")
        .as_u64()
        .expect("an attempt budget") as u32;
    let base = field(policy, "base_millis").as_u64().expect("a base delay");
    let policy = RetryPolicy::new(
        attempts,
        DoublingBackoff::new(Delay::from_millis(base)),
        markers(scenario, doc),
    )
    .expect("a retry policy");

    let mut source = Source::from_vector(scenario);
    let mut recorder = Recorder::default();
    let ledger = fan_out(&wanted, &payloads, &mut source, &policy, &mut recorder)
        .expect("the fan-out is accepted");
    (ledger, source, recorder)
}

fn url_of(result: &TargetResult) -> Option<&str> {
    match result.outcome() {
        fanout_ledger::Outcome::Accepted { url } => Some(url),
        _ => None,
    }
}

/// Every scenario the reference was driven through, checked value by value.
#[test]
fn every_scenario_matches_the_reference() {
    let doc = document();
    let scenarios = doc["scenarios"].as_array().expect("scenarios");
    assert_eq!(
        scenarios.len(),
        15,
        "the reference was driven through 15 shapes"
    );

    for scenario in scenarios {
        let name = text(scenario, "name");
        let (ledger, source, recorder) = run(scenario, &doc);
        let reference = field(scenario, "reference");

        // The scenario records the reference's status and, where the port differs, its own
        // answer beside it on the same entry.
        let expected_status = reference
            .get("port_status")
            .and_then(Value::as_str)
            .unwrap_or_else(|| text(reference, "status"));
        assert_eq!(
            ledger.status().as_str(),
            expected_status,
            "scenario {name}: status"
        );

        let rows = strings_of_rows(reference);
        assert_eq!(
            ledger.results().len(),
            rows.len(),
            "scenario {name}: one row per requested target"
        );

        for row in &rows {
            let one = target(text(row, "target"));
            let result = ledger
                .result_for(&one)
                .unwrap_or_else(|| panic!("scenario {name}: no row for target {one}"));

            assert_eq!(
                result.outcome().label(),
                text(row, "port_outcome"),
                "scenario {name}: outcome for {one}"
            );

            let reference_retries = field(row, "reference_retries")
                .as_u64()
                .expect("a retry count") as u32;
            let expected_attempts = if result.outcome().requires_attempt() {
                reference_retries + 1
            } else {
                0
            };
            assert_eq!(
                result.attempts(),
                expected_attempts,
                "scenario {name}: attempts for {one}"
            );
            assert_eq!(
                result.retries(),
                reference_retries,
                "scenario {name}: retries for {one}"
            );

            if !field(row, "url").is_null() {
                assert_eq!(
                    url_of(result),
                    Some(text(row, "url")),
                    "scenario {name}: address for {one}"
                );
            }

            if matches!(result.outcome().label(), "refused" | "abandoned") {
                let expected_stage = match field(row, "port_stage").as_str() {
                    Some("writer") => Stage::Writer,
                    _ => Stage::Write,
                };
                assert_eq!(
                    result.stage(),
                    Some(expected_stage),
                    "scenario {name}: stage for {one}"
                );
            }

            let reference_error = field(row, "reference_error");
            let detail = result.outcome().detail();
            if field(row, "detail_from_reference").as_bool() == Some(true) {
                assert_eq!(
                    detail,
                    reference_error.as_str(),
                    "scenario {name}: detail for {one}"
                );
            } else {
                assert!(
                    detail.is_some_and(|detail| !detail.trim().is_empty()),
                    "scenario {name}: the port states its own reason for {one}"
                );
            }
        }

        for (one, count) in field(reference, "calls").as_object().expect("a call table") {
            assert_eq!(
                u64::from(source.calls(one)),
                count.as_u64().expect("a count"),
                "scenario {name}: writes attempted for {one}"
            );
        }

        let expected_sleeps: Vec<u64> = field(reference, "sleeps_millis")
            .as_array()
            .expect("a delay list")
            .iter()
            .map(|delay| delay.as_u64().expect("a delay"))
            .collect();
        assert_eq!(
            recorder.delays, expected_sleeps,
            "scenario {name}: the waits the policy asked for"
        );
    }
}

fn strings_of_rows(reference: &Value) -> Vec<&Value> {
    field(reference, "rows")
        .as_array()
        .expect("a row list")
        .iter()
        .collect()
}

/// Every marker probe, in both directions and with the table empty.
#[test]
fn every_classification_probe_matches_the_reference() {
    let doc = document();
    let probes = doc["classification"].as_array().expect("probes");
    assert!(probes.len() >= 13);

    for probe in probes {
        let detail = text(probe, "detail");
        let table = match text(probe, "markers") {
            "empty" => Markers::new(Vec::<String>::new()).expect("an empty table"),
            _ => Markers::new(strings(field(&doc, "markers_default"))).expect("a marker table"),
        };
        let failure = match probe.get("declared").and_then(Value::as_str) {
            Some("transient") => Failure::transient(detail),
            Some("permanent") => Failure::permanent(detail),
            _ => Failure::unclassified(detail),
        };
        let classification = table.classify(&failure);
        assert_eq!(
            classification.class().as_str(),
            expected_answer(probe),
            "detail {detail:?} with the {} marker table",
            text(probe, "markers")
        );
        if probe.get("declared").and_then(Value::as_str).is_none() {
            // A marker, when one decided, is the only reason recorded.
            assert!(
                classification.is_transient() == classification.matched().is_some(),
                "detail {detail:?}: a marker is named exactly when one decided"
            );
        } else {
            assert_eq!(
                classification.matched(),
                None,
                "detail {detail:?}: a declaration was not decided by a marker"
            );
        }
    }
}

fn row_for(label: &str, one: &Target) -> TargetResult {
    match label {
        "accepted" => TargetResult::accepted(one.clone(), "https://example.test/1", 1),
        "refused" => TargetResult::refused(one.clone(), Stage::Write, "the target refused it", 1),
        "abandoned" => TargetResult::abandoned(one.clone(), Stage::Write, "503", 3),
        "skipped" => TargetResult::skipped(one.clone(), "no payload was supplied"),
        "unreported" => Ok(TargetResult::unreported(one.clone())),
        other => panic!("the vector names an outcome this harness does not know: {other:?}"),
    }
    .expect("a consistent row")
}

/// Every aggregate shape, including the two the port answers differently.
#[test]
fn every_aggregate_shape_matches_the_reference() {
    let doc = document();
    let cases = doc["aggregate"].as_array().expect("aggregate cases");
    assert!(cases.len() >= 10);

    for case in cases {
        let labels = strings(field(case, "rows"));
        let requested: Vec<Target> = (0..labels.len())
            .map(|index| target(&format!("target-{index}")))
            .collect();
        let rows: Vec<TargetResult> = labels
            .iter()
            .zip(&requested)
            .map(|(label, one)| row_for(label, one))
            .collect();
        let ledger = Ledger::from_results(&requested, rows).expect("a ledger");
        assert_eq!(
            ledger.status().as_str(),
            expected_answer(case),
            "rows {labels:?}"
        );
    }
}

/// The one place the port and the reference disagree carries both answers on one line.
#[test]
fn the_disagreement_is_recorded_with_both_answers() {
    let doc = document();
    let mut found = 0;
    for case in doc["aggregate"].as_array().expect("aggregate cases") {
        let reference = text(case, "reference");
        let port = case.get("port").and_then(Value::as_str);
        if let Some(port) = port {
            found += 1;
            assert_ne!(port, reference, "a recorded difference is a difference");
            assert!(
                !text(case, "why").trim().is_empty(),
                "a recorded difference says why"
            );
            assert_eq!(
                strings(field(case, "rows")).first().copied(),
                Some("accepted"),
                "the difference is about a ledger where something was accepted"
            );
        }
    }
    assert_eq!(found, 2, "the reference and the port differ in two shapes");
}
