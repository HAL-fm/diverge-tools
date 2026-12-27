//! The activity: the envelope, the three shapes that carry a plan or an outcome, and the rule that
//! every apply outcome is published.
//!
//! Ported from the reference's activity tests, cited per test, plus the three documents measured
//! against the reference with neutral profile values.

mod support;

use receipt_projection::{
    ACTIVITY_STREAMS, Activity, ActivityObject, ActivityType, Annotation, Code, Context, Outcome,
    Profile, Value,
};

/// ported: the reference's offer contract-validation test (`emit_offer`)
///
/// Covers `activities.py` lines 116-131: an `Offer` whose object is a `DriftReport` carrying the
/// subject and the plan.
#[test]
fn an_offer_carries_the_plan() {
    let activity = support::projector()
        .offer(
            &support::spec("1", support::AT),
            support::one("total_changes", Value::from(2_i64)),
        )
        .expect("an offer");

    assert_eq!(activity.activity_type, ActivityType::Offer);
    assert_eq!(
        activity.to_json(),
        concat!(
            r#"{"@context":["https://www.w3.org/ns/activitystreams","#,
            r#"{"diverge":"https://contracts.diverge.invalid/ns#"}],"#,
            r#""actor":"https://actors.diverge.invalid/reconciler","#,
            r#""diverge:result":"Offer plan for urn:diverge:fleet:device:host-01","#,
            r#""id":"https://actors.diverge.invalid/reconciler/activities/1","#,
            r#""object":{"plan":{"total_changes":2},"#,
            r#""subject":"urn:diverge:fleet:device:host-01","type":"DriftReport"},"#,
            r#""published":"2026-01-02T03:04:05.678Z","type":"Offer"}"#
        )
    );
}

/// ported: the reference's accept contract-validation test (`emit_accept`)
///
/// Covers `activities.py` lines 133-150: an `Accept` whose object is a `ReconciliationReceipt`
/// carrying the subject and the receipt.
#[test]
fn an_accept_carries_the_receipt() {
    let activity = support::projector()
        .accept(
            &support::spec("2", support::AT),
            support::one("provisioned", Value::from(1_i64)),
        )
        .expect("an accept");

    assert_eq!(activity.activity_type, ActivityType::Accept);
    assert_eq!(
        activity.to_json(),
        concat!(
            r#"{"@context":["https://www.w3.org/ns/activitystreams","#,
            r#"{"diverge":"https://contracts.diverge.invalid/ns#"}],"#,
            r#""actor":"https://actors.diverge.invalid/reconciler","#,
            r#""diverge:result":"Apply receipt for urn:diverge:fleet:device:host-01","#,
            r#""id":"https://actors.diverge.invalid/reconciler/activities/2","#,
            r#""object":{"receipt":{"provisioned":1},"#,
            r#""subject":"urn:diverge:fleet:device:host-01","#,
            r#""type":"ReconciliationReceipt"},"#,
            r#""published":"2026-01-02T03:04:05.678Z","type":"Accept"}"#
        )
    );
}

/// ported: `test_reject_emitted_for_failed_apply`
///
/// Covers `activities.py` lines 152-169 and the binding rule at lines 73-77: a failed apply still
/// reaches the bus, and what it carries is the error.
#[test]
fn a_reject_is_emitted_for_a_failed_apply() {
    let activity = support::projector()
        .reject(&support::spec("3", support::AT), "boom")
        .expect("a reject");

    assert_eq!(activity.activity_type, ActivityType::Reject);
    assert!(activity.object.is_failure());
    assert_eq!(
        activity.to_json(),
        concat!(
            r#"{"@context":["https://www.w3.org/ns/activitystreams","#,
            r#"{"diverge":"https://contracts.diverge.invalid/ns#"}],"#,
            r#""actor":"https://actors.diverge.invalid/reconciler","#,
            r#""diverge:result":"Apply failed for urn:diverge:fleet:device:host-01: boom","#,
            r#""id":"https://actors.diverge.invalid/reconciler/activities/3","#,
            r#""object":{"error":"boom","subject":"urn:diverge:fleet:device:host-01","#,
            r#""type":"ReconciliationReceipt"},"#,
            r#""published":"2026-01-02T03:04:05.678Z","type":"Reject"}"#
        )
    );
}

/// ported: `test_activity_missing_context_fails_contract`
///
/// Covers `activity.schema.json` lines 9-17: `@context` is exactly two entries, the ActivityStreams
/// IRI first and the deployment's extension second. The type below makes that shape the only one a
/// builder can produce, and a caller assembling the envelope by hand is refused.
#[test]
fn the_context_is_the_streams_iri_then_the_extension() {
    let activity = support::projector()
        .offer(&support::spec("4", support::AT), support::empty())
        .expect("an offer");
    let context = activity
        .to_value()
        .as_object()
        .and_then(|object| object.get("@context").cloned())
        .expect("a context");
    let items = context.as_array().expect("an array of two entries");

    assert_eq!(items.len(), 2);
    assert_eq!(
        items.first().and_then(Value::as_str),
        Some(ACTIVITY_STREAMS)
    );
    assert_eq!(
        items.get(1).and_then(Value::as_object),
        Some(&receipt_projection::Map::from([(
            "diverge".to_owned(),
            Value::from("https://contracts.diverge.invalid/ns#")
        )]))
    );

    let hand_built = Activity {
        context: Context::new("", "https://contracts.diverge.invalid/ns#"),
        ..activity
    };
    let refusal = hand_built.check().expect_err("no prefix");
    assert_eq!(refusal.code(), Code::ContractViolation);
    assert_eq!(
        refusal
            .violations()
            .first()
            .expect("one")
            .path()
            .to_string(),
        "@context[1]"
    );
}

/// ported: `test_actor_uri_is_absolute`
///
/// Covers `activities.py` lines 33 and 80: the default actor is an absolute IRI built from the
/// profile's base.
#[test]
fn the_actor_is_absolute() {
    let projector = support::projector();
    let activity = projector
        .offer(&support::spec("5", support::AT), support::empty())
        .expect("an offer");

    assert!(projector.actor().starts_with("https://"));
    assert_eq!(activity.actor, projector.actor());
    assert_eq!(activity.actor, support::ACTOR);
}

/// Covers `activities.py` lines 104-107: `to` is present only when a target is supplied, and an
/// empty target is dropped rather than published as an empty list.
#[test]
fn a_target_is_present_only_when_supplied() {
    let projector = support::projector();
    let untargeted = projector
        .offer(&support::spec("6", support::AT), support::empty())
        .expect("an offer");
    assert!(untargeted.to.is_none());
    assert!(!untargeted.to_json().contains("\"to\""));

    let empty_target = projector
        .offer(
            &support::spec("7", support::AT).target(""),
            support::empty(),
        )
        .expect("an offer");
    assert!(empty_target.to.is_none());

    let targeted = projector
        .offer(
            &support::spec("8", support::AT).target("https://bus.invalid/inbox"),
            support::empty(),
        )
        .expect("an offer");
    assert_eq!(
        targeted.to.as_deref(),
        Some(["https://bus.invalid/inbox".to_owned()].as_slice())
    );
    assert!(
        targeted
            .to_json()
            .contains("\"to\":[\"https://bus.invalid/inbox\"]")
    );
}

/// Covers `activities.py` line 102: a supplied object reference replaces the inline object, and the
/// summary still names the subject.
#[test]
fn an_object_reference_replaces_the_object() {
    let activity = support::projector()
        .offer(
            &support::spec("9", support::AT).object_ref("https://bus.invalid/receipt/1"),
            support::one("total_changes", Value::from(2_i64)),
        )
        .expect("an offer");

    assert_eq!(
        activity.object,
        ActivityObject::Reference("https://bus.invalid/receipt/1".to_owned())
    );
    assert!(!activity.to_json().contains("DriftReport"));
    assert!(
        activity
            .to_json()
            .contains("\"object\":\"https://bus.invalid/receipt/1\"")
    );
    assert!(
        activity
            .to_json()
            .contains("Offer plan for urn:diverge:fleet:device:host-01")
    );
}

/// Rule 3 in one place: a successful apply is an `Accept`, a failed apply is a `Reject` carrying
/// the error, and neither is silence.
#[test]
fn a_success_is_accepted_and_a_failure_is_rejected() {
    let projector = support::projector();
    let spec = support::spec("10", support::AT);

    let accepted = projector
        .apply_outcome(
            &support::applied(),
            &spec,
            Some(support::receipt().to_value()),
        )
        .expect("an accept");
    assert_eq!(accepted.activity_type, ActivityType::Accept);
    assert!(accepted.object.is_receipt());

    let rejected = projector
        .apply_outcome(&support::failed(), &spec, None)
        .expect("a reject");
    assert_eq!(rejected.activity_type, ActivityType::Reject);
    assert_eq!(
        rejected.object,
        ActivityObject::Failure {
            subject: support::SUBJECT_REF.to_owned(),
            error: "boom".to_owned(),
        }
    );
    assert!(rejected.to_json().contains("\"error\":\"boom\""));
}

/// A dry run is a plan, and a plan is carried by an `Offer`: the reference's runner returns before
/// an outcome activity for a dry run (`runner.py` lines 92-103), and asking for one here is refused
/// rather than silently accepted.
#[test]
fn a_dry_run_is_not_an_apply() {
    let refusal = support::projector()
        .apply_outcome(
            &support::planned(),
            &support::spec("11", support::AT),
            Some(support::empty()),
        )
        .expect_err("a dry run has no apply outcome");

    assert_eq!(refusal.code(), Code::DryRunIsNotAnApply);
}

/// A failure with no error message cannot be published as a rejection, because a rejection that
/// says nothing is the silence the binding rule forbids.
#[test]
fn a_failure_without_an_error_is_refused() {
    let projector = support::projector();
    let mut outcome = Outcome::failed(support::TENANT, receipt_projection::Failure::new(""));
    outcome.failure = None;
    let refusal = projector
        .apply_outcome(&outcome, &support::spec("12", support::AT), None)
        .expect_err("no error to carry");
    assert_eq!(refusal.code(), Code::FailureWithoutError);

    let empty = Outcome::failed(support::TENANT, receipt_projection::Failure::new(""));
    let refusal = projector
        .apply_outcome(&empty, &support::spec("13", support::AT), None)
        .expect_err("an empty error is no explanation");
    assert_eq!(refusal.code(), Code::FailureWithoutError);

    let no_receipt = projector
        .apply_outcome(&support::applied(), &support::spec("14", support::AT), None)
        .expect_err("a success is carried by its receipt");
    assert_eq!(no_receipt.code(), Code::ReceiptMissing);
}

/// The crate's own pairing rule: the activity schema requires only an object `type`
/// (`activity.schema.json` lines 34-39), so a `Reject` carrying a plan would satisfy it and say
/// nothing. It is refused here.
#[test]
fn a_reject_carrying_a_plan_is_refused() {
    let projector = support::projector();
    let plan = ActivityObject::Plan {
        subject: support::SUBJECT_REF.to_owned(),
        plan: support::empty(),
    };
    let activity = Activity {
        activity_type: ActivityType::Reject,
        object: plan,
        annotation: Some(Annotation::new(
            "diverge:result",
            "Apply failed for x: boom",
        )),
        ..projector
            .offer(&support::spec("15", support::AT), support::empty())
            .expect("an offer")
    };

    let refusal = activity.check().expect_err("a Reject carries a failure");
    assert_eq!(refusal.code(), Code::ContractViolation);
    assert_eq!(
        refusal
            .violations()
            .first()
            .expect("one")
            .path()
            .to_string(),
        "object"
    );
}

/// An actor or an identifier that is not a URI is refused, where the reference's validator accepts
/// one (gotcha 7; measured: an emitter built with `actor="not a uri"` publishes).
#[test]
fn an_actor_that_is_not_a_uri_is_refused() {
    let projector = support::projector();
    let offered = projector
        .offer(&support::spec("16", support::AT), support::empty())
        .expect("an offer");

    let bad_actor = Activity {
        actor: "not a uri".to_owned(),
        ..offered.clone()
    };
    let refusal = bad_actor.check().expect_err("not a uri");
    assert_eq!(
        refusal
            .violations()
            .first()
            .expect("one")
            .path()
            .to_string(),
        "actor"
    );

    let bad_id = Activity {
        id: "not a uri".to_owned(),
        ..offered.clone()
    };
    assert!(bad_id.check().is_err());

    let bad_target = Activity {
        to: Some(vec!["not a uri".to_owned()]),
        ..offered
    };
    let refusal = bad_target.check().expect_err("not a uri");
    assert_eq!(
        refusal
            .violations()
            .first()
            .expect("one")
            .path()
            .to_string(),
        "to[0]"
    );

    let bad_reference = projector
        .offer(
            &support::spec("17", support::AT).object_ref("not a uri"),
            support::empty(),
        )
        .expect_err("not a uri");
    assert_eq!(
        bad_reference
            .violations()
            .first()
            .expect("one")
            .path()
            .to_string(),
        "object"
    );
}

/// The identifier the crate renders for an activity is the profile's shape around a token the
/// caller's identifier source produced: no `uuid4` is drawn here (gotcha 4).
#[test]
fn the_activity_identifier_is_the_callers_token() {
    let activity = support::projector()
        .offer(&support::spec("token-1", support::AT), support::empty())
        .expect("an offer");

    assert_eq!(
        activity.id,
        "https://actors.diverge.invalid/reconciler/activities/token-1"
    );
    assert_eq!(
        Profile::neutral().activity_id("https://actors.invalid/a", "token-1"),
        "https://actors.invalid/a/activities/token-1"
    );
}
