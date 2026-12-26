//! A participant, its canonical identifier, and the claims other platforms make about it.
//!
//! Each test names the contract rule it pins. Behaviour that came from the source is cited by file
//! path; behaviour the port changed says so where it happens.

use std::collections::BTreeMap;

use naming_profile::{Profile, RoleBinding};
use participation_record::{
    Contract, Error, EvidenceRule, IdentityClaim, Kind, Ledger, Participant, Review, Rules,
    Sponsor, Status,
};

fn rules() -> Rules {
    Rules::new(Profile::default_profile(), Contract::default())
        .expect("the default profile declares participant and event")
}

/// A profile that also declares `role`, which the default profile does not.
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

fn claim(platform: &str, identifier: &str) -> IdentityClaim {
    IdentityClaim::new(platform, identifier).expect("a well-formed claim")
}

fn ada(rules: &Rules) -> Participant {
    Participant::new(rules, "ada lovelace", Kind::Human, "Ada Lovelace").expect("a participant")
}

// ported: schemas/agent.schema.json (agent_id is minted from the naming profile, not written here)
#[test]
fn the_identifier_is_minted_through_the_naming_profile() {
    let rules = rules();
    let participant = ada(&rules);
    assert_eq!(participant.id, "diverge:participant:ada-lovelace");
    assert_eq!(participant.kind, Kind::Human);
    assert_eq!(participant.status, Status::Active);
    assert_eq!(participant.schema, "participation-record.participant/v0");
    participant.validate(&rules).expect("it conforms");
    // The mint is the profile's answer, not a second grammar: the same slug under another role is
    // refused, because the profile says which prefix a role carries.
    assert_eq!(
        rules
            .mint(participation_record::EVENT_ROLE, "ada lovelace")
            .expect("an event id"),
        "diverge:event:ada-lovelace"
    );
}

// gotcha: the reference resolved a record by its mutable label (mcp_server.py::get_agent reads
// <name>.yaml). Here the label is a label and every citation is by identifier.
#[test]
fn a_participant_is_cited_by_identifier_and_never_by_label() {
    let rules = rules();
    let participant = Participant::with_id(
        &rules,
        "diverge:participant:ada",
        Kind::Human,
        "The Analyst",
    )
    .expect("an adopted identifier");
    assert_eq!(participant.name, "The Analyst");
    let renamed = Participant {
        name: "Ada".to_owned(),
        ..participant.clone()
    };
    assert_eq!(
        renamed.id, participant.id,
        "a rename does not move the record"
    );
    assert_eq!(
        code(Participant::with_id(&rules, "ada", Kind::Human, "Ada")),
        "invalid_identifier",
        "a bare slug is not a reference"
    );
}

// ported: schemas/agent.schema.json (agent_id pattern: an identifier, classified by the profile)
#[test]
fn an_adopted_identifier_must_classify_as_a_participant() {
    let rules = rules();
    for bad in [
        "",
        "diverge:participant:",
        "diverge:event:something",
        "diverge:participant:Ada",
        "not a participant identifier",
        " diverge:participant:ada",
        "urn:diverge:chat:channel:ops",
    ] {
        let error = Participant::with_id(&rules, bad, Kind::Human, "Ada");
        assert_eq!(
            error.expect_err("a refusal").code(),
            "invalid_identifier",
            "{bad:?}"
        );
    }
}

// ported: schemas/agent.schema.json (name has minLength 1)
#[test]
fn a_label_is_required() {
    let rules = rules();
    assert_eq!(
        code(Participant::new(&rules, "ada", Kind::Human, "")),
        "missing_field"
    );
    assert_eq!(
        code(Participant::new(&rules, "ada", Kind::Human, "   ")),
        "missing_field"
    );
    let mut participant = ada(&rules);
    participant.name = String::new();
    assert_eq!(code(participant.validate(&rules)), "missing_field");
}

#[test]
fn a_slug_that_normalises_to_nothing_is_refused() {
    let rules = rules();
    for bad in ["", "   ", "!!!", "..."] {
        assert_eq!(
            code(Participant::new(&rules, bad, Kind::Human, "Ada")),
            "invalid_identifier",
            "{bad:?}"
        );
    }
}

// One participant, one canonical identifier, many platform claims. ported: schemas/agent.schema.json
// (identity_claims: platform-local identifiers are claims this record carries, not names).
#[test]
fn many_platform_claims_resolve_to_one_identifier() {
    let rules = rules();
    let participant = ada(&rules)
        .with_claim(claim("chat", "ada@chat.example"))
        .with_claim(claim("forge", "ada"))
        .with_claim(claim("mail", "ada@mail.example").verified_at("2026-12-01T09:00:00Z"));
    participant.validate(&rules).expect("it conforms");
    let mut ledger = Ledger::new();
    ledger
        .insert_participant(&rules, participant.clone())
        .expect("it records");
    for (platform, identifier) in [
        ("chat", "ada@chat.example"),
        ("forge", "ada"),
        ("mail", "ada@mail.example"),
    ] {
        assert_eq!(
            ledger.claimant(platform, identifier),
            Some("diverge:participant:ada-lovelace"),
            "{platform}:{identifier}"
        );
    }
    assert_eq!(ledger.claimant("forge", "someone-else"), None);
    assert_eq!(ledger.participant_count(), 1);
    assert_eq!(participant.claims_on("chat").len(), 1);
}

// ported: schemas/agent.schema.json (identity_claims items require platform and identifier)
#[test]
fn a_claim_needs_a_platform_and_an_identifier() {
    assert_eq!(code(IdentityClaim::new("", "ada")), "missing_field");
    assert_eq!(code(IdentityClaim::new("   ", "ada")), "missing_field");
    assert_eq!(code(IdentityClaim::new("chat", "")), "missing_field");
    assert_eq!(code(IdentityClaim::new("chat", "  ")), "missing_field");
}

#[test]
fn a_claim_platform_must_be_a_slug() {
    for bad in ["Chat", "chat platform", "chat/example", "chat.example!"] {
        assert_eq!(
            code(IdentityClaim::new(bad, "ada")),
            "schema_violation",
            "{bad:?}"
        );
    }
    assert!(IdentityClaim::new("chat.example-1", "ada").is_ok());
}

#[test]
fn a_claim_identifier_must_be_an_ascii_token() {
    for bad in [
        "ada lovelace".to_owned(),
        "ada\tlovelace".to_owned(),
        "ada\n".to_owned(),
        "a".repeat(513),
        "ada\u{00e9}".to_owned(),
    ] {
        let error = IdentityClaim::new("chat", bad.clone()).expect_err("a refusal");
        assert_eq!(error.code(), "schema_violation", "{bad:?}");
    }
    assert!(IdentityClaim::new("chat", "ada:lovelace@example.test").is_ok());
}

// gotcha: the reference declares "format": "date-time" and its validator does not enforce format, so
// a claim verified "yesterday" conformance-passes there and is refused here.
#[test]
fn a_verification_instant_must_be_a_timestamp() {
    let rules = rules();
    for bad in [
        "yesterday",
        "2026-12-26",
        "2026-12-26 10:00:00Z",
        "2026-02-30T00:00:00Z",
        "2026-12-26T25:00:00Z",
        "2026-12-26T10:00:00",
        "",
    ] {
        let claimed = claim("chat", "ada").verified_at(bad);
        let error = claimed.validate().expect_err("a refusal");
        assert!(
            matches!(error.code(), "invalid_timestamp" | "missing_field"),
            "{bad:?} gave {}",
            error.code()
        );
        let mut participant = ada(&rules);
        participant.claims.push(claimed);
        assert_eq!(code(participant.validate(&rules)), error.code(), "{bad:?}");
    }
    for good in [
        "2026-12-26T10:00:00Z",
        "2026-12-26T10:00:00.250Z",
        "2026-12-26T10:00:00+02:00",
        "2024-02-29T23:59:59-05:00",
    ] {
        claim("chat", "ada")
            .verified_at(good)
            .validate()
            .unwrap_or_else(|error| panic!("{good:?}: {error}"));
    }
}

#[test]
fn one_participant_cannot_list_a_claim_twice() {
    let rules = rules();
    let participant = ada(&rules)
        .with_claim(claim("chat", "ada@chat.example"))
        .with_claim(claim("chat", "ada@chat.example"));
    assert_eq!(code(participant.validate(&rules)), "duplicate_claim");
    let mut ledger = Ledger::new();
    assert_eq!(
        code(ledger.insert_participant(&rules, participant)),
        "duplicate_claim"
    );
    assert!(ledger.is_empty(), "a refused insert records nothing");
}

// The rule the whole crate exists to enforce: one claim belongs to exactly one participant.
#[test]
fn two_participants_cannot_hold_the_same_claim() {
    let rules = rules();
    let mut ledger = Ledger::new();
    ledger
        .insert_participant(
            &rules,
            ada(&rules).with_claim(claim("chat", "shared@chat.example")),
        )
        .expect("the first claimant wins");
    let error = ledger
        .insert_participant(
            &rules,
            Participant::new(&rules, "grace hopper", Kind::Human, "Grace Hopper")
                .expect("a participant")
                .with_claim(claim("chat", "shared@chat.example")),
        )
        .expect_err("a refusal");
    assert_eq!(error.code(), "conflicting_claim");
    assert_eq!(
        error,
        Error::ConflictingClaim {
            platform: "chat".to_owned(),
            identifier: "shared@chat.example".to_owned(),
            held_by: "diverge:participant:ada-lovelace".to_owned(),
            claimed_by: "diverge:participant:grace-hopper".to_owned(),
        }
    );
    assert_eq!(ledger.participant_count(), 1);
}

#[test]
fn a_claim_must_not_be_another_participants_identifier() {
    let rules = rules();
    let mut ledger = Ledger::new();
    ledger
        .insert_participant(&rules, ada(&rules))
        .expect("it records");
    let error = ledger
        .insert_participant(
            &rules,
            Participant::new(&rules, "grace", Kind::Human, "Grace Hopper")
                .expect("a participant")
                .with_claim(claim("chat", "diverge:participant:ada-lovelace")),
        )
        .expect_err("a refusal");
    assert_eq!(error.code(), "conflicting_claim");
    assert_eq!(
        error,
        Error::ConflictingClaim {
            platform: "chat".to_owned(),
            identifier: "diverge:participant:ada-lovelace".to_owned(),
            held_by: "diverge:participant:ada-lovelace".to_owned(),
            claimed_by: "diverge:participant:grace".to_owned(),
        }
    );
}

/// The other insertion order, and the one that was missing.
///
/// The case above covers a claim that arrives after the participant it names. This covers a
/// participant that arrives after a claim on the identifier it wants. Both are the same collision,
/// and before the fix only one of them was refused, so the ledger's answer depended on which row was
/// written first.
#[test]
fn a_participant_must_not_arrive_on_another_participants_claim() {
    let rules = rules();
    let mut ledger = Ledger::new();
    ledger
        .insert_participant(
            &rules,
            ada(&rules).with_claim(claim("chat", "diverge:participant:grace")),
        )
        .expect("a claim on a token no participant holds is recorded");
    let error = ledger
        .insert_participant(
            &rules,
            Participant::new(&rules, "grace", Kind::Human, "Grace Hopper").expect("a participant"),
        )
        .expect_err("a refusal");
    assert_eq!(error.code(), "conflicting_claim");
    assert_eq!(
        error,
        Error::ConflictingClaim {
            platform: "chat".to_owned(),
            identifier: "diverge:participant:grace".to_owned(),
            held_by: "diverge:participant:ada-lovelace".to_owned(),
            claimed_by: "diverge:participant:grace".to_owned(),
        }
    );
    assert_eq!(
        ledger.participant_count(),
        1,
        "the refused write is not applied"
    );
}

/// The property, rather than either case: the order must not decide the answer.
#[test]
fn the_order_the_two_rows_arrive_in_does_not_change_the_refusal() {
    let rules = rules();
    let token = "diverge:participant:grace";

    let mut claim_first = Ledger::new();
    claim_first
        .insert_participant(&rules, ada(&rules).with_claim(claim("chat", token)))
        .expect("a claim on a token no participant holds is recorded");
    let refused_participant = claim_first
        .insert_participant(
            &rules,
            Participant::new(&rules, "grace", Kind::Human, "Grace Hopper").expect("a participant"),
        )
        .expect_err("the participant whose identifier that is must be refused");

    let mut participant_first = Ledger::new();
    participant_first
        .insert_participant(
            &rules,
            Participant::new(&rules, "grace", Kind::Human, "Grace Hopper").expect("a participant"),
        )
        .expect("it records");
    let refused_claim = participant_first
        .insert_participant(&rules, ada(&rules).with_claim(claim("chat", token)))
        .expect_err("the claim on another participant's identifier must be refused");

    // The refusal names different roles depending on who was writing - whoever is writing is
    // `claimed_by`, whoever is already there is `held_by` - so the pair is compared as a set.
    fn collision(error: &Error) -> (String, String, String) {
        match error {
            Error::ConflictingClaim {
                platform,
                identifier,
                held_by,
                claimed_by,
            } => {
                let mut pair = [held_by.clone(), claimed_by.clone()];
                pair.sort();
                (platform.clone(), identifier.clone(), pair.join(" "))
            }
            other => panic!("expected a conflicting claim, got {other:?}"),
        }
    }

    assert_eq!(refused_participant.code(), "conflicting_claim");
    assert_eq!(refused_claim.code(), "conflicting_claim");
    assert_eq!(
        collision(&refused_participant),
        collision(&refused_claim),
        "the same collision must be reported the same way whichever row arrived first"
    );
}

#[test]
fn a_participant_cannot_be_recorded_twice() {
    let rules = rules();
    let mut ledger = Ledger::new();
    ledger
        .insert_participant(&rules, ada(&rules))
        .expect("it records");
    assert_eq!(
        code(ledger.insert_participant(&rules, ada(&rules))),
        "duplicate_participant"
    );
}

// A reference this crate cannot classify is a reference it cannot refuse, so an undeclared role is a
// refusal rather than an unchecked field.
#[test]
fn a_reference_needs_a_role_the_profile_declares() {
    let rules = rules();
    let participant = ada(&rules).with_role("diverge:role:captain");
    assert_eq!(code(participant.validate(&rules)), "undeclared_role");

    let with_roles = rules_with_roles();
    ada(&with_roles)
        .with_role("diverge:role:captain")
        .validate(&with_roles)
        .expect("the profile declares role, so the reference is classifiable");
    // The binding is the deployment's: an identifier that is not a role identifier still fails.
    assert_eq!(
        code(
            ada(&with_roles)
                .with_role("diverge:participant:ada")
                .validate(&with_roles)
        ),
        "invalid_identifier"
    );
}

#[test]
fn a_placement_must_be_a_placement() {
    let rules = rules();
    for bad in [
        "main",
        "diverge:participant:ada",
        "urn:diverge:chat:channel:ops",
    ] {
        assert_eq!(
            code(ada(&rules).with_placement(bad).validate(&rules)),
            "invalid_identifier",
            "{bad:?}"
        );
    }
    ada(&rules)
        .with_placement("diverge:subject.placement:workshop")
        .validate(&rules)
        .expect("a placement resolves");
}

// ported: schemas/agent.schema.json (sponsor: a participant, the one declared exception, or null)
#[test]
fn a_sponsor_is_a_participant_or_the_one_exception() {
    let rules = rules();
    assert_eq!(
        code(
            ada(&rules)
                .with_sponsor(Sponsor::participant("captain"))
                .validate(&rules)
        ),
        "invalid_identifier"
    );
    ada(&rules)
        .with_sponsor(Sponsor::founding())
        .validate(&rules)
        .expect("the founding exception is a variant, not a string, which is why it validates");
    ada(&rules)
        .with_sponsor(Sponsor::participant("diverge:participant:captain"))
        .validate(&rules)
        .expect("a participant sponsor resolves");
    let id = ada(&rules).id;
    assert_eq!(
        code(
            ada(&rules)
                .with_sponsor(Sponsor::participant(id.clone()))
                .validate(&rules)
        ),
        "schema_violation",
        "a participant cannot answer for itself"
    );
    let mut empty = ada(&rules);
    empty.sponsor = Some(Sponsor::Participant(String::new()));
    assert_eq!(code(empty.validate(&rules)), "missing_field");
}

#[test]
fn evidence_is_a_content_address_and_nothing_else() {
    let rules = rules();
    for bad in [
        "https://example.test/receipt.json",
        "artifact://sha256/not-a-digest",
        "artifact://sha256/AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA",
        "artifact://sha512/aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
    ] {
        assert_eq!(
            code(ada(&rules).with_evidence(bad).validate(&rules)),
            "invalid_evidence",
            "{bad:?}"
        );
    }
    ada(&rules)
        .with_evidence(format!("artifact://sha256/{}", "a".repeat(64)))
        .validate(&rules)
        .expect("a digest is evidence");
}

#[test]
fn a_contract_tag_must_be_shaped() {
    let evidence = EvidenceRule::new("artifact", "sha256").expect("an evidence rule");
    assert_eq!(
        code(Contract::new("", "x.event/v0", evidence.clone())),
        "missing_field"
    );
    for bad in [
        "participant",
        "participant/v",
        "Participant/v0",
        "participant/0",
        "/v0",
    ] {
        assert_eq!(
            code(Contract::new(bad, "x.event/v0", evidence.clone())),
            "schema_violation",
            "{bad:?}"
        );
    }
    assert_eq!(code(EvidenceRule::new("artifact", "")), "missing_field");
    assert_eq!(
        code(EvidenceRule::new("Artifact", "sha256")),
        "schema_violation"
    );
}

#[test]
fn a_rules_set_needs_participant_and_event_roles() {
    let empty = Profile {
        roles: BTreeMap::new(),
    };
    assert_eq!(
        code(Rules::new(empty, Contract::default())),
        "undeclared_role"
    );
    // The contract is checked before anything is recorded, so a hand-built one is still refused.
    let mut contract = Contract::default();
    contract.evidence.scheme = String::new();
    assert_eq!(
        code(Rules::new(Profile::default_profile(), contract)),
        "missing_field"
    );
}

#[test]
fn a_record_from_another_contract_is_refused() {
    let rules = rules();
    let other = Rules::new(
        Profile::default_profile(),
        Contract::new(
            "another-deployment.participant/v1",
            "another-deployment.event/v1",
            EvidenceRule::new("artifact", "sha256").expect("an evidence rule"),
        )
        .expect("a contract"),
    )
    .expect("rules");
    assert_eq!(code(ada(&rules).validate(&other)), "schema_violation");
}

#[test]
fn kind_and_status_round_trip_and_refuse_anything_else() {
    for kind in Kind::ALL {
        assert_eq!(Kind::parse(kind.as_str()), Ok(kind));
    }
    for status in Status::ALL {
        assert_eq!(Status::parse(status.as_str()), Ok(status));
    }
    assert_eq!(code(Kind::parse("robot")), "unknown_kind");
    assert_eq!(code(Status::parse("gone")), "unknown_status");
    assert_eq!(Kind::parse("process"), Ok(Kind::Process));
}

#[test]
fn a_review_block_is_instants_and_a_reviewer() {
    let rules = rules();
    ada(&rules)
        .with_review(
            Review::new()
                .reviewed_at("2026-11-01T09:00:00Z")
                .due_at("2027-05-01T09:00:00Z")
                .by("diverge:participant:captain"),
        )
        .validate(&rules)
        .expect("a review block");

    let mut instant = ada(&rules);
    instant.review = Some(Review::new().reviewed_at("last tuesday"));
    let error = instant.validate(&rules).expect_err("a refusal");
    assert_eq!(error.code(), "invalid_timestamp");
    assert_eq!(
        error,
        Error::InvalidTimestamp {
            field: "review.last_reviewed_at",
            text: "last tuesday".to_owned(),
            problem: "shorter than a full date and time",
        }
    );

    let mut reviewer = ada(&rules);
    reviewer.review = Some(Review::new().by("captain"));
    assert_eq!(code(reviewer.validate(&rules)), "invalid_identifier");
}

#[test]
fn a_required_field_may_not_be_blanked_after_construction() {
    let rules = rules();
    let mut participant = ada(&rules);
    participant.id = String::new();
    assert_eq!(code(participant.validate(&rules)), "missing_field");
    let mut participant = ada(&rules);
    participant.name = "  ".to_owned();
    assert_eq!(code(participant.validate(&rules)), "missing_field");
    let mut participant = ada(&rules);
    participant.schema = String::new();
    assert_eq!(code(participant.validate(&rules)), "missing_field");
    let mut participant = ada(&rules);
    participant.schema = "someone-else.participant/v0".to_owned();
    assert_eq!(code(participant.validate(&rules)), "schema_violation");
}
