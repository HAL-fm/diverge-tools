//! The ported authority cases, at the gate seam.
//!
//! Every case names the source function it came from. The source answered with a dictionary carrying
//! `authorized`, `reason` and `record`, and its callers read `authorized` as a boolean; the port carries the
//! assertions rather than the plumbing, so a case that expected "not authorized, because the record is
//! inactive" expects [`Refusal::InactiveParticipant`] here and the reason it named is the standing the
//! refusal carries.
//!
//! Divergences from the source are marked where they occur. Each one is a place the source let something
//! through, and the case asserts the refusal rather than the permission.

mod support;

use std::cell::Cell;

use authority_check::{
    AttestationSource, Commission, Confirmer, Gate, GrantRule, GrantRules, InMemoryAttestation,
    InMemoryCommissions, InMemoryRegistry, Judgement, JudgementChoice, Participant, ProcedureMatch,
    Refusal, Request, ResolutionRules, Rule, Signals, Standing,
};
use support::{BARE, BUILDER, NOW, PAUSED, PROCEDURE, STRANGER, now, rules, signals, world};

/// A confirmer that counts how often it was asked and always says yes.
struct CountingConfirmer {
    calls: Cell<usize>,
}

impl Confirmer for CountingConfirmer {
    fn confirm(&self, _procedure: &str, _producer: &str) -> Option<Judgement> {
        self.calls.set(self.calls.get() + 1);
        Some(Judgement::new(JudgementChoice::Proceed, 0.99))
    }
}

/// An attestation source that counts how often it was asked and attests nothing.
struct CountingAttestation {
    calls: Cell<usize>,
}

impl AttestationSource for CountingAttestation {
    fn attest(&self) -> Result<Signals, Refusal> {
        self.calls.set(self.calls.get() + 1);
        Ok(Signals::new())
    }
}

// ported: scripts/sql_harness/harness_gate.py::gate (the deterministic registry rule it composes first)
#[test]
fn a_registered_active_participant_with_a_covering_grant_proceeds() {
    let verdict = world()
        .check(BUILDER, PROCEDURE)
        .expect("a registered, active participant holding the grant");

    assert_eq!(verdict.participant, BUILDER);
    assert_eq!(verdict.procedure, PROCEDURE);
    assert_eq!(verdict.required_grant, PROCEDURE);
    assert_eq!(verdict.grant, PROCEDURE);
    assert_eq!(verdict.actor_id(), "actor:builder");
    assert_eq!(verdict.actor.rule, "builder-flow");
    assert_eq!(verdict.actor.attested, vec!["host-root".to_owned()]);
}

// ported: scripts/sql_harness/harness_gate.py::gate (the registry lookup that returns no record)
#[test]
fn an_unregistered_producer_is_refused() {
    let refusal = world()
        .check(STRANGER, PROCEDURE)
        .expect_err("a producer with no record");
    assert_eq!(refusal.code(), "unknown_participant");
    assert_eq!(refusal.participant(), Some(STRANGER));
    assert!(refusal.to_string().contains("fail-closed"));
}

// ported: scripts/sql_harness/harness_gate.py::gate (the status test on the record it found)
#[test]
fn a_suspended_participant_is_refused() {
    match world().check(PAUSED, PROCEDURE) {
        Err(refusal @ Refusal::InactiveParticipant { .. }) => {
            assert_eq!(refusal.code(), "inactive_participant");
            assert_eq!(refusal.participant(), Some(PAUSED));
            assert!(refusal.to_string().contains("suspended"));
        }
        other => panic!("expected an inactive-participant refusal, got {other:?}"),
    }
}

// ported: scripts/sql_harness/harness_gate.py::gate (any status other than the active one)
#[test]
fn a_status_the_crate_does_not_name_is_refused_rather_than_trusted() {
    let registry = InMemoryRegistry::with(
        Participant::active("participant:fresh")
            .with_standing(Standing::from_status("pending"))
            .with_grants([PROCEDURE]),
    );
    match world()
        .with_registry(registry)
        .check("participant:fresh", PROCEDURE)
    {
        Err(refusal @ Refusal::InactiveParticipant { .. }) => {
            assert_eq!(refusal.code(), "inactive_participant");
            assert!(refusal.to_string().contains("unrecognised"));
        }
        other => panic!("expected an inactive-participant refusal, got {other:?}"),
    }
}

// ported: scripts/sql_harness/harness_gate.py::gate (the `capability_grants` check, empty case)
#[test]
fn a_participant_with_no_grants_is_refused() {
    match world().check(BARE, PROCEDURE) {
        Err(refusal @ Refusal::MissingGrant { .. }) => {
            assert_eq!(refusal.code(), "missing_grant");
            assert_eq!(refusal.procedure(), Some(PROCEDURE));
            assert!(refusal.to_string().contains("carries no grants"));
        }
        other => panic!("expected a missing-grant refusal, got {other:?}"),
    }
}

// ported: scripts/sql_harness/harness_gate.py::gate (the `capability_grants` check, short case)
#[test]
fn a_participant_whose_grants_do_not_cover_the_procedure_is_refused() {
    let registry = InMemoryRegistry::with(
        Participant::active("participant:clerk").with_grants(["reports:read"]),
    );
    match world()
        .with_registry(registry)
        .check("participant:clerk", PROCEDURE)
    {
        Err(refusal @ Refusal::InsufficientGrant { .. }) => {
            assert_eq!(refusal.code(), "insufficient_grant");
            assert!(refusal.to_string().contains("reports:read"));
        }
        other => panic!("expected an insufficient-grant refusal, got {other:?}"),
    }
}

// ported: scripts/sql_harness/harness_gate.py::gate (a single wildcard grant covers everything)
#[test]
fn a_wildcard_grant_covers_every_procedure() {
    let registry =
        InMemoryRegistry::with(Participant::active("participant:office").with_grants(["*"]));
    let verdict = world()
        .with_registry(registry)
        .check("participant:office", "anything:at-all")
        .expect("the wildcard covers the procedure");
    assert_eq!(verdict.grant, "*");
}

// ported: scripts/sql_harness/harness_gate.py::gate (a grant string is compared, not interpreted)
#[test]
fn a_scope_wildcard_covers_its_scope_and_no_more() {
    let registry =
        InMemoryRegistry::with(Participant::active("participant:keeper").with_grants(["repos:*"]));
    let world = world().with_registry(registry);
    assert!(world.check("participant:keeper", PROCEDURE).is_ok());
    assert_eq!(
        world
            .check("participant:keeper", "reports:write")
            .expect_err("another scope")
            .code(),
        "insufficient_grant"
    );
}

// ported: scripts/sql_harness/harness_gate.py::gate (divergence: the source matched the required
// keyword as a substring of a grant, so an unrelated grant whose text contained it covered the
// procedure; this crate matches the grant as a whole)
#[test]
fn a_substring_grant_no_longer_covers() {
    let registry = InMemoryRegistry::with(
        Participant::active("participant:clerk").with_grants(["unrelated-repos:write-and-more"]),
    );
    assert_eq!(
        world()
            .with_registry(registry)
            .check("participant:clerk", PROCEDURE)
            .expect_err("a grant that merely contains the keyword")
            .code(),
        "insufficient_grant"
    );
}

#[test]
fn an_empty_producer_is_refused() {
    let refusal = world().check("", PROCEDURE).expect_err("no producer");
    assert_eq!(refusal.code(), "empty_participant");
    assert_eq!(refusal, Refusal::EmptyParticipant);
}

#[test]
fn a_whitespace_producer_is_refused() {
    let refusal = world()
        .check("   \t ", PROCEDURE)
        .expect_err("blank producer");
    assert_eq!(refusal.code(), "empty_participant");
}

#[test]
fn a_whitespace_procedure_is_refused() {
    let refusal = world()
        .check(BUILDER, "\n\t ")
        .expect_err("blank procedure");
    assert_eq!(refusal.code(), "empty_procedure");
    assert_eq!(refusal, Refusal::EmptyProcedure);
}

#[test]
fn a_producer_id_is_matched_after_trimming() {
    let verdict = world()
        .check("  participant:builder  ", "  repos:write  ")
        .expect("padding is not identity");
    assert_eq!(verdict.participant, BUILDER);
    assert_eq!(verdict.procedure, PROCEDURE);
}

#[test]
fn an_alias_resolves_to_the_record_it_names() {
    let registry = support::registry().declare_alias("urn:diverge:agent:builder", BUILDER);
    let verdict = world()
        .with_registry(registry)
        .check("urn:diverge:agent:builder", PROCEDURE)
        .expect("the alias is declared");
    assert_eq!(verdict.participant, BUILDER);
}

// ported: scripts/sql_harness/harness_gate.py::gate (the `else` branch of the procedure-to-keyword map)
#[test]
fn the_required_grant_is_the_procedure_when_no_rule_matches() {
    let registry = InMemoryRegistry::with(
        Participant::active("participant:deployer").with_grants(["deploy:prod"]),
    );
    let verdict = world()
        .with_registry(registry)
        .check("participant:deployer", "deploy:prod")
        .expect("the fallback names the procedure");
    assert_eq!(verdict.required_grant, "deploy:prod");
}

// ported: scripts/sql_harness/harness_gate.py::gate (the two hardcoded procedure families it routed to a
// stable grant keyword, rewritten as a table)
#[test]
fn the_grant_table_routes_a_procedure_to_its_keyword() {
    let grants = GrantRules::new([
        GrantRule::new(
            ProcedureMatch::Contains("materialize".to_owned()),
            "repos:write",
        ),
        GrantRule::new(
            ProcedureMatch::Prefix("urn:diverge:inference:".to_owned()),
            "inference",
        ),
    ])
    .expect("a well-formed table");

    assert_eq!(grants.required("run:materialize:kb"), "repos:write");
    assert_eq!(grants.required("urn:diverge:inference:chat"), "inference");
    assert_eq!(grants.required("build:site"), "build:site");

    let registry =
        InMemoryRegistry::with(Participant::active("participant:agent").with_grants(["inference"]));
    let verdict = world()
        .with_registry(registry)
        .with_grant_rules(grants)
        .check("participant:agent", "urn:diverge:inference:chat")
        .expect("the table routes the procedure to the grant it holds");
    assert_eq!(verdict.required_grant, "inference");
    assert_eq!(verdict.grant, "inference");
}

#[test]
fn a_grant_rule_with_an_empty_keyword_is_refused() {
    match GrantRules::new([GrantRule::new(ProcedureMatch::Any, "  ")]) {
        Err(refusal @ Refusal::InvalidGrantRule { .. }) => {
            assert_eq!(refusal.code(), "invalid_grant_rule");
            assert_eq!(
                refusal,
                Refusal::InvalidGrantRule {
                    index: 0,
                    problem: "grant keyword is empty"
                }
            );
        }
        other => panic!("expected an invalid-grant-rule refusal, got {other:?}"),
    }
}

#[test]
fn a_grant_rule_with_empty_match_text_is_refused() {
    assert_eq!(
        GrantRules::new([GrantRule::new(
            ProcedureMatch::Prefix(String::new()),
            "repos:write"
        )])
        .expect_err("a prefix of nothing selects nothing")
        .code(),
        "invalid_grant_rule"
    );
}

// ported: scripts/sql_harness/harness_gate.py::_commission_for
#[test]
fn a_matching_unexpired_commission_is_recorded() {
    let commissions = InMemoryCommissions::new([Commission::new("commission:1", PROCEDURE)
        .for_producer(BUILDER)
        .expiring_at(authority_check::Instant::from_seconds(NOW + 3_600))])
    .expect("a well-formed commission");

    let verdict = world()
        .with_commissions(commissions)
        .check(BUILDER, PROCEDURE)
        .expect("the commission confirms an already-authorised request");
    assert_eq!(verdict.confirmation.commission(), Some("commission:1"));
    assert!(verdict.is_confirmed());
}

// ported: scripts/sql_harness/harness_gate.py::_commission_for (an expiry in the past)
#[test]
fn an_expired_commission_is_not_recorded() {
    let commissions = InMemoryCommissions::new([Commission::new("commission:1", PROCEDURE)
        .expiring_at(authority_check::Instant::from_seconds(NOW - 1))])
    .expect("a well-formed commission");

    let verdict = world()
        .with_commissions(commissions)
        .check(BUILDER, PROCEDURE)
        .expect("authority does not depend on a commission");
    assert_eq!(verdict.confirmation.commission(), None);
    assert!(!verdict.is_confirmed());
}

// ported: scripts/sql_harness/harness_gate.py::_commission_for (the comparison is `expires < now`)
#[test]
fn a_commission_expiring_exactly_now_is_still_unexpired() {
    let commissions =
        InMemoryCommissions::new([Commission::new("commission:1", PROCEDURE).expiring_at(now())])
            .expect("a well-formed commission");
    assert_eq!(
        world()
            .with_commissions(commissions)
            .check(BUILDER, PROCEDURE)
            .expect("authorised")
            .confirmation
            .commission(),
        Some("commission:1")
    );
}

// ported: scripts/sql_harness/harness_gate.py::_commission_for (the procedure must match exactly)
#[test]
fn a_commission_for_another_procedure_does_not_match() {
    let commissions = InMemoryCommissions::new([Commission::new("commission:1", "repos:admin")])
        .expect("a well-formed commission");
    assert_eq!(
        world()
            .with_commissions(commissions)
            .check(BUILDER, PROCEDURE)
            .expect("authorised")
            .confirmation
            .commission(),
        None
    );
}

// ported: scripts/sql_harness/harness_gate.py::_commission_for (a commission with no producer)
#[test]
fn a_commission_without_a_producer_matches_any_producer() {
    let commissions = InMemoryCommissions::new([Commission::new("commission:1", PROCEDURE)])
        .expect("a well-formed commission");
    assert_eq!(
        world()
            .with_commissions(commissions)
            .check(BUILDER, PROCEDURE)
            .expect("authorised")
            .confirmation
            .commission(),
        Some("commission:1")
    );
}

// ported: scripts/sql_harness/harness_gate.py::_commission_for (a commission written for another producer)
#[test]
fn a_commission_for_another_producer_does_not_match() {
    let commissions =
        InMemoryCommissions::new([Commission::new("commission:1", PROCEDURE).for_producer(PAUSED)])
            .expect("a well-formed commission");
    assert_eq!(
        world()
            .with_commissions(commissions)
            .check(BUILDER, PROCEDURE)
            .expect("authorised")
            .confirmation
            .commission(),
        None
    );
}

// ported: scripts/sql_harness/harness_gate.py::_commission_for (no `expires` key)
#[test]
fn a_commission_without_an_expiry_never_expires() {
    let commissions = InMemoryCommissions::new([Commission::new("commission:1", PROCEDURE)])
        .expect("a well-formed commission");
    let verdict = world()
        .with_commissions(commissions)
        .check_at(
            BUILDER,
            PROCEDURE,
            authority_check::Instant::from_seconds(i64::MAX),
        )
        .expect("authorised");
    assert_eq!(verdict.confirmation.commission(), Some("commission:1"));
}

// ported: scripts/sql_harness/harness_gate.py::gate (a commission is declared work, not authority)
#[test]
fn a_commission_cannot_authorise_a_stranger() {
    let commissions = InMemoryCommissions::new([
        Commission::new("commission:1", PROCEDURE).for_producer(STRANGER)
    ])
    .expect("a well-formed commission");
    assert_eq!(
        world()
            .with_commissions(commissions)
            .check(STRANGER, PROCEDURE)
            .expect_err("a commission is not a registration")
            .code(),
        "unknown_participant"
    );
}

#[test]
fn an_empty_commission_id_is_refused() {
    assert_eq!(
        InMemoryCommissions::new([Commission::new(" ", PROCEDURE)])
            .expect_err("a commission that cannot be cited")
            .code(),
        "invalid_commission"
    );
}

// ported: scripts/sql_harness/harness_gate.py::judge_should_act (a judgement below the confidence gate is
// recorded, and the deterministic rule still decides)
#[test]
fn a_low_confidence_judgement_is_recorded_and_does_not_block() {
    let verdict = world()
        .with_judgement(Judgement::new(JudgementChoice::Proceed, 0.2))
        .check(BUILDER, PROCEDURE)
        .expect("a low-confidence opinion does not revoke an authorisation");
    assert!(!verdict.is_confirmed());
    match verdict.confirmation {
        authority_check::Confirmation::Judged {
            choice,
            confidence,
            confirmed,
        } => {
            assert_eq!(choice, JudgementChoice::Proceed);
            assert!((confidence - 0.2).abs() < f32::EPSILON);
            assert!(!confirmed);
        }
        other => panic!("expected a recorded judgement, got {other:?}"),
    }
}

// ported: scripts/sql_harness/harness_gate.py::judge_should_act (a judgement at the gate is a confirmation)
#[test]
fn a_judgement_at_the_floor_confirms() {
    let verdict = world()
        .with_judgement(Judgement::new(JudgementChoice::Proceed, 0.7))
        .check(BUILDER, PROCEDURE)
        .expect("authorised");
    assert!(verdict.is_confirmed());
}

// ported: scripts/sql_harness/harness_gate.py::gate (the judgement cannot block an authorised producer)
#[test]
fn a_halt_judgement_is_recorded_and_does_not_block() {
    let verdict = world()
        .with_judgement(Judgement::new(JudgementChoice::Halt, 0.99))
        .check(BUILDER, PROCEDURE)
        .expect("the deterministic rule is the authority");
    assert!(!verdict.is_confirmed());
}

// ported: scripts/sql_harness/harness_gate.py::gate (the judgement is only composed after the
// deterministic rule authorises, so a refusal never reaches it)
#[test]
fn a_judgement_is_never_consulted_when_authority_is_refused() {
    let registry = support::registry();
    let attestation = InMemoryAttestation::new(signals());
    let rules = rules();
    let confirmer = CountingConfirmer {
        calls: Cell::new(0),
    };
    let gate = Gate::new(&registry, &attestation, &rules).with_confirmer(&confirmer);

    assert_eq!(
        gate.check(&Request::new(STRANGER, PROCEDURE, now()))
            .expect_err("not registered")
            .code(),
        "unknown_participant"
    );
    assert_eq!(
        gate.check(&Request::new(PAUSED, PROCEDURE, now()))
            .expect_err("not active")
            .code(),
        "inactive_participant"
    );
    assert_eq!(confirmer.calls.get(), 0);
}

// ported: scripts/sql_harness/harness_gate.py::gate (authority is decided before the mechanical check, so
// a refused producer never causes an attestation)
#[test]
fn attestation_is_not_asked_when_authority_is_refused() {
    let registry = support::registry();
    let attestation = CountingAttestation {
        calls: Cell::new(0),
    };
    let rules = rules();
    let gate = Gate::new(&registry, &attestation, &rules);

    assert_eq!(
        gate.check(&Request::new(STRANGER, PROCEDURE, now()))
            .expect_err("not registered")
            .code(),
        "unknown_participant"
    );
    assert_eq!(attestation.calls.get(), 0);
}

// ported: scripts/sql_harness/harness_gate.py::gate (the mechanical check it composed, as a refusal)
#[test]
fn an_unavailable_attestation_is_refused() {
    let attestation = InMemoryAttestation::unavailable("platform module not present");
    match world()
        .with_attestation(attestation)
        .check(BUILDER, PROCEDURE)
    {
        Err(refusal @ Refusal::AttestationUnavailable { .. }) => {
            assert_eq!(refusal.code(), "attestation_unavailable");
            assert!(refusal.to_string().contains("platform module not present"));
        }
        other => panic!("expected an attestation refusal, got {other:?}"),
    }
}

#[test]
fn a_request_with_nothing_to_confirm_with_records_absent() {
    let verdict = world().check(BUILDER, PROCEDURE).expect("authorised");
    assert_eq!(verdict.confirmation, authority_check::Confirmation::Absent);
    assert!(!verdict.is_confirmed());
}

#[test]
fn an_identity_table_that_is_ambiguous_refuses_the_request() {
    let rules = ResolutionRules::unique([
        Rule::new("first", "actor:builder"),
        Rule::new("second", "actor:operator"),
    ])
    .expect("two catch-all rules are a legal table");
    assert_eq!(
        world()
            .with_rules(rules)
            .check(BUILDER, PROCEDURE)
            .expect_err("both rules match and disagree")
            .code(),
        "ambiguous_actor"
    );
}
