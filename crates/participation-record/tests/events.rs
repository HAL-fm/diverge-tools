//! A participation event: circumstance, evidence, criteria, and the participant it is attributed to.
//!
//! Shape is checked by `validate`, referential integrity by the ledger; each test says which refusal
//! it is pinning.

use naming_profile::{Profile, RoleBinding};
use participation_record::{
    Contract, Error, IdentityClaim, Kind, Ledger, Participant, ParticipationEvent, Producer,
    Receipt, Rules,
};

const AT: &str = "2026-12-26T10:00:00Z";
const PLACEMENT: &str = "diverge:subject.placement:workshop";
const ADA: &str = "diverge:participant:ada";
const EVIDENCE: &str =
    "artifact://sha256/aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const CRITERION: &str = "diverge:criterion:fairness@v2";

fn rules() -> Rules {
    Rules::new(Profile::default_profile(), Contract::default())
        .expect("the default profile declares participant and event")
}

fn rules_with_roles() -> Rules {
    let mut profile = Profile::default_profile();
    profile.roles.insert(
        "role".to_owned(),
        RoleBinding {
            prefix: "diverge:role:".to_owned(),
            aliases: Vec::new(),
            pattern: "^diverge:role:[a-z0-9][a-z0-9._-]*$".to_owned(),
        },
    );
    Rules::new(profile, Contract::default()).expect("participant and event are still declared")
}

fn code<T>(result: Result<T, Error>) -> &'static str {
    match result {
        Ok(_) => panic!("expected a refusal"),
        Err(error) => error.code(),
    }
}

fn ada(rules: &Rules) -> Participant {
    Participant::new(rules, "ada", Kind::Human, "Ada Lovelace")
        .expect("a participant")
        .with_claim(IdentityClaim::new("chat", "ada@chat.example").expect("a claim"))
}

fn sample_ledger(rules: &Rules) -> Ledger {
    let mut ledger = Ledger::new();
    ledger
        .insert_participant(rules, ada(rules))
        .expect("it records");
    ledger
}

fn sample_event(rules: &Rules) -> ParticipationEvent {
    ParticipationEvent::new(
        rules,
        "task-completed",
        ADA,
        "task-completed",
        AT,
        PLACEMENT,
        "succeeded",
    )
    .expect("an event")
}

// ported: schemas/participation-event.schema.json (circumstance, evidence and criteria, attributed by
// reference to a participant - the record describes no identity of its own)
#[test]
fn an_event_attributes_circumstance_evidence_and_criteria() {
    let rules = rules();
    let event = sample_event(&rules)
        .with_description("reviewed the queue")
        .with_uncertainty("the queue depth was not sampled")
        .with_evidence(EVIDENCE)
        .with_criterion(CRITERION)
        .with_aim("urn:diverge:chat:channel:ops")
        .with_receipt(Receipt::new("2026-12-26T10:00:01Z", ADA, "recorded"));
    event.validate(&rules).expect("it conforms");
    assert_eq!(event.id, "diverge:event:task-completed");
    assert_eq!(event.schema, "participation-record.event/v0");
    assert_eq!(event.participant, ADA);

    let mut ledger = sample_ledger(&rules);
    ledger
        .append_event(&rules, event.clone())
        .expect("it records");
    assert_eq!(ledger.event(&event.id), Some(&event));
    assert_eq!(ledger.event_count(), 1);
    assert_eq!(ledger.events_of(ADA).len(), 1);
    assert_eq!(ledger.events_of("diverge:participant:nobody").len(), 0);
}

// gotcha: the reference's own contract names a bare slug as the defect that made a record
// unpointable; and its identifier pattern is the event role, not any role.
#[test]
fn an_event_id_is_an_event_identifier_and_its_participant_is_not_a_slug() {
    let rules = rules();
    for bad in [
        "diverge:participant:ada",
        "diverge:event:",
        "task-completed",
    ] {
        assert_eq!(
            code(ParticipationEvent::with_id(
                &rules,
                bad,
                ADA,
                "task-completed",
                AT,
                PLACEMENT,
                "succeeded"
            )),
            "invalid_identifier",
            "{bad:?}"
        );
    }
    assert_eq!(
        code(ParticipationEvent::with_id(
            &rules,
            "diverge:event:task-completed",
            "ada",
            "task-completed",
            AT,
            PLACEMENT,
            "succeeded"
        )),
        "invalid_identifier",
        "a bare slug is not a participant reference"
    );
}

// ported: schemas/participation-event.schema.json
// (required: schema, id, participant, event_type, occurred_at, placement, outcome)
#[test]
fn every_required_field_is_required() {
    let rules = rules();
    assert_eq!(
        code(ParticipationEvent::new(
            &rules,
            "x",
            "",
            "t",
            AT,
            PLACEMENT,
            "succeeded"
        )),
        "missing_field"
    );
    assert_eq!(
        code(ParticipationEvent::new(
            &rules,
            "x",
            ADA,
            "",
            AT,
            PLACEMENT,
            "succeeded"
        )),
        "missing_field"
    );
    assert_eq!(
        code(ParticipationEvent::new(
            &rules,
            "x",
            ADA,
            "t",
            "",
            PLACEMENT,
            "succeeded"
        )),
        "missing_field"
    );
    assert_eq!(
        code(ParticipationEvent::new(
            &rules,
            "x",
            ADA,
            "t",
            AT,
            "",
            "succeeded"
        )),
        "missing_field"
    );
    assert_eq!(
        code(ParticipationEvent::new(
            &rules, "x", ADA, "t", AT, PLACEMENT, "  "
        )),
        "missing_field"
    );
    let mut event = sample_event(&rules);
    event.schema = String::new();
    assert_eq!(code(event.validate(&rules)), "missing_field");
    let mut event = sample_event(&rules);
    event.description = Some(String::new());
    event
        .validate(&rules)
        .expect("prose is optional and an empty one is not a broken field");

    // An optional reference that is present and empty is refused rather than read as absent.
    let mut event = sample_event(&rules);
    event.role = Some(String::new());
    assert_eq!(code(event.validate(&rules)), "missing_field");
    let mut event = sample_event(&rules);
    event.step = Some("   ".to_owned());
    assert_eq!(code(event.validate(&rules)), "missing_field");
    let mut event = sample_event(&rules);
    event.uncertainty.push(String::new());
    assert_eq!(code(event.validate(&rules)), "missing_field");
}

// gotcha: "format": "date-time" is declared in the reference and not enforced by its validator.
#[test]
fn occurred_at_must_be_an_instant() {
    let rules = rules();
    for bad in [
        "yesterday",
        "2026-12-26",
        "2026-12-26T10:00:00",
        "2026-13-01T00:00:00Z",
    ] {
        let error = ParticipationEvent::new(&rules, "x", ADA, "t", bad, PLACEMENT, "succeeded")
            .expect_err("a refusal");
        assert_eq!(error.code(), "invalid_timestamp", "{bad:?}");
        assert!(matches!(
            error,
            Error::InvalidTimestamp {
                field: "occurred_at",
                ..
            }
        ));
    }
}

#[test]
fn an_unknown_participant_is_refused() {
    let rules = rules();
    let mut ledger = sample_ledger(&rules);
    let event = ParticipationEvent::new(
        &rules,
        "task-completed",
        "diverge:participant:nobody",
        "task-completed",
        AT,
        PLACEMENT,
        "succeeded",
    )
    .expect("the shape is fine; the reference is what the ledger checks");
    let error = ledger.append_event(&rules, event).expect_err("a refusal");
    assert_eq!(error.code(), "unknown_participant");
    assert_eq!(
        error,
        Error::UnknownParticipant("diverge:participant:nobody".to_owned())
    );
    assert_eq!(ledger.event_count(), 0);
}

#[test]
fn an_event_is_append_only() {
    let rules = rules();
    let mut ledger = sample_ledger(&rules);
    let first = sample_event(&rules);
    ledger
        .append_event(&rules, first.clone())
        .expect("it records");
    assert_eq!(code(ledger.append_event(&rules, first)), "duplicate_event");
    assert_eq!(ledger.event_count(), 1);
}

#[test]
fn a_related_event_must_exist_and_must_not_be_the_event_itself() {
    let rules = rules();
    let mut ledger = sample_ledger(&rules);
    let dangling = sample_event(&rules).with_related("diverge:event:never-recorded");
    assert_eq!(code(ledger.append_event(&rules, dangling)), "unknown_event");

    let self_referential = sample_event(&rules).with_related("diverge:event:task-completed");
    assert_eq!(
        code(ledger.append_event(&rules, self_referential)),
        "schema_violation"
    );
}

#[test]
fn a_related_event_resolves_when_the_ledger_holds_it() {
    let rules = rules();
    let mut ledger = sample_ledger(&rules);
    let first = sample_event(&rules);
    ledger
        .append_event(&rules, first.clone())
        .expect("it records");
    let second = ParticipationEvent::new(
        &rules,
        "review-performed",
        ADA,
        "review-performed",
        "2026-12-26T11:00:00Z",
        PLACEMENT,
        "succeeded",
    )
    .expect("an event")
    .with_related(first.id.clone());
    ledger.append_event(&rules, second).expect("it records");
    assert_eq!(ledger.event_count(), 2);
    assert_eq!(
        ledger
            .events_of(ADA)
            .iter()
            .map(|event| event.occurred_at.as_str())
            .collect::<Vec<_>>(),
        vec!["2026-12-26T10:00:00Z", "2026-12-26T11:00:00Z"],
        "one participant's events, in the order they happened"
    );
}

#[test]
fn reviewers_must_be_participants() {
    let rules = rules();
    let mut ledger = sample_ledger(&rules);
    let malformed = sample_event(&rules).with_reviewer("captain");
    assert_eq!(
        code(ledger.append_event(&rules, malformed)),
        "invalid_identifier"
    );
    let unknown = sample_event(&rules).with_reviewer("diverge:participant:ghost");
    assert_eq!(
        code(ledger.append_event(&rules, unknown)),
        "unknown_participant"
    );
    let known = sample_event(&rules).with_reviewer(ADA);
    ledger
        .append_event(&rules, known)
        .expect("a reviewer resolves");
}

#[test]
fn a_list_must_not_repeat_a_member() {
    let rules = rules();
    for event in [
        sample_event(&rules).with_reviewer(ADA).with_reviewer(ADA),
        sample_event(&rules)
            .with_evidence(EVIDENCE)
            .with_evidence(EVIDENCE),
        sample_event(&rules)
            .with_criterion(CRITERION)
            .with_criterion(CRITERION),
        sample_event(&rules)
            .with_related("diverge:event:a")
            .with_related("diverge:event:a"),
        sample_event(&rules)
            .with_aim("urn:diverge:chat:channel:ops")
            .with_aim("urn:diverge:chat:channel:ops"),
    ] {
        assert_eq!(code(event.validate(&rules)), "schema_violation");
    }
}

#[test]
fn evidence_must_be_a_content_address() {
    let rules = rules();
    for bad in [
        "https://example.test/receipt.json",
        "artifact://sha256/short",
        "artifact://sha256/AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA",
    ] {
        assert_eq!(
            code(sample_event(&rules).with_evidence(bad).validate(&rules)),
            "invalid_evidence",
            "{bad:?}"
        );
    }
}

// ported: schemas/participation-event.schema.json (criteria: version-exact)
#[test]
fn a_criterion_is_version_exact() {
    let rules = rules();
    for bad in [
        "diverge:criterion:fairness",
        "diverge:criterion:fairness@",
        "diverge:criterion:fairness@v",
        "diverge:criterion:fairness@one",
        "diverge:criterion:fairness@1",
        "fairness@v1",
        "urn:diverge:chat:channel:ops@v1",
    ] {
        assert_eq!(
            code(sample_event(&rules).with_criterion(bad).validate(&rules)),
            "invalid_criterion",
            "{bad:?}"
        );
    }
    sample_event(&rules)
        .with_criterion("diverge:criterion:fairness@v12")
        .validate(&rules)
        .expect("a version-exact criterion");
}

#[test]
fn a_step_and_an_aim_resolve_through_the_profile() {
    let rules = rules();
    assert_eq!(
        code(sample_event(&rules).with_step("review").validate(&rules)),
        "invalid_identifier"
    );
    sample_event(&rules)
        .with_step("diverge:step:review")
        .validate(&rules)
        .expect("a step resolves");

    for bad in [
        "urn:example:chat:channel:ops",
        "diverge:participant:ada",
        "diverge:subject.placement:workshop",
    ] {
        assert_eq!(
            code(sample_event(&rules).with_aim(bad).validate(&rules)),
            "invalid_identifier",
            "{bad:?}"
        );
    }
    sample_event(&rules)
        .with_aim("urn:diverge:mail:list:operators")
        .validate(&rules)
        .expect("a subject resolves");
}

// ported: schemas/participation-event.schema.json (receipt: at, actor, action)
#[test]
fn a_receipt_is_an_instant_an_actor_and_an_action() {
    let rules = rules();
    for (receipt, expected) in [
        (Receipt::new("", ADA, "recorded"), "missing_field"),
        (Receipt::new(AT, "", "recorded"), "missing_field"),
        (Receipt::new(AT, ADA, ""), "missing_field"),
        (Receipt::new(AT, "ada", "recorded"), "invalid_identifier"),
        (
            Receipt::new("yesterday", ADA, "recorded"),
            "invalid_timestamp",
        ),
    ] {
        assert_eq!(
            code(sample_event(&rules).with_receipt(receipt).validate(&rules)),
            expected
        );
    }
    sample_event(&rules)
        .with_receipt(Receipt::new(AT, ADA, "recorded").with_activity_ref("activity-7"))
        .validate(&rules)
        .expect("a receipt");
    let mut bad = sample_event(&rules);
    bad.receipt = Some(Receipt::new(AT, ADA, "recorded").with_activity_ref("has space"));
    assert_eq!(code(bad.validate(&rules)), "schema_violation");
}

// ported: schemas/participation-event.schema.json (producer_binding: the credential handle presented)
#[test]
fn a_producer_binds_the_credential_it_presented() {
    let rules = rules();
    sample_event(&rules)
        .with_producer(
            Producer::new(ADA)
                .with_accessor("auth/accessor-7")
                .with_policy("records-write")
                .with_creation_ttl(3600)
                .bound_at(AT),
        )
        .validate(&rules)
        .expect("a producer binding");

    assert_eq!(
        code(
            sample_event(&rules)
                .with_producer(Producer::new(ADA).with_creation_ttl(-1))
                .validate(&rules)
        ),
        "schema_violation"
    );
    assert_eq!(
        code(
            sample_event(&rules)
                .with_producer(Producer::new(ADA).bound_at("soon"))
                .validate(&rules)
        ),
        "invalid_timestamp"
    );
    assert_eq!(
        code(
            sample_event(&rules)
                .with_producer(Producer::new(ADA).with_accessor("a secret value"))
                .validate(&rules)
        ),
        "schema_violation"
    );
    assert_eq!(
        code(
            sample_event(&rules)
                .with_producer(Producer::new("diverge:event:x"))
                .validate(&rules)
        ),
        "invalid_identifier"
    );

    // The handle is bound to a participant the ledger can resolve, not merely to a well-shaped one.
    let mut ledger = sample_ledger(&rules);
    let unbound = sample_event(&rules).with_producer(Producer::new("diverge:participant:outsider"));
    assert_eq!(
        code(ledger.append_event(&rules, unbound)),
        "unknown_participant"
    );
    let bound = sample_event(&rules).with_producer(Producer::new(ADA));
    ledger
        .append_event(&rules, bound)
        .expect("a producer resolves");
}

#[test]
fn a_receipt_actor_must_be_a_participant_the_ledger_holds() {
    let rules = rules();
    let mut ledger = sample_ledger(&rules);
    let outsider = sample_event(&rules).with_receipt(Receipt::new(
        AT,
        "diverge:participant:outsider",
        "recorded",
    ));
    assert_eq!(
        code(ledger.append_event(&rules, outsider)),
        "unknown_participant"
    );
}

#[test]
fn a_role_reference_needs_a_role_binding() {
    let rules = rules();
    let mut ledger = sample_ledger(&rules);
    let unbound = sample_event(&rules).with_role("diverge:role:captain");
    assert_eq!(
        code(ledger.append_event(&rules, unbound)),
        "undeclared_role"
    );

    let with_roles = rules_with_roles();
    let mut ledger = sample_ledger(&with_roles);
    ledger
        .append_event(
            &with_roles,
            sample_event(&with_roles).with_role("diverge:role:captain"),
        )
        .expect("the profile declares role, so the reference is classifiable");
}

#[test]
fn an_event_from_another_contract_is_refused() {
    let rules = rules();
    let other = Rules::new(
        Profile::default_profile(),
        Contract::new(
            Contract::default().participant_schema,
            "another-deployment.event/v1",
            Contract::default().evidence,
        )
        .expect("a contract"),
    )
    .expect("rules");
    assert_eq!(
        code(sample_event(&rules).validate(&other)),
        "schema_violation"
    );
}

#[test]
fn a_required_field_may_not_be_blanked_after_construction() {
    let rules = rules();
    let mut event = sample_event(&rules);
    event.participant = String::new();
    assert_eq!(code(event.validate(&rules)), "missing_field");
    let mut event = sample_event(&rules);
    event.occurred_at = "2026-12-26T10:00:00".to_owned();
    assert_eq!(code(event.validate(&rules)), "invalid_timestamp");
    let mut event = sample_event(&rules);
    event.placement = "main".to_owned();
    assert_eq!(code(event.validate(&rules)), "invalid_identifier");
}
