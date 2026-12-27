//! The enforcement ladder: one test per refusal code, and the order that decides which code wins.
//!
//! Each case names the reference function it comes from in a comment. The deviations are the gotchas
//! the story fixes, and each one says so where it is exercised.

mod support;

use delegated_commission::{
    Caller, Claim, CommissionRequest, CommissionRow, Decision, Delegation, Gate, GroupVocabulary,
    ItemScope, KeyRing, ObjectRef, Refusal, Scope, SignatureScheme, Term,
};
use support::{
    Counter, Ledger, Membership, Oracle, SIG_3, SIG_DELETE_CARD, SIG_GRANTOR_Q, SIG_PUBLISH_ONLY,
    SIGNED_DELETE_CARD, SIGNED_GRANTOR_Q, caller, claim, delegation, ring, row,
};

/// The instant every case decides at. The fixture row expires at 2_000.
const NOW: i64 = 1_000;

struct Harness {
    ledger: Ledger,
    usage: Counter,
    membership: Membership,
    ring: KeyRing,
    scheme: SignatureScheme,
    oracle: Oracle,
    vocabulary: GroupVocabulary,
}

impl Harness {
    fn new(rows: Vec<CommissionRow>) -> Self {
        Self {
            ledger: Ledger::new(rows),
            usage: Counter::answering(0),
            membership: Membership::holding(Vec::<String>::new()),
            ring: ring(),
            scheme: SignatureScheme::raw(),
            oracle: Oracle::reference(),
            vocabulary: GroupVocabulary::default(),
        }
    }

    fn decide(
        &self,
        delegation: &Delegation,
        caller: &Caller,
        request: &CommissionRequest<'_>,
    ) -> Decision {
        Gate::with_verifier(
            &self.ledger,
            &self.usage,
            &self.membership,
            &self.ring,
            &self.scheme,
            &self.oracle,
            &self.vocabulary,
        )
        .decide(delegation, caller, request)
    }

    fn decide_as(&self, delegation: &Delegation, request: &CommissionRequest<'_>) -> Decision {
        self.decide(delegation, &caller(), request)
    }
}

fn publish() -> CommissionRequest<'static> {
    CommissionRequest::new("publish_card", NOW)
}

fn assert_code(decision: &Decision, code: &str) {
    assert_eq!(decision.code(), Some(code), "decision was {decision:?}");
}

#[test]
fn no_commission_is_no_decision_at_all() {
    // `_enforce_commission` returns None before it touches the database.
    let harness = Harness {
        ledger: Ledger::unavailable(),
        ..Harness::new(Vec::new())
    };
    let decision = harness.decide_as(&Delegation::Absent, &publish());
    assert_eq!(decision, Decision::Uncommissioned);
    assert!(decision.is_uncommissioned());
    assert!(!decision.is_refused());
    assert_eq!(decision.label(), "uncommissioned");
    // No ledger read: an absent claim takes no decision, so nothing can fail.
    assert_eq!(harness.ledger.reads.get(), 0);
}

#[test]
fn an_unreadable_claim_is_a_refusal_never_an_absence() {
    // gotcha 4, deviation: the reference turned a non-JSON or non-object field into "no commission"
    // and skipped the narrowing. An adapter that cannot read the field says so.
    let harness = Harness {
        ledger: Ledger::unavailable(),
        ..Harness::new(Vec::new())
    };
    let decision = harness.decide_as(&Delegation::Unreadable, &publish());
    assert_code(&decision, "unreadable");
    assert_eq!(harness.ledger.reads.get(), 0);

    // A claim with no identifier is unreadable too, and that is decided before the signature.
    let nameless = Delegation::claim(Claim::new("", "agent-a", "person-p"), "");
    assert_code(&harness.decide_as(&nameless, &publish()), "unreadable");
}

#[test]
fn a_signature_that_does_not_cover_the_claim_is_unsigned() {
    // `_verify_commission`: key 3 signed these bytes, but only keys 1 and 2 are configured.
    let harness = Harness::new(vec![row()]);
    let decision = harness.decide_as(&Delegation::claim(claim(), SIG_3), &publish());
    assert_code(&decision, "unsigned");
    // Refused before the ledger was consulted.
    assert_eq!(harness.ledger.reads.get(), 0);

    let unreadable = Delegation::claim(claim(), "not base64");
    assert_code(&harness.decide_as(&unreadable, &publish()), "unsigned");
}

#[test]
fn a_claim_naming_no_ledger_row_is_unknown() {
    let harness = Harness::new(Vec::new());
    let decision = harness.decide_as(&delegation(), &publish());
    assert_eq!(
        decision.refusal(),
        Some(&Refusal::Unknown {
            uid: "c-001".to_owned()
        })
    );
    assert_code(&decision, "unknown");
}

#[test]
fn a_missing_row_refuses_before_any_scope_question() {
    // gotcha 6, deviation: the reference wrote `if row and not covers(...)`, so a token commission
    // whose row could not be found skipped the scope check and passed. A missing row is a refusal.
    let mut absent_scope = row();
    absent_scope.scope = Scope::nothing();
    let harness = Harness::new(Vec::new());
    let scoped = publish().on(ObjectRef::empty().in_collection("uncovered"));
    let decision = harness.decide_as(&delegation(), &scoped);
    assert_code(&decision, "unknown");
    assert!(!decision.is_accepted());
    assert_eq!(harness.ledger.reads.get(), 1);
    // The row itself would not have covered the object either; the missing row is what is reported.
    assert!(!absent_scope.scope.covers(
        &ObjectRef::empty().in_collection("uncovered"),
        &[],
        &GroupVocabulary::default()
    ));
}

#[test]
fn a_revoked_commission_is_refused_even_when_it_has_also_expired() {
    let mut revoked = row();
    revoked.revoked_at = Some(NOW - 10);
    revoked.lease_expires_at = NOW - 10;
    let harness = Harness::new(vec![revoked]);
    let decision = harness.decide_as(&delegation(), &publish());
    assert_eq!(
        decision.refusal(),
        Some(&Refusal::Revoked {
            uid: "c-001".to_owned()
        })
    );
    assert_code(&decision, "revoked");
}

#[test]
fn a_lease_expires_at_its_own_instant() {
    // `_enforce_commission` compares `lease_exp < now`, so equality refuses. The lease lookup in
    // `live_commission` requires `> now`; both halves of the asymmetry are pinned here and in
    // tests/lease.rs.
    let mut expired = row();
    expired.lease_expires_at = NOW;
    let harness = Harness::new(vec![expired]);
    let decision = harness.decide_as(&delegation(), &publish());
    assert_eq!(
        decision.refusal(),
        Some(&Refusal::Expired {
            uid: "c-001".to_owned(),
            lease_expires_at: NOW,
            now: NOW,
        })
    );
    assert_code(&decision, "expired");

    let mut almost = row();
    almost.lease_expires_at = NOW + 1;
    let harness = Harness::new(vec![almost]);
    assert_eq!(
        harness.decide_as(&delegation(), &publish()).label(),
        "accepted"
    );
}

#[test]
fn a_row_that_names_another_agent_or_grantor_is_a_mismatch() {
    // `_enforce_commission`: `actor != claim.actor or granted_by != claim.on_behalf_of`.
    let harness = Harness::new(vec![row()]);
    let actor = Delegation::claim(claim_with_actor("agent-b"), support::SIG_ACTOR_B);
    assert_eq!(
        harness.decide_as(&actor, &publish()).refusal(),
        Some(&Refusal::Mismatch { term: Term::Actor })
    );
    assert_eq!(actor_claim_bytes(), support::SIGNED_ACTOR_B);

    let grantor = Delegation::claim(claim_with_grantor("person-q"), SIG_GRANTOR_Q);
    assert_eq!(grantor_claim_bytes(), SIGNED_GRANTOR_Q);
    assert_eq!(
        harness.decide_as(&grantor, &publish()).refusal(),
        Some(&Refusal::Mismatch {
            term: Term::Grantor
        })
    );
}

#[test]
fn the_agent_actually_acting_must_be_the_rows_agent() {
    // gotcha 3, deviation: the reference compared the row's agent with the claim's agent and never
    // with the principal's own act.sub, so a delegated caller whose agent differed was not refused.
    let harness = Harness::new(vec![row()]);
    let wrong_agent = Caller::agent("person-p", "agent-b");
    let decision = harness.decide(&delegation(), &wrong_agent, &publish());
    assert_eq!(
        decision.refusal(),
        Some(&Refusal::Mismatch { term: Term::Actor })
    );

    // A caller with no agent identity cannot hold a commission at all.
    let person = Caller::person("person-p");
    assert_eq!(
        harness.decide(&delegation(), &person, &publish()).refusal(),
        Some(&Refusal::Mismatch { term: Term::Actor })
    );

    // The identified agent is accepted.
    assert!(harness.decide_as(&delegation(), &publish()).is_accepted());
}

#[test]
fn a_commission_granted_by_somebody_else_is_not_yours() {
    let harness = Harness::new(vec![row()]);
    let other_person = Caller::agent("person-q", "agent-a");
    let decision = harness.decide(&delegation(), &other_person, &publish());
    assert_eq!(decision.refusal(), Some(&Refusal::NotYours));
    assert_code(&decision, "not_yours");
}

#[test]
fn an_act_the_row_does_not_list_is_refused() {
    let harness = Harness::new(vec![row()]);
    let delete = CommissionRequest::new("delete_card", NOW);
    let decision = harness.decide_as(&delegation(), &delete);
    assert_eq!(
        decision.refusal(),
        Some(&Refusal::DoesNotCover {
            action: "delete_card".to_owned()
        })
    );
    assert_code(&decision, "does_not_cover");
}

#[test]
fn an_empty_act_list_grants_nothing() {
    // gotcha 2, deviation: the reference read an empty list as every act.
    let mut empty = row();
    empty.actions = Vec::new();
    let harness = Harness::new(vec![empty]);
    assert_code(
        &harness.decide_as(&delegation(), &publish()),
        "does_not_cover",
    );

    // A row that means every act says so with the wildcard.
    let mut wildcard = row();
    wildcard.actions = vec![delegated_commission::ALL_ACTS.to_owned()];
    let harness = Harness::new(vec![wildcard]);
    let delete = CommissionRequest::new("delete_card", NOW);
    assert!(harness.decide_as(&delegation(), &delete).is_accepted());
}

#[test]
fn a_daily_cap_is_an_integer_per_act_counted_per_commission() {
    let mut capped = row();
    capped.daily_caps.insert("write_review".to_owned(), 2);
    let mut harness = Harness::new(vec![capped]);
    let review = CommissionRequest::new("write_review", NOW);

    harness.usage = Counter::answering(1);
    let decision = harness.decide_as(&delegation(), &review);
    assert_eq!(
        decision.accepted().and_then(|accepted| accepted.cap),
        Some(2)
    );

    harness.usage = Counter::answering(2);
    assert_eq!(
        harness.decide_as(&delegation(), &review).refusal(),
        Some(&Refusal::DailyCap {
            action: "write_review".to_owned(),
            cap: 2,
            used: 2,
        })
    );
    // The count is asked for this commission, not for the person.
    assert_eq!(
        harness.usage.asked_with.borrow().as_slice(),
        [("c-001".to_owned(), "write_review".to_owned())]
    );

    // A cap of zero admits nothing, and the comparison does not have to special-case it.
    let mut closed = row();
    closed.daily_caps.insert("write_review".to_owned(), 0);
    let harness = Harness::new(vec![closed]);
    assert_code(&harness.decide_as(&delegation(), &review), "daily_cap");
}

#[test]
fn an_act_without_a_cap_is_never_counted() {
    let harness = Harness::new(vec![row()]);
    assert!(harness.decide_as(&delegation(), &publish()).is_accepted());
    assert_eq!(harness.usage.asked.get(), 0);
}

#[test]
fn an_unavailable_usage_counter_refuses() {
    let mut capped = row();
    capped.daily_caps.insert("write_review".to_owned(), 5);
    let mut harness = Harness::new(vec![capped]);
    harness.usage = Counter::unavailable();
    let review = CommissionRequest::new("write_review", NOW);
    assert_code(
        &harness.decide_as(&delegation(), &review),
        "usage_unavailable",
    );
}

#[test]
fn an_unavailable_ledger_refuses() {
    let harness = Harness {
        ledger: Ledger::unavailable(),
        ..Harness::new(Vec::new())
    };
    assert_code(
        &harness.decide_as(&delegation(), &publish()),
        "ledger_unavailable",
    );
}

#[test]
fn a_scope_that_does_not_reach_the_object_refuses() {
    let mut scoped = row();
    scoped.scope = Scope::from_parts(["films"], ItemScope::Nothing, Vec::<String>::new());
    let harness = Harness::new(vec![scoped]);
    let outside = publish().on(ObjectRef::empty().in_collection("other"));
    assert_code(
        &harness.decide_as(&delegation(), &outside),
        "scope_does_not_cover",
    );
    let inside = publish().on(ObjectRef::empty().in_collection("films").at_item(7));
    assert!(harness.decide_as(&delegation(), &inside).is_accepted());
}

#[test]
fn a_group_scope_needs_the_persons_membership() {
    let mut scoped = row();
    scoped.scope = Scope::from_parts(Vec::<String>::new(), ItemScope::Nothing, ["red"]);
    let object = ObjectRef::empty().in_group("red");

    let mut harness = Harness::new(vec![scoped.clone()]);
    harness.membership = Membership::holding(["/groups/factions/red"]);
    assert!(
        harness
            .decide_as(&delegation(), &publish().on(object))
            .is_accepted()
    );

    let mut harness = Harness::new(vec![scoped.clone()]);
    harness.membership = Membership::holding(["/groups/factions/blue"]);
    assert_code(
        &harness.decide_as(&delegation(), &publish().on(object)),
        "scope_does_not_cover",
    );

    let mut harness = Harness::new(vec![scoped]);
    harness.membership = Membership::unavailable();
    assert_code(
        &harness.decide_as(&delegation(), &publish().on(object)),
        "membership_unavailable",
    );
}

#[test]
fn a_collection_match_settles_the_scope_without_membership() {
    // A group term next to a collection term must not make membership a precondition for an object
    // the collection already covers.
    let mut scoped = row();
    scoped.scope = Scope::from_parts(["films"], ItemScope::Nothing, ["red"]);
    let mut harness = Harness::new(vec![scoped]);
    harness.membership = Membership::unavailable();
    let object = ObjectRef::empty().in_collection("films").in_group("red");
    assert!(
        harness
            .decide_as(&delegation(), &publish().on(object))
            .is_accepted()
    );
    assert_eq!(harness.membership.asked.get(), 0);
}

#[test]
fn membership_is_not_asked_for_when_the_scope_cannot_need_it() {
    let mut harness = Harness::new(vec![row()]);
    harness.membership = Membership::unavailable();
    let object = ObjectRef::empty().in_group("red");
    assert!(
        harness
            .decide_as(&delegation(), &publish().on(object))
            .is_accepted()
    );
    assert_eq!(harness.membership.asked.get(), 0);
}

#[test]
fn the_acceptance_carries_the_rows_terms() {
    let harness = Harness::new(vec![row()]);
    let accepted = harness
        .decide_as(&delegation(), &publish())
        .accepted()
        .cloned()
        .expect("accepted");
    assert_eq!(accepted.uid, "c-001");
    assert_eq!(accepted.actor, "agent-a");
    assert_eq!(accepted.granted_by, "person-p");
    assert_eq!(accepted.action, "publish_card");
    assert_eq!(accepted.lease_expires_at, 2_000);
    assert_eq!(accepted.cap, None);
}

#[test]
fn the_row_decides_terms_the_claim_disagrees_with() {
    // A claim that lists fewer acts than the row does not narrow the row.
    let publish_only = Delegation::claim(
        Claim::new("c-001", "agent-a", "person-p").with_actions(["publish_card"]),
        SIG_PUBLISH_ONLY,
    );
    assert_eq!(publish_only_claim_bytes(), support::SIGNED_PUBLISH_ONLY);
    let harness = Harness::new(vec![row()]);
    let review = CommissionRequest::new("write_review", NOW);
    assert!(harness.decide_as(&publish_only, &review).is_accepted());

    // A claim that lists an act the row does not grant does not widen it.
    let delete_claim = Delegation::claim(
        Claim::new("c-001", "agent-a", "person-p").with_actions(["delete_card"]),
        SIG_DELETE_CARD,
    );
    assert_eq!(delete_claim_bytes(), SIGNED_DELETE_CARD);
    let delete = CommissionRequest::new("delete_card", NOW);
    assert_code(&harness.decide_as(&delete_claim, &delete), "does_not_cover");
}

#[test]
fn an_earlier_refusal_always_wins() {
    // Unsigned beats unknown: the signature is checked before the row is loaded.
    let mut harness = Harness::new(Vec::new());
    assert_code(
        &harness.decide_as(&Delegation::claim(claim(), SIG_3), &publish()),
        "unsigned",
    );

    // Revoked beats expired.
    let mut revoked = row();
    revoked.revoked_at = Some(NOW);
    revoked.lease_expires_at = NOW;
    harness = Harness::new(vec![revoked]);
    assert_code(&harness.decide_as(&delegation(), &publish()), "revoked");

    // Expired beats mismatch.
    let mut expired = row();
    expired.lease_expires_at = NOW;
    harness = Harness::new(vec![expired]);
    let actor = Delegation::claim(claim_with_actor("agent-b"), support::SIG_ACTOR_B);
    assert_code(&harness.decide_as(&actor, &publish()), "expired");

    // Mismatch beats not-yours.
    harness = Harness::new(vec![row()]);
    let other_person = Caller::agent("person-q", "agent-a");
    assert_code(
        &harness.decide(&actor, &other_person, &publish()),
        "mismatch",
    );

    // Does-not-cover beats the daily cap.
    let mut capped = row();
    capped.actions = vec!["publish_card".to_owned()];
    capped.daily_caps.insert("write_review".to_owned(), 0);
    harness = Harness::new(vec![capped]);
    let review = CommissionRequest::new("write_review", NOW);
    assert_code(&harness.decide_as(&delegation(), &review), "does_not_cover");

    // The daily cap beats the scope.
    let mut capped = row();
    capped.daily_caps.insert("write_review".to_owned(), 0);
    capped.scope = Scope::nothing();
    harness = Harness::new(vec![capped]);
    let review = review.on(ObjectRef::empty().in_collection("uncovered"));
    assert_code(&harness.decide_as(&delegation(), &review), "daily_cap");
}

/// The claim with a different agent, as the vector was built.
fn claim_with_actor(actor: &str) -> Claim {
    Claim::new("c-001", actor, "person-p").with_actions(["publish_card", "write_review"])
}

/// The claim with a different grantor, as the vector was built.
fn claim_with_grantor(grantor: &str) -> Claim {
    Claim::new("c-001", "agent-a", grantor).with_actions(["publish_card", "write_review"])
}

/// The bytes the actor-mismatch claim signs, for the vector check.
fn actor_claim_bytes() -> String {
    claim_with_actor("agent-b").signed_bytes()
}

/// The bytes the grantor-mismatch claim signs.
fn grantor_claim_bytes() -> String {
    claim_with_grantor("person-q").signed_bytes()
}

/// The bytes the publish-only claim signs.
fn publish_only_claim_bytes() -> String {
    Claim::new("c-001", "agent-a", "person-p")
        .with_actions(["publish_card"])
        .signed_bytes()
}

/// The bytes the delete-card claim signs.
fn delete_claim_bytes() -> String {
    Claim::new("c-001", "agent-a", "person-p")
        .with_actions(["delete_card"])
        .signed_bytes()
}
