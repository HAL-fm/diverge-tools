//! The port against the reference's own answers.
//!
//! `tests/vectors/` carries what the reference implementation answered for a fixed table of cases,
//! recorded by driving that implementation directly. Each `check` below names the case, the answer the
//! **reference** gave - asserted against the file, so a regenerated vector that changed is a test
//! failure rather than a silently updated expectation - and the answer the **port** gives, so every
//! deliberate divergence is visible on one line.
//!
//! The four files are:
//!
//! - `ledger_fields.json`: the field names and the order the reference declared them in;
//! - `agreement.json`: agree, disagree and no-verdict cases;
//! - `archive.json`: where a line is filed, and by what right;
//! - `lines.json`: one whole line and the cases a port can decide differently, including the
//!   reference's own record for the same decision.
//!
//! The reference is not public, so the driver is described in each file rather than shipped.

mod support;

use std::collections::BTreeMap;

use serde_json::Value as Json;
use shadow_decision_ledger::{
    Agreement, Archive, Decision, Disagreement, Envelope, Field, LedgerLine, Refusal, RuleOutcome,
    Timestamp, Value, Verdict,
};
use support::*;

/// One recorded case: the reference's answer and the port's.
struct Recorded {
    reference: String,
    port: String,
    note: String,
}

/// Read one vector file.
fn vectors(name: &str) -> Json {
    let path = format!("{}/tests/vectors/{name}.json", env!("CARGO_MANIFEST_DIR"));
    let text = std::fs::read_to_string(&path).unwrap_or_else(|error| panic!("{path}: {error}"));
    serde_json::from_str(&text).unwrap_or_else(|error| panic!("{path}: {error}"))
}

/// The cases in one vector file, by name.
fn cases(name: &str) -> BTreeMap<String, Recorded> {
    let document = vectors(name);
    let list = document["cases"]
        .as_array()
        .unwrap_or_else(|| panic!("{name} has no case list"));
    list.iter()
        .map(|case| {
            let read = |key: &str| {
                case[key]
                    .as_str()
                    .unwrap_or_else(|| panic!("{name}: a case is missing {key}: {case}"))
                    .to_owned()
            };
            (
                read("case"),
                Recorded {
                    reference: read("reference"),
                    port: read("port"),
                    note: read("note"),
                },
            )
        })
        .collect()
}

/// The recorded case, or a panic saying which one is missing.
fn recorded<'a>(cases: &'a BTreeMap<String, Recorded>, case: &str) -> &'a Recorded {
    cases
        .get(case)
        .unwrap_or_else(|| panic!("the vectors have no case {case:?}"))
}

/// Assert the reference's recorded answer and the port's answer for one case.
fn check(cases: &BTreeMap<String, Recorded>, case: &str, reference: &str, port: &str) {
    let found = recorded(cases, case);
    assert_eq!(
        found.reference, reference,
        "the reference's answer for {case} moved"
    );
    assert_eq!(
        found.port, port,
        "the port disagrees with the reference on {case} ({})",
        found.note
    );
    assert!(!found.note.is_empty(), "{case} says why it is a case");
}

/// Assert that the port deliberately diverges: the reference's recorded answer and the port's differ.
fn diverges(cases: &BTreeMap<String, Recorded>, case: &str, reference: &str, port: &str) {
    let found = recorded(cases, case);
    assert_eq!(
        found.reference, reference,
        "the reference's answer for {case} moved"
    );
    assert_eq!(found.port, port, "the port's answer for {case} moved");
    assert_ne!(
        port, reference,
        "{case} no longer diverges, but the vectors say it does: {}",
        found.note
    );
}

/// How a line records an agreement, or that the verdict was refused.
fn verdict_answer(verdict: Result<Verdict, Refusal>, rule: &RuleOutcome) -> String {
    match verdict {
        Ok(verdict) => agreement_answer(Agreement::between(&verdict, rule)),
        Err(refusal) => format!("refused:{}", refusal.code()),
    }
}

/// How an archive resolution answers, or that the prefix was refused.
fn archive_answer(tenant: Option<&str>, platform: Option<&str>) -> String {
    match Archive::resolve(tenant, platform) {
        Ok(archive) => {
            let prefix = archive
                .prefix()
                .map_or_else(|| "-".to_owned(), ToString::to_string);
            format!("{} {prefix}", archive.source().label())
        }
        Err(refusal) => format!("refused:{}", refusal.code()),
    }
}

/// The destinations a line records, in the order the line records them.
fn dispatched_of(line: &LedgerLine) -> String {
    let outcome = line
        .field(Field::RuleOutcome)
        .and_then(Value::as_object)
        .expect("a rule outcome");
    let dispatched = outcome
        .iter()
        .find(|(key, _)| key == "dispatched_to")
        .and_then(|(_, value)| value.as_list())
        .expect("a destination list");
    let names: Vec<&str> = dispatched.iter().filter_map(Value::as_text).collect();
    format!("dispatched_to=[{}]", names.join(","))
}

#[test]
fn the_declared_field_set_is_the_allow_list_the_reference_wrote() {
    let document = vectors("ledger_fields");
    let declared: Vec<&str> = document["declaration_order"]
        .as_array()
        .expect("a field list")
        .iter()
        .map(|name| name.as_str().expect("a field name"))
        .collect();

    // The port's declaration is the reference's list, in the reference's order, with no name added,
    // dropped, renamed or reordered.
    assert_eq!(
        Field::ALL
            .iter()
            .map(|field| field.name())
            .collect::<Vec<&str>>(),
        declared,
        "the field set is the allow-list"
    );
    assert_eq!(Field::COUNT, declared.len());
    assert_eq!(document["field_count"].as_u64(), Some(31));
    assert_eq!(declared.len(), 31, "thirty-one declared fields");

    // The reference built its record in a third order and wrote a fourth (sorted keys). Neither is
    // the port's: a line's order is the declaration above, and nothing else.
    let construction: Vec<&str> = document["reference_construction_order"]
        .as_array()
        .expect("a construction order")
        .iter()
        .map(|name| name.as_str().expect("a field name"))
        .collect();
    assert_eq!(
        construction.len(),
        32,
        "the reference's record held 32 keys"
    );
    assert_ne!(
        construction, declared,
        "the reference built in another order"
    );
    let mut sorted = construction.clone();
    sorted.sort_unstable();
    assert_ne!(construction, sorted, "and its on-disk order was a sort");
}

#[test]
fn the_reference_record_carries_one_field_the_allow_list_does_not() {
    // The reference kept one field outside its own allow-list: prose, for a tenant's own archive
    // only. Every other key it wrote is one this port declares.
    let document = vectors("lines");
    let record = document["reference_record"]
        .as_object()
        .expect("the reference's record");
    assert_eq!(record.len(), 32);
    for key in record.keys() {
        if key == "reason_detail_full" {
            assert!(
                Field::parse(key).is_none(),
                "the escape hatch the port drops is not a declared field"
            );
        } else {
            assert!(
                Field::parse(key).is_some(),
                "{key} is a key the port does not declare"
            );
        }
    }
    // And the escaped prose is prose, which is why it is the field a bounded line cannot hold.
    assert_eq!(
        record["reason_detail_full"].as_str(),
        Some("the long prose the summary truncated")
    );
}

#[test]
fn the_port_reproduces_the_agreement_cases() {
    let cases = cases("agreement");

    check(
        &cases,
        "agree_rule_acted_gate_would_act",
        "true/null",
        &verdict_answer(Verdict::act("restart"), &rule_acted()),
    );
    check(
        &cases,
        "agree_rule_idle_gate_would_not_act",
        "true/null",
        &verdict_answer(Ok(Verdict::withhold()), &rule_idle()),
    );
    check(
        &cases,
        "disagree_rule_idle_gate_would_act",
        "false/gate_would_act",
        &verdict_answer(Verdict::act("restart"), &rule_idle()),
    );
    check(
        &cases,
        "disagree_rule_acted_gate_would_not_act",
        "false/gate_withholds",
        &verdict_answer(Ok(Verdict::withhold()), &rule_acted()),
    );

    // A blank or "none" action label: the reference read it as a withhold and wrote it as an action.
    diverges(
        &cases,
        "empty_action_reads_as_none",
        "false/gate_withholds",
        &verdict_answer(Verdict::act(""), &rule_acted()),
    );
    diverges(
        &cases,
        "literal_none_reads_as_none",
        "false/gate_withholds",
        &verdict_answer(Verdict::act("none"), &rule_acted()),
    );
    // The fact the second one was reaching for, spelled the way this crate spells it.
    assert_eq!(
        verdict_answer(Ok(Verdict::withhold()), &rule_acted()),
        "false/gate_withholds",
        "a withhold with a rule that acted is the reference's answer"
    );

    // A gate that produced no verdict.
    diverges(
        &cases,
        "decision_unavailable_rule_acted",
        "false/gate_withholds",
        &verdict_answer(Ok(Verdict::unavailable()), &rule_acted()),
    );

    assert_eq!(cases.len(), 7, "every agreement case is here");
}

#[test]
fn the_port_reproduces_the_archive_resolution() {
    let cases = cases("archive");
    let tenant = Some("bucket-a/shadow/");
    let platform = Some("bucket-platform/shadow/");

    check(
        &cases,
        "tenant_declared_a_prefix",
        "tenant bucket-a/shadow/",
        &archive_answer(tenant, platform),
    );
    check(
        &cases,
        "tenant_declared_nothing",
        "platform_fallback bucket-platform/shadow/",
        &archive_answer(Some(""), platform),
    );
    diverges(
        &cases,
        "nobody_declared_a_prefix",
        "unassigned s3://unassigned/shadow/",
        &archive_answer(Some(""), Some("")),
    );
    diverges(
        &cases,
        "no_policies_at_all",
        "unassigned s3://unassigned/shadow/",
        &archive_answer(None, None),
    );

    assert_eq!(cases.len(), 4, "every archive case is here");
}

#[test]
fn the_port_reproduces_the_reference_line() {
    let document = vectors("lines");
    let cases = cases("lines");
    let decision = full_decision();
    let envelope = envelope();
    let line = LedgerLine::build(&decision, &rule_acted(), &envelope).expect("a line");

    check(
        &cases,
        "agrees_rule_acted",
        "32 keys, agreement=true, reason_detail_full present, on-disk order sorted",
        &line.to_string(),
    );
    assert_eq!(
        line.to_string().len(),
        recorded(&cases, "agrees_rule_acted").port.len(),
        "the recorded line is the number of bytes the port writes"
    );

    // The reference's values, field by field, against the port's. Every key the reference wrote that
    // the port also declares must carry the same value: this is not a rendering comparison, it is a
    // comparison of answers.
    let record = document["reference_record"]
        .as_object()
        .expect("the reference's record");
    for (key, value) in record {
        let Some(field) = Field::parse(key) else {
            continue;
        };
        match value {
            Json::String(text) => assert_eq!(
                line.field(field).and_then(Value::as_text),
                Some(text.as_str()),
                "the port's {key} is not the reference's answer"
            ),
            Json::Bool(flag) => assert_eq!(
                line.field(field).and_then(Value::as_flag),
                Some(*flag),
                "the port's {key} is not the reference's answer"
            ),
            Json::Number(number) if number.is_u64() => assert_eq!(
                line.field(field).and_then(Value::as_integer),
                number.as_u64(),
                "the port's {key} is not the reference's answer"
            ),
            Json::Number(number) => assert_eq!(
                line.field(field).and_then(Value::as_real),
                number.as_f64(),
                "the port's {key} is not the reference's answer"
            ),
            // A null the reference wrote is a field the decision said nothing about; the port leaves
            // the slot empty, which renders as the same null.
            Json::Null => assert!(
                line.field(field).is_none(),
                "the port wrote a {key} the reference did not"
            ),
            // The nested values are asserted entry by entry below, because a port that typed them
            // could only agree with the reference by coincidence.
            Json::Array(_) | Json::Object(_) => {}
        }
    }

    // The nested shapes, against the reference's own entries.
    let answers = line
        .field(Field::Answers)
        .and_then(Value::as_list)
        .expect("an answer list");
    let reference_answers = record["answers"].as_array().expect("an answer list");
    assert_eq!(answers.len(), reference_answers.len());
    for (answer, reference) in answers.iter().zip(reference_answers) {
        let entries = answer.as_object().expect("an answer");
        let read = |key: &str| {
            entries
                .iter()
                .find(|(name, _)| name == key)
                .and_then(|(_, value)| value.as_text())
        };
        assert_eq!(read("question"), reference["question"].as_str());
        assert_eq!(read("choice"), reference["choice"].as_str());
        assert_eq!(
            entries
                .iter()
                .find(|(name, _)| name == "confidence")
                .map(|(_, value)| value),
            Some(&Value::Null),
            "the reference recorded no confidence, and the port says so"
        );
    }

    let thresholds = line
        .field(Field::ThresholdsApplied)
        .and_then(Value::as_object)
        .expect("a threshold object");
    let reference_thresholds = record["thresholds_applied"]
        .as_object()
        .expect("a threshold object");
    assert_eq!(thresholds.len(), reference_thresholds.len());
    for (name, value) in thresholds {
        assert_eq!(
            value.as_real(),
            reference_thresholds[name].as_f64(),
            "threshold {name}"
        );
    }

    let usage = line
        .field(Field::Usage)
        .and_then(Value::as_object)
        .expect("a usage object");
    let read_usage = |key: &str| {
        usage
            .iter()
            .find(|(name, _)| name == key)
            .and_then(|(_, value)| value.as_integer())
    };
    assert_eq!(
        read_usage("input_tokens"),
        record["usage"]["input_tokens"].as_u64()
    );
    assert_eq!(
        read_usage("output_tokens"),
        record["usage"]["output_tokens"].as_u64()
    );

    let outcome = line
        .field(Field::RuleOutcome)
        .and_then(Value::as_object)
        .expect("a rule outcome");
    assert_eq!(
        outcome
            .iter()
            .find(|(name, _)| name == "remediation_triggered")
            .and_then(|(_, value)| value.as_flag()),
        record["rule_outcome"]["remediation_triggered"].as_bool()
    );
    assert_eq!(
        dispatched_of(&line),
        "dispatched_to=[triggered_remediation_restart]"
    );
}

#[test]
fn the_port_refuses_or_omits_where_the_reference_did_not() {
    let cases = cases("lines");

    // The tenant keeps its prose in the reference; the port has no field for it.
    diverges(
        &cases,
        "tenant_keeps_the_prose",
        "reason_detail_full=the long prose the summary truncated",
        "absent",
    );
    assert!(Field::parse("reason_detail_full").is_none());

    // A tenant without its own prefix files to the platform's, and both implementations say so.
    let no_prefix = Envelope::new(stamp(NOW), token("tenant-new"))
        .with_container(token("api-7"))
        .with_archive(
            Archive::resolve(Some(""), Some("bucket-platform/shadow/")).expect("a fallback"),
        );
    let line = LedgerLine::build(&full_decision(), &rule_acted(), &no_prefix).expect("a line");
    let source = line
        .field(Field::ArchiveSource)
        .and_then(Value::as_text)
        .expect("an archive source");
    check(
        &cases,
        "platform_fallback_keeps_no_prose",
        "archive_source=platform_fallback, 31 keys, no reason_detail_full",
        &format!("archive_source={source}, no reason_detail_full"),
    );

    // The dispatch order is sorted out of the line.
    let ordering =
        RuleOutcome::from_dispatched(["triggered_remediation_zulu", "triggered_remediation_alpha"])
            .expect("destinations");
    let ordered = LedgerLine::build(&full_decision(), &ordering, &envelope()).expect("a line");
    diverges(
        &cases,
        "dispatch_order",
        "dispatched_to=[triggered_remediation_zulu,triggered_remediation_alpha]",
        &dispatched_of(&ordered),
    );

    // A verdict that cannot be read, spelled two ways.
    diverges(
        &cases,
        "blank_action",
        "would_be_action='', agreement=false, disagreement_type=gate_withholds",
        &verdict_answer(Verdict::act(""), &rule_acted()),
    );
    diverges(
        &cases,
        "action_label_none",
        "would_be_action='none', agreement=false, disagreement_type=gate_withholds",
        &verdict_answer(Verdict::act("none"), &rule_acted()),
    );

    // No verdict at all: the line says the verdict is missing, and records nothing to agree with.
    let gone = LedgerLine::build(&Decision::default(), &rule_acted(), &envelope()).expect("a line");
    let action = gone
        .field(Field::WouldBeAction)
        .and_then(Value::as_text)
        .unwrap_or("null");
    let unavailable = gone
        .field(Field::DecisionUnavailable)
        .and_then(Value::as_flag);
    diverges(
        &cases,
        "decision_unavailable",
        "would_be_action=null, agreement=false, disagreement_type=gate_withholds",
        &format!(
            "would_be_action={action}, decision_unavailable={}, agreement={}",
            unavailable.expect("a flag"),
            agreement_answer(gone.agreement())
        ),
    );

    // A line over the bound is refused rather than written with a field bolted on.
    let mut fat = full_decision();
    fat.answers = (0..40)
        .map(|index| {
            shadow_decision_ledger::Answer::new(
                token(&format!("q{index:02}")),
                token(&"x".repeat(120)),
            )
        })
        .collect();
    let refusal = LedgerLine::build(&fat, &rule_acted(), &envelope()).expect_err("over the bound");
    diverges(
        &cases,
        "line_over_bound",
        "answers dropped, answers_omitted=line exceeded MAX_LINE_CHARS, 32 keys, line_chars=1061 after the drop",
        &format!("refused:{}", refusal.code()),
    );
    assert_eq!(refusal.code(), "line_over_bound");
    // And the remedy the caller applies itself, without inventing a field.
    let trimmed = LedgerLine::build(&fat.without_answers(), &rule_acted(), &envelope())
        .expect("a line without its answers");
    assert!(trimmed.to_string().len() <= shadow_decision_ledger::MAX_LINE_CHARS);

    assert_eq!(cases.len(), 8, "every line case is here");
}

#[test]
fn the_line_is_one_of_the_declared_shapes_and_nothing_else() {
    // A decision whose every field is filled in, and whose every list is longer than one: the line's
    // shape is still the declared field set.
    let line = LedgerLine::build(&full_decision(), &rule_mixed(), &envelope()).expect("a line");
    let written: Vec<&str> = line.fields().map(|(field, _)| field.name()).collect();
    assert_eq!(written, Field::ALL.map(|field| field.name()).to_vec());

    // No field was empty for this decision, and no slot was left over.
    assert_eq!(line.fields().count(), Field::COUNT);
}

#[test]
fn a_line_records_the_instant_and_the_tenant_it_was_given() {
    // The crate has no clock: two builds at the same stated instant are the same line, and a
    // different instant is a different line.
    let at = |instant: &str| {
        let envelope = Envelope::new(
            Timestamp::parse(instant).expect("a timestamp"),
            token("tenant-a"),
        );
        LedgerLine::build(&full_decision(), &rule_acted(), &envelope)
            .expect("a line")
            .to_string()
    };
    assert_eq!(at(NOW), at(NOW));
    assert_ne!(at(NOW), at("2026-12-26T00:00:01Z"));
}

#[test]
fn every_refusal_the_vectors_record_has_a_code() {
    let cases = cases("agreement");
    let refused: Vec<&String> = cases
        .values()
        .map(|case| &case.port)
        .filter(|port| port.starts_with("refused:"))
        .collect();
    assert_eq!(refused.len(), 2, "two agreement cases are refused");
    assert!(
        refused
            .iter()
            .all(|port| port.as_str() == "refused:malformed_value")
    );

    // And the disagreement words are the two the reference used, plus nothing.
    assert_eq!(Disagreement::GateWithholds.label(), "gate_withholds");
    assert_eq!(Disagreement::GateWouldAct.label(), "gate_would_act");
}
