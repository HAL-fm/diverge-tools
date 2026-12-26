//! Question sets and policies, as data: what loads, and what is refused.
//!
//! Ported from the reference's `tests/test_questions_loader.py`; `// ported:` notes name the check each
//! test stands in for.

use judgement_gate::questions::QuestionSet;
use judgement_gate::{OnLowConfidence, Policy};
use serde_json::json;

const MODEL: &str = "gate-model-1.13.0";

fn valid() -> serde_json::Value {
    json!({
        "version": "v1",
        "model": MODEL,
        "questions": {
            "severity": {
                "type": "choice",
                "purpose": "routing",
                "instructions": "How bad is this for the customers?",
                "criteria": {
                    "critical": "customers cannot use the service",
                    "routine": "nothing to see"
                },
                "no_match_option": "routine"
            },
            "restart_would_help": {
                "type": "noul",
                "instructions": "Would a fresh process start plausibly resolve this?",
                "criteria": {"true": "a stuck loop", "false": "a dependency"}
            },
            "impact": {
                "type": "score",
                "instructions": "How many customers are affected?",
                "criteria": ["none", "some", "many", "all"]
            }
        }
    })
}

// ported: test_questions_loader.py (the summary the loader prints)
#[test]
fn a_valid_set_loads_with_its_summary() {
    let set = QuestionSet::from_json(&valid()).expect("a valid set");
    assert_eq!(set.version, "v1");
    assert_eq!(set.model.as_deref(), Some(MODEL));
    assert_eq!(set.questions.len(), 3);
    assert_eq!(
        set.questions["severity"].kind.as_str(),
        "choice",
        "the kind survives"
    );
    assert_eq!(
        set.questions["severity"].no_match_option.as_deref(),
        Some("routine")
    );
    assert_eq!(set.misses(&["severity", "impact"]), Vec::<String>::new());
    assert_eq!(
        set.misses(&["severity", "absent"]),
        vec!["absent".to_owned()]
    );
}

// ported: test_questions_loader.py "ids are not sent to the model"
#[test]
fn the_request_shape_drops_ids_purposes_and_nothing_else() {
    let set = QuestionSet::from_json(&valid()).expect("a valid set");
    let request = set.to_request_json();
    assert!(request["severity"].get("purpose").is_none(), "{request}");
    assert_eq!(request["severity"]["type"], json!("choice"));
    assert_eq!(
        request["severity"]["instructions"],
        json!("How bad is this for the customers?")
    );
    assert_eq!(
        request["severity"]["criteria"]["critical"],
        json!("customers cannot use the service")
    );
    // The id is the key, not a field the model reads.
    assert!(request["severity"].get("id").is_none());
}

#[test]
fn a_set_without_a_version_is_refused() {
    let mut raw = valid();
    raw.as_object_mut().expect("an object").remove("version");
    let error = QuestionSet::from_json(&raw).expect_err("no version");
    assert!(error.to_string().contains("version"), "{error}");
}

// ported: test_questions_loader.py "`model` must pin a version, not an alias"
#[test]
fn an_alias_model_is_refused() {
    let mut raw = valid();
    raw["model"] = json!("gate-model-latest");
    let error = QuestionSet::from_json(&raw).expect_err("an alias");
    assert!(error.to_string().contains("pin a version"), "{error}");
}

#[test]
fn a_set_with_no_questions_is_refused() {
    for questions in [json!({}), json!(null), json!([])] {
        let mut raw = valid();
        raw["questions"] = questions;
        assert!(QuestionSet::from_json(&raw).is_err(), "{raw} was accepted");
    }
}

#[test]
fn an_unknown_question_type_is_refused() {
    let mut raw = valid();
    raw["questions"]["severity"]["type"] = json!("freeform");
    let error = QuestionSet::from_json(&raw).expect_err("an unknown type");
    assert!(error.to_string().contains("freeform"), "{error}");
    assert!(error.to_string().contains("choice, score, noul"), "{error}");
}

// ported: test_questions_loader.py "ids are not sent to the model, so the whole question must live in
// the instructions text"
#[test]
fn a_question_without_instructions_is_refused() {
    for instructions in [json!(""), json!("   "), json!(null), json!(7)] {
        let mut raw = valid();
        raw["questions"]["severity"]["instructions"] = instructions;
        let error = QuestionSet::from_json(&raw).expect_err("no instructions");
        assert!(error.to_string().contains("instructions"), "{error}");
    }
}

// ported: test_questions_loader.py "a choice needs an explicit none-of-these outcome"
#[test]
fn a_choice_needs_options_and_a_no_match_option() {
    let mut raw = valid();
    raw["questions"]["severity"]["criteria"] = json!({});
    assert!(QuestionSet::from_json(&raw).is_err());

    let mut raw = valid();
    raw.as_object_mut().expect("an object");
    raw["questions"]["severity"]
        .as_object_mut()
        .expect("an object")
        .remove("no_match_option");
    let error = QuestionSet::from_json(&raw).expect_err("no no_match_option");
    assert!(error.to_string().contains("no_match_option"), "{error}");

    let mut raw = valid();
    raw["questions"]["severity"]["no_match_option"] = json!("absent");
    let error = QuestionSet::from_json(&raw).expect_err("a no_match_option that is not an option");
    assert!(
        error.to_string().contains("not one of its criteria"),
        "{error}"
    );
}

// ported: test_questions_loader.py "a choice may not exceed 255 options"
#[test]
fn too_many_options_are_refused() {
    let mut criteria = serde_json::Map::new();
    for index in 0..256 {
        criteria.insert(format!("option-{index}"), json!("an option"));
    }
    let mut raw = valid();
    raw["questions"]["severity"]["criteria"] = serde_json::Value::Object(criteria);
    raw["questions"]["severity"]["no_match_option"] = json!("option-0");
    let error = QuestionSet::from_json(&raw).expect_err("256 options");
    assert!(error.to_string().contains("255"), "{error}");
}

#[test]
fn a_score_needs_an_ordered_list() {
    let mut raw = valid();
    raw["questions"]["impact"]["criteria"] = json!({"none": 0});
    let error = QuestionSet::from_json(&raw).expect_err("a score with a mapping");
    assert!(error.to_string().contains("ordered list"), "{error}");
}

#[test]
fn a_yes_no_question_takes_exactly_two_outcomes() {
    for criteria in [
        json!({"true": "yes"}),
        json!({"true": "y", "false": "n", "maybe": "m"}),
    ] {
        let mut raw = valid();
        raw["questions"]["restart_would_help"]["criteria"] = criteria;
        let error = QuestionSet::from_json(&raw).expect_err("bad outcomes");
        assert!(error.to_string().contains("'true' and 'false'"), "{error}");
    }
}

// ported: test_questions_loader.py "the question must stand alone"
#[test]
fn a_question_that_names_its_own_id_is_refused() {
    let mut raw = valid();
    raw["questions"]["severity"]["instructions"] = json!("Answer the severity question honestly.");
    let error = QuestionSet::from_json(&raw).expect_err("the id is in the text");
    assert!(error.to_string().contains("own id"), "{error}");

    let mut raw = valid();
    raw["questions"]["severity"]["criteria"]["critical"] = json!("as described by severity, above");
    let error = QuestionSet::from_json(&raw).expect_err("the id is in the criteria");
    assert!(error.to_string().contains("own id"), "{error}");
}

// --- policy ------------------------------------------------------------------

fn valid_policy() -> serde_json::Value {
    json!({
        "tenant_id": "tenant-a",
        "auto_remediation": {"enabled": true, "target_action": "restart_container",
                             "max_restarts_per_hour": 3},
        "decision_gate": {
            "enabled": true,
            "model": MODEL,
            "state_mode": "structured_only",
            "questions_version": "v1",
            "thresholds": {"restart_container": {"min_severity_confidence": 0.9}},
            "on_low_confidence": "escalate"
        }
    })
}

#[test]
fn a_valid_policy_loads() {
    let policy = Policy::from_json(&valid_policy()).expect("a valid policy");
    assert_eq!(policy.tenant_id.as_deref(), Some("tenant-a"));
    assert_eq!(policy.remediation(), Some("restart_container"));
    assert_eq!(policy.max_restarts_per_hour, Some(3));
    assert!(policy.gate.enabled);
    assert_eq!(policy.gate.on_low_confidence, OnLowConfidence::Escalate);
    assert_eq!(
        policy
            .thresholds_for("restart_container")
            .min_severity_confidence,
        Some(0.9)
    );
}

#[test]
fn a_boolean_of_the_wrong_type_is_refused_rather_than_read_as_true() {
    // The reference read `enabled: "false"` through Python's truthiness, where a non-empty string is true.
    let mut raw = valid_policy();
    raw["decision_gate"]["enabled"] = json!("false");
    let error = Policy::from_json(&raw).expect_err("a string where a boolean belongs");
    assert!(error.to_string().contains("not a boolean"), "{error}");
}

#[test]
fn an_unknown_threshold_name_is_refused() {
    // A typo would load cleanly and apply nothing, which is the direction that turns a withheld action into
    // a taken one.
    let mut raw = valid_policy();
    raw["decision_gate"]["thresholds"]["restart_container"]["min_severity_conf"] = json!(0.9);
    let error = Policy::from_json(&raw).expect_err("a misspelled threshold");
    assert!(error.to_string().contains("unknown check"), "{error}");
}

#[test]
fn a_threshold_that_is_not_a_number_is_refused() {
    let mut raw = valid_policy();
    raw["decision_gate"]["thresholds"]["restart_container"]["min_severity_confidence"] =
        json!("0.9");
    let error = Policy::from_json(&raw).expect_err("a string threshold");
    assert!(error.to_string().contains("not a number"), "{error}");
}

#[test]
fn a_threshold_outside_the_unit_interval_is_refused_at_parse() {
    for bad in [7.0, -5.0, 1.5] {
        let mut raw = valid_policy();
        raw["decision_gate"]["thresholds"]["restart_container"]["min_severity_confidence"] =
            json!(bad);
        let error = Policy::from_json(&raw).expect_err("a threshold that is not a probability");
        assert!(error.to_string().contains("[0, 1]"), "{bad}: {error}");
    }
    // The upper and lower edges are probabilities.
    for good in [0.0, 1.0] {
        let mut raw = valid_policy();
        raw["decision_gate"]["thresholds"]["restart_container"]["min_severity_confidence"] =
            json!(good);
        assert!(Policy::from_json(&raw).is_ok(), "{good} was refused");
    }
}

#[test]
fn a_negative_or_fractional_cap_is_refused() {
    let mut raw = valid_policy();
    raw["auto_remediation"]["max_restarts_per_hour"] = json!(-1);
    let error = Policy::from_json(&raw).expect_err("a negative cap");
    assert!(error.to_string().contains("negative"), "{error}");

    let mut raw = valid_policy();
    raw["auto_remediation"]["max_restarts_per_hour"] = json!(2.5);
    let error = Policy::from_json(&raw).expect_err("a fractional cap");
    assert!(error.to_string().contains("whole number"), "{error}");
}

#[test]
fn an_unknown_low_confidence_mode_is_refused() {
    let mut raw = valid_policy();
    raw["decision_gate"]["on_low_confidence"] = json!("shrug");
    let error = Policy::from_json(&raw).expect_err("an unknown mode");
    assert!(
        error.to_string().contains("escalate or route_only"),
        "{error}"
    );
}

#[test]
fn a_malformed_allowance_is_refused() {
    let mut raw = valid_policy();
    raw["decision_gate"]["allowed_severities"] = json!("critical");
    let error = Policy::from_json(&raw).expect_err("a string instead of a list");
    assert!(error.to_string().contains("not a list"), "{error}");

    let mut raw = valid_policy();
    raw["decision_gate"]["allowed_severities"] = json!(["critical", 7]);
    assert!(Policy::from_json(&raw).is_err(), "a non-string severity");
}

#[test]
fn a_disabled_or_actionless_remediation_permits_nothing() {
    let mut raw = valid_policy();
    raw["auto_remediation"]["enabled"] = json!(false);
    assert_eq!(
        Policy::from_json(&raw).expect("a policy").remediation(),
        None
    );

    let mut raw = valid_policy();
    raw["auto_remediation"]["target_action"] = json!("none");
    assert_eq!(
        Policy::from_json(&raw).expect("a policy").remediation(),
        None
    );

    let mut raw = valid_policy();
    raw["auto_remediation"]["target_action"] = json!("  ");
    assert_eq!(
        Policy::from_json(&raw).expect("a policy").remediation(),
        None
    );
}

#[test]
fn an_absent_policy_is_a_disabled_gate() {
    let policy = Policy::from_json(&json!({})).expect("an empty policy is a valid one");
    assert!(!policy.gate.enabled);
    assert_eq!(policy.remediation(), None);
    assert_eq!(policy.max_restarts_per_hour, None);
    assert_eq!(policy.gate.on_low_confidence, OnLowConfidence::Escalate);
}
