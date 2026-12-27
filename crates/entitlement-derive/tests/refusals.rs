//! The refusals, and the findings that stand in for the reference's silence.
//!
//! Each test here names the reference behaviour it replaces and the line it read that behaviour from
//! (`derive_entitlements.py`), because a ported test that passes is not evidence unless it is the
//! source's test, and a behaviour that changed is only allowed where it is named.

mod support;

use entitlement_derive::{
    Coverage, Finding, GrantGrammar, LaneEntry, LaneVocabulary, Policy, Record, Refusal, Registry,
    derive, plan, plan_records,
};
use support::{ROLE, grant, lanes};

/// The codes a plan's findings carry, in the order the plan reports them.
fn codes(plan: &entitlement_derive::Plan) -> Vec<&'static str> {
    plan.findings().iter().map(Finding::code).collect()
}

// Deviation 1. `plan` lines 170-176 bind a fresh empty dictionary when a lane entry has no contract,
// write the new allowlist into it, and report the change - while the entry the caller holds still has
// no contract, so the update is lost. Measured on the reference: one lane `{}` that the vocabulary
// names, with one wildcard participant, reports two changes (that lane `[] -> [a]` and a second lane
// auto-inserted from the built-in template) and the named lane is still `{}` afterwards. This crate
// refuses the entry, so a plan can never report a write the store would not hold.
#[test]
fn a_lane_entry_without_a_contract_is_refused_rather_than_reported_as_written() {
    let half_written = LaneEntry::without_contract("lane-a").expect("a lane name");
    assert!(
        half_written.contract().is_none(),
        "the entry models the read"
    );

    let refused = Registry::new([half_written]).expect_err("a lane with no contract is refused");
    assert_eq!(refused.code(), "lane_without_contract");
    assert_eq!(
        refused.to_string(),
        "the lane \"lane-a\" has no contract, so it has nowhere to hold an allowlist"
    );
}

// Deviation 2. `plan` line 166 stores `derived[name]` as it walks the records, so the last record for
// a name wins and the earlier one disappears: reordering the input changes who may use what. Here the
// records are merged, the conflict is reported, and the order they arrive in cannot change the answer.
#[test]
fn two_records_for_one_participant_merge_the_same_way_whatever_the_order() {
    let policy = support::policy();
    let narrow = Record::new("p:alice").with_grants([grant(":model:alias-x")]);
    let wide = Record::new("p:alice").with_grants([grant("/*")]);

    let forwards =
        derive(&[narrow.clone(), wide.clone()], &policy, Coverage::Complete).expect("a derivation");
    let backwards = derive(&[wide, narrow], &policy, Coverage::Complete).expect("a derivation");
    assert_eq!(forwards, backwards, "the answer is a property of the set");

    let held = forwards.entitlements().first().expect("one entitlement");
    assert_eq!(held.participant(), "alice");
    assert_eq!(
        held.lanes(),
        lanes(&support::WORKER),
        "the intersection of a model scope and a wildcard grant is the model scope"
    );
    assert_eq!(held.basis().to_string(), "grant gateway/model:alias-x");
    assert_eq!(
        forwards.findings(),
        [Finding::DuplicateParticipant {
            participant: "alice".to_owned(),
            records: 2,
        }]
    );
}

// Deviation 3. `plan` lines 160-161 skip a record with no name before the gap report is reached, so a
// nameless record holding a wildcard grant vanishes with no gap and no warning. It is reported here,
// and still not a gap: a gap is a named participant waiting for review.
#[test]
fn an_unidentifiable_record_is_reported_and_never_becomes_a_gap() {
    let policy = support::policy();
    let records = vec![
        Record::anonymous().with_grants([grant("/*")]),
        Record::new("p:carol").with_runtime("runtime-a"),
    ];
    let derivation = derive(&records, &policy, Coverage::Complete).expect("a derivation");
    assert!(derivation.gaps().len() == 1, "only carol is a gap");
    assert_eq!(
        derivation.gaps().first().map(|gap| gap.participant()),
        Some("carol")
    );
    assert_eq!(
        derivation.findings(),
        [Finding::UnidentifiableRecord {
            grants: 1,
            consumes_inference: false,
        }]
    );
}

// Deviation 5. `lanes_for` line 115 returns the profile list as it stands, so a profile naming a lane
// the vocabulary does not hold is accepted, grants nothing, and under prune empties every other
// allowlist on its way past. The lane is refused by name instead, and the plan is not produced.
#[test]
fn an_explicit_profile_naming_an_unknown_lane_is_refused() {
    let policy = support::policy();
    let record = Record::new("p:alice").with_profiles(["lane-zz"]);
    let refused =
        derive(&[record], &policy, Coverage::Complete).expect_err("an unknown lane is not a lane");
    assert_eq!(refused.code(), "unknown_lane");
    assert_eq!(
        refused.to_string(),
        "the lane \"lane-zz\" is not one the policy vocabulary declares"
    );
}

// Deviation 5, the shape the reference's type coercion leaves. A bare string where a list belongs is
// iterated as characters (`"words"` becomes `w`, `o`, `r`, `d`, `s` and grants those five lanes,
// line 111). A list of one-character names is expressible here, and so that is what this test can
// hand over: every character is refused as a lane the vocabulary does not hold.
#[test]
fn a_profile_list_of_single_characters_cannot_become_lanes() {
    let policy = support::policy();
    let characters: Vec<String> = "words".chars().map(String::from).collect();
    let record = Record::new("p:alice").with_profiles(characters);
    let refused =
        derive(&[record], &policy, Coverage::Complete).expect_err("no single character is a lane");
    assert_eq!(refused.code(), "unknown_lane");
}

// Deviation 6. `lanes_for` line 111 coerces roles with `str(...)`, so a bare string is iterated as
// characters and matches no role; the runtime at line 141 is stringified, so a list becomes text that
// can match a marker. The record is typed here, and what the types cannot exclude - an empty name in
// a list, an empty runtime - is refused by field.
#[test]
fn an_empty_role_or_runtime_is_refused_by_field() {
    let policy = support::policy();
    let no_role = Record::new("p:alice").with_roles([""]);
    let refused = derive(&[no_role], &policy, Coverage::Complete).expect_err("an empty role");
    assert_eq!(refused.code(), "empty_field");
    assert_eq!(
        refused.to_string(),
        "the required field \"role\" is empty or whitespace only"
    );

    let no_runtime = Record::new("p:alice").with_runtime("");
    let refused = derive(&[no_runtime], &policy, Coverage::Complete).expect_err("an empty runtime");
    assert_eq!(refused.code(), "empty_field");
    assert!(refused.to_string().contains("runtime"));
}

// Deviation 7. `load_crew` lines 93-98 print a warning and skip a record it cannot read, so under
// `--prune` that participant loses access as though it had been retired. The record set's coverage is
// the caller's declaration here: a prune over a partial set is refused, and a union is answered
// because a union can only add.
#[test]
fn a_prune_over_an_incomplete_record_set_is_refused_and_a_union_is_answered() {
    let policy = support::policy();
    let registry = support::registry();
    let records = support::records();
    let derivation = derive(&records, &policy, Coverage::Partial).expect("a derivation");

    let refused = plan(&registry, &derivation, true).expect_err("a prune needs the whole set");
    assert_eq!(refused.code(), "incomplete_records");

    let unioned =
        plan(&registry, &derivation, false).expect("a union over a partial set is answered");
    assert_eq!(unioned.changes().count(), 4);
}

// Deviation 8. `plan` lines 172-176 compare the new allowlist to the stored one as sets and then write
// the sorted set back: `[a, a]` with nothing derived records no change at all while the store is
// rewritten to `[a]`. Here the repeat is reported and the rewrite is visible in the lane's plan.
#[test]
fn a_stored_allowlist_that_repeats_a_name_is_reported_and_written_once() {
    let policy = support::policy();
    let registry =
        Registry::new([LaneEntry::new("lane-a", ["alice", "alice"]).expect("a lane name")])
            .expect("a registry");
    let planned = plan_records(&registry, &[], &policy, Coverage::Complete, false).expect("a plan");

    assert!(planned.changes().count() == 0, "nothing was added");
    assert_eq!(codes(&planned), ["duplicate_allowlist_entry"]);
    let held = planned.lanes().first().expect("one lane");
    assert_eq!(held.before(), lanes(&["alice"]), "canonically ordered");
    assert_eq!(held.after(), lanes(&["alice"]));
}

// Deviation 9. `plan` lines 146-150 insert two lanes into the registry when they are absent, from
// templates that name a model, a host and a pool. No lane is created here: a lane a participant needs
// and the registry does not carry is a finding, and the registry keeps exactly the lanes it had.
#[test]
fn a_needed_lane_the_registry_lacks_is_a_finding_and_is_not_created() {
    let policy = support::policy();
    let registry =
        Registry::new([LaneEntry::new("lane-a", Vec::<&str>::new()).expect("a lane name")])
            .expect("a registry");
    let records = vec![Record::new("p:alice").with_grants([grant("/*")])];
    let planned =
        plan_records(&registry, &records, &policy, Coverage::Complete, false).expect("a plan");

    assert!(
        codes(&planned)
            .iter()
            .all(|code| *code == "lane_not_in_registry"),
        "every finding is a lane the registry lacks: {:?}",
        codes(&planned)
    );
    assert_eq!(
        planned.findings().len(),
        7,
        "eight lanes less the one carried"
    );
    let returned = planned.updated_registry().expect("a registry");
    assert_eq!(returned.names(), ["lane-a"], "no lane was inserted");
}

// A vocabulary that names one lane twice would make "holds" and the wildcard list disagree, so it is
// refused rather than deduplicated behind the caller's back.
#[test]
fn a_vocabulary_that_lists_a_lane_twice_is_refused() {
    let refused = LaneVocabulary::new(
        lanes(&["lane-a", "lane-a"]),
        lanes(&support::WILDCARD),
        support::REVIEWER_LANE.to_owned(),
        support::LOCAL_LANE.to_owned(),
        support::PRIMARY_LANE.to_owned(),
    )
    .expect_err("a repeated lane is refused");
    assert_eq!(refused.code(), "duplicate_lane");
    assert_eq!(
        refused.to_string(),
        "the lane \"lane-a\" is named twice in one list"
    );
}

// A local lane the vocabulary does not hold would be an entitlement no rule could store.
#[test]
fn a_local_lane_the_vocabulary_does_not_hold_is_refused() {
    let refused = LaneVocabulary::new(
        lanes(&support::WORKER),
        lanes(&support::WILDCARD),
        support::REVIEWER_LANE.to_owned(),
        "lane-zz".to_owned(),
        support::PRIMARY_LANE.to_owned(),
    )
    .expect_err("an unknown local lane is refused");
    assert_eq!(refused.code(), "unknown_lane");
}

// An empty name in a policy field is the one malformation the types do not exclude.
#[test]
fn an_empty_policy_field_is_refused_by_name() {
    let empty_lane = LaneVocabulary::new(
        lanes(&[""]),
        lanes(&support::WILDCARD),
        support::REVIEWER_LANE.to_owned(),
        support::LOCAL_LANE.to_owned(),
        support::PRIMARY_LANE.to_owned(),
    )
    .expect_err("an empty lane name is refused");
    assert_eq!(empty_lane.code(), "empty_field");

    let empty_gateway = GrantGrammar::new(support::HEAD, "").expect_err("an empty gateway");
    assert_eq!(empty_gateway.code(), "empty_field");

    let vocabulary = || {
        LaneVocabulary::new(
            lanes(&support::WORKER),
            lanes(&support::WILDCARD),
            support::REVIEWER_LANE.to_owned(),
            support::LOCAL_LANE.to_owned(),
            support::PRIMARY_LANE.to_owned(),
        )
        .expect("the test vocabulary is valid")
    };
    let grammar = || GrantGrammar::new(support::HEAD, "gateway").expect("the test grammar");
    let no_role = Policy::new(vocabulary(), "", grammar()).expect_err("an empty role");
    assert_eq!(no_role.code(), "empty_field");

    let no_marker = Policy::new(vocabulary(), ROLE, grammar())
        .expect("a policy")
        .with_runtime_markers([""])
        .expect_err("an empty marker matches every runtime");
    assert_eq!(no_marker.code(), "empty_field");

    let no_prefix = Policy::new(vocabulary(), ROLE, grammar())
        .expect("a policy")
        .with_local_alias_prefix("")
        .expect_err("an empty prefix makes every alias local");
    assert_eq!(no_prefix.code(), "empty_field");

    let no_alias = Policy::new(vocabulary(), ROLE, grammar())
        .expect("a policy")
        .with_reviewer_alias("")
        .expect_err("an empty alias makes every alias primary");
    assert_eq!(no_alias.code(), "empty_field");
}

// A registry that names one lane twice is an ambiguity, and resolving it by position would make the
// plan a function of the order the store was read in.
#[test]
fn a_registry_that_names_one_lane_twice_is_refused() {
    let refused = Registry::new([
        LaneEntry::new("lane-a", ["alice"]).expect("a lane name"),
        LaneEntry::new("lane-a", ["bob"]).expect("a lane name"),
    ])
    .expect_err("a lane named twice is refused");
    assert_eq!(refused.code(), "duplicate_lane");
}

// A refusal is never a partial answer: the code is stable, it is not the same code as a neighbour's,
// and every refusal this crate declares has one.
#[test]
fn every_refusal_carries_a_distinct_stable_code() {
    let refusals = [
        Refusal::EmptyField {
            field: "lane".to_owned(),
        },
        Refusal::DuplicateLane {
            lane: "lane-a".to_owned(),
        },
        Refusal::LaneWithoutContract {
            lane: "lane-a".to_owned(),
        },
        Refusal::UnknownLane {
            lane: "lane-zz".to_owned(),
        },
        Refusal::IncompleteRecords,
    ];
    let mut seen: Vec<&str> = refusals.iter().map(Refusal::code).collect();
    let declared = seen.len();
    seen.sort_unstable();
    seen.dedup();
    assert_eq!(seen.len(), declared, "codes are distinct");
    assert_eq!(
        refusals.iter().map(Refusal::code).collect::<Vec<&str>>(),
        [
            "empty_field",
            "duplicate_lane",
            "lane_without_contract",
            "unknown_lane",
            "incomplete_records"
        ]
    );
}
