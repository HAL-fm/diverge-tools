//! A subject with more than one current claim is a fork, and a fork is named rather than resolved.
//!
//! Two claims that both supersede the same predecessor are both current, and nothing in the record
//! chooses between them. Every test here checks that the answer names both: the report lists them, the
//! resolution is `.Forked`, and no identifier order, instant order or "first one wins" rule is applied.

use claim_lineage::{Claim, Claims, MemoryStore, Resolution, Revocation};

fn claim(id: &str, subject: &str, statement: &str) -> Claim {
    Claim::new(id, subject, statement, "2026-12-26T10:00:00Z").expect("a claim")
}

fn successor(predecessor: &str, id: &str, subject: &str, statement: &str) -> Claim {
    Claim::superseding(predecessor, id, subject, statement, "2026-12-26T11:00:00Z")
        .expect("a successor")
}

fn revocation(claim: &str) -> Revocation {
    Revocation::new(claim, "contradicted", "2026-12-26T12:00:00Z").expect("a revocation")
}

fn ids(values: &[String]) -> Vec<&str> {
    values.iter().map(String::as_str).collect()
}

#[test]
fn two_successors_of_one_predecessor_are_reported_as_a_fork() {
    let claims = Claims::new(MemoryStore::new());
    claims.record(claim("c1", "s-1", "first")).expect("held");
    claims
        .record(successor("c1", "c2", "s-1", "second"))
        .expect("held");
    claims
        .record(successor("c1", "c3", "s-1", "third"))
        .expect("held");

    let report = claims.report("s-1").expect("a report");
    assert!(report.is_forked());
    assert_eq!(ids(report.current()), ["c2", "c3"]);
    assert_eq!(report.forks().len(), 1);
    let fork = &report.forks()[0];
    assert_eq!(fork.predecessor(), Some("c1"));
    assert_eq!(ids(fork.claims()), ["c2", "c3"]);
    assert_eq!(fork.len(), 2);
    assert!(!fork.is_empty());
    assert!(
        report
            .to_string()
            .contains("fork: c2, c3 are all current and all supersede c1"),
        "{report}"
    );
}

#[test]
fn a_fork_is_not_resolved_to_the_first_the_newest_or_the_highest_identifier() {
    let claims = Claims::new(MemoryStore::new());
    claims.record(claim("c1", "s-1", "first")).expect("held");
    claims
        .record(successor("c1", "c2", "s-1", "second"))
        .expect("held");
    // The later instant and the higher identifier both point at c3, and neither is allowed to win.
    let later = Claim::superseding("c1", "c3", "s-1", "third", "2026-12-26T23:00:00Z")
        .expect("a successor");
    claims.record(later).expect("held");

    let resolution = claims.resolve("s-1").expect("a resolution");
    assert!(
        matches!(resolution, Resolution::Forked(_)),
        "a fork must be reported as a fork, not resolved: {resolution:?}"
    );
    let report = claims.report("s-1").expect("a report");
    assert_eq!(
        ids(report.current()),
        ["c2", "c3"],
        "both current claims are named, not one of them"
    );
    // Neither claim is superseded: a fork is not a link between the two of them.
    assert!(!claims.standing("c2").expect("held").superseded());
    assert!(!claims.standing("c3").expect("held").superseded());
}

#[test]
fn two_first_claims_about_one_subject_are_a_fork_with_no_predecessor() {
    let claims = Claims::new(MemoryStore::new());
    claims.record(claim("c1", "s-1", "first")).expect("held");
    claims
        .record(claim("c2", "s-1", "another first"))
        .expect("held");

    let report = claims.report("s-1").expect("a report");
    assert!(report.is_forked());
    assert_eq!(report.forks().len(), 1);
    let fork = &report.forks()[0];
    assert_eq!(fork.predecessor(), None);
    assert_eq!(ids(fork.claims()), ["c1", "c2"]);
    assert!(
        report.to_string().contains("none supersedes another"),
        "{report}"
    );
    assert!(matches!(
        claims.resolve("s-1").expect("a resolution"),
        Resolution::Forked(_)
    ));
}

#[test]
fn a_fork_disappears_when_one_branch_is_withdrawn() {
    let claims = Claims::new(MemoryStore::new());
    claims.record(claim("c1", "s-1", "first")).expect("held");
    claims
        .record(successor("c1", "c2", "s-1", "second"))
        .expect("held");
    claims
        .record(successor("c1", "c3", "s-1", "third"))
        .expect("held");
    claims
        .revoke(revocation("c3"))
        .expect("the branch is withdrawn");

    let report = claims.report("s-1").expect("a report");
    assert!(!report.is_forked());
    assert_eq!(ids(report.current()), ["c2"]);
    let resolution = claims.resolve("s-1").expect("a resolution");
    assert!(
        matches!(&resolution, Resolution::Current(claim) if claim.id() == "c2"),
        "{resolution:?}"
    );
    // The withdrawn branch is still a record, and still supersedes nothing else.
    assert!(claims.standing("c3").expect("held").revoked());
}

#[test]
fn a_fork_is_grouped_by_the_predecessor_its_members_share() {
    // c2, c3 and c4 all supersede c1, so they are one fork. Then c5 supersedes c2: c2 leaves the fork
    // and c5 joins the current set with a predecessor of its own, so exactly one group is still a
    // fork.
    let claims = Claims::new(MemoryStore::new());
    claims.record(claim("c1", "s-1", "first")).expect("held");
    for id in ["c2", "c3", "c4"] {
        claims.record(successor("c1", id, "s-1", id)).expect("held");
    }
    claims
        .record(successor("c2", "c5", "s-1", "fifth"))
        .expect("held");

    let report = claims.report("s-1").expect("a report");
    assert_eq!(ids(report.current()), ["c3", "c4", "c5"]);
    assert_eq!(report.forks().len(), 1);
    assert_eq!(ids(report.forks()[0].claims()), ["c3", "c4"]);
    assert_eq!(report.forks()[0].predecessor(), Some("c1"));
    assert!(claims.standing("c2").expect("held").superseded());
}

#[test]
fn a_single_current_claim_is_not_a_fork() {
    let claims = Claims::new(MemoryStore::new());
    claims.record(claim("c1", "s-1", "first")).expect("held");
    claims
        .record(successor("c1", "c2", "s-1", "second"))
        .expect("held");

    let report = claims.report("s-1").expect("a report");
    assert!(!report.is_forked());
    assert!(report.forks().is_empty());
    assert_eq!(ids(report.current()), ["c2"]);
    assert_eq!(report.to_string(), "subject s-1: c2 is the current claim");
}

#[test]
fn a_fork_on_one_subject_says_nothing_about_another() {
    let claims = Claims::new(MemoryStore::new());
    claims.record(claim("c1", "s-1", "first")).expect("held");
    claims
        .record(successor("c1", "c2", "s-1", "second"))
        .expect("held");
    claims
        .record(successor("c1", "c3", "s-1", "third"))
        .expect("held");
    claims.record(claim("d1", "s-2", "other")).expect("held");

    assert!(claims.report("s-1").expect("a report").is_forked());
    let other = claims.report("s-2").expect("a report");
    assert!(!other.is_forked());
    assert_eq!(ids(other.current()), ["d1"]);
    assert_eq!(other.subject(), "s-2");
    assert!(matches!(
        claims.resolve("s-2").expect("a resolution"),
        Resolution::Current(_)
    ));
}

/// The rendered report names every current claim when two of them share a predecessor.
#[test]
fn a_sibling_fork_names_every_current_claim_in_the_display() {
    let claims = Claims::new(MemoryStore::new());
    claims.record(claim("c1", "s-1", "first")).expect("held");
    claims
        .record(successor("c1", "c2", "s-1", "second"))
        .expect("held");
    claims
        .record(successor("c1", "c3", "s-1", "third"))
        .expect("held");

    let rendered = claims.report("s-1").expect("a report").to_string();
    assert!(rendered.contains("c2"), "{rendered}");
    assert!(rendered.contains("c3"), "{rendered}");
}

/// Two chains that share no predecessor still leave two claims current, and both are named.
///
/// This is the case a fork list cannot cover: the current claims name different predecessors, so there
/// is no fork to list them in, and a report that printed only the first current claim named one of the
/// two while reading as though the subject had a single current claim.
#[test]
fn two_independent_chains_name_every_current_claim_in_the_display() {
    let claims = Claims::new(MemoryStore::new());
    claims.record(claim("c1", "s-1", "first")).expect("held");
    claims
        .record(successor("c1", "c2", "s-1", "second"))
        .expect("held");
    claims.record(claim("c3", "s-1", "third")).expect("held");
    claims
        .record(successor("c3", "c4", "s-1", "fourth"))
        .expect("held");

    let report = claims.report("s-1").expect("a report");
    assert_eq!(ids(report.current()), ["c2", "c4"]);
    assert!(
        !report.is_forked(),
        "two chains with different predecessors are not a sibling fork"
    );
    let rendered = report.to_string();
    assert!(rendered.contains("c2"), "{rendered}");
    assert!(rendered.contains("c4"), "{rendered}");
}

/// A fork and an unrelated current claim are both named, not one at the expense of the other.
#[test]
fn a_fork_and_an_independent_claim_are_both_named_in_the_display() {
    let claims = Claims::new(MemoryStore::new());
    claims.record(claim("c1", "s-1", "first")).expect("held");
    claims
        .record(successor("c1", "c2", "s-1", "second"))
        .expect("held");
    claims
        .record(successor("c1", "c3", "s-1", "third"))
        .expect("held");
    claims.record(claim("c4", "s-1", "fourth")).expect("held");
    claims
        .record(successor("c4", "c5", "s-1", "fifth"))
        .expect("held");

    let report = claims.report("s-1").expect("a report");
    assert_eq!(ids(report.current()), ["c2", "c3", "c5"]);
    assert!(report.is_forked());
    let rendered = report.to_string();
    for id in ["c2", "c3", "c5"] {
        assert!(
            rendered.contains(id),
            "{id} is current and missing from {rendered}"
        );
    }
}
