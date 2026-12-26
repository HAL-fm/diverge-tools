//! Supersession and revocation are two facts, and the record is append-only.
//!
//! Every assertion here is about the shape of the types rather than about a flag: `superseded` is set
//! by a link some other claim carries, `revoked` is set by a record of its own, and the four
//! combinations are built by four different sequences of appends. A type with one `valid` flag could
//! not pass the first four tests in this file.

use claim_lineage::{Claim, Claims, MemoryStore, Resolution, Revocation};

fn claim(id: &str, subject: &str, statement: &str) -> Claim {
    Claim::new(id, subject, statement, "2026-12-26T10:00:00Z").expect("a claim")
}

fn successor(predecessor: &str, id: &str, subject: &str, statement: &str) -> Claim {
    Claim::superseding(predecessor, id, subject, statement, "2026-12-26T11:00:00Z")
        .expect("a successor")
}

fn revocation(claim: &str, reason: &str) -> Revocation {
    Revocation::new(claim, reason, "2026-12-26T12:00:00Z").expect("a revocation")
}

#[test]
fn a_superseded_claim_is_never_rewritten_or_deleted() {
    let claims = Claims::new(MemoryStore::new());
    claims
        .record(claim("c1", "s-1", "the gate is open"))
        .expect("the first claim is recorded");
    let before = claims.recorded("c1").expect("held");

    claims
        .record(successor("c1", "c2", "s-1", "the gate is closed"))
        .expect("the successor is recorded");

    // The superseded claim resolves, and it resolves to the bytes it was written with.
    let after = claims
        .recorded("c1")
        .expect("a superseded claim still resolves");
    assert_eq!(before, after);
    assert_eq!(after.statement(), "the gate is open");
    assert_eq!(after.recorded_at(), "2026-12-26T10:00:00Z");
    // The store grew by one and lost nothing: there is no method that removes a claim.
    let lineage = claims.store().snapshot();
    assert_eq!(lineage.claim_count(), 2);
    assert!(lineage.claim("c1").is_some());
    assert!(lineage.claim("c2").is_some());
}

#[test]
fn supersession_does_not_revoke() {
    let claims = Claims::new(MemoryStore::new());
    claims
        .record(claim("c1", "s-1", "the gate is open"))
        .expect("held");
    claims
        .record(successor("c1", "c2", "s-1", "the gate is closed"))
        .expect("the successor is recorded");

    let status = claims.standing("c1").expect("held");
    assert!(status.superseded(), "a newer claim names it");
    assert!(!status.revoked(), "nothing withdrew it");
    assert!(!status.current(), "it does not speak now");
    assert!(
        status.valid_history(),
        "it was true when it was made, and supersession does not say it was not"
    );
    assert_eq!(status.code(), "superseded");
    assert_eq!(status.to_string(), "superseded");
    // And there is no revocation record to find: the fact comes from the link alone.
    let lineage = claims.store().snapshot();
    assert!(lineage.revocation("c1").is_none());
    assert_eq!(lineage.revocations().count(), 0);
}

#[test]
fn revocation_does_not_supersede() {
    let claims = Claims::new(MemoryStore::new());
    claims
        .record(claim("c1", "s-1", "the gate is open"))
        .expect("held");
    claims
        .revoke(revocation("c1", "contradicted"))
        .expect("the claim is withdrawn");

    let status = claims.standing("c1").expect("held");
    assert!(!status.superseded(), "no newer claim names it");
    assert!(status.revoked(), "a revocation names it");
    assert!(!status.current());
    assert!(!status.valid_history());
    assert_eq!(status.code(), "revoked");
    assert_eq!(status.to_string(), "revoked");

    // The claim itself is untouched: the withdrawal is a second record beside it.
    let written = claims.recorded("c1").expect("it still resolves");
    assert_eq!(written.statement(), "the gate is open");
    let lineage = claims.store().snapshot();
    let held = lineage
        .revocation("c1")
        .expect("the revocation is a record");
    assert_eq!(held.reason(), "contradicted");
    assert_eq!(held.revoked_at(), "2026-12-26T12:00:00Z");
    assert_eq!(
        held.to_string(),
        "revocation of claim c1 at 2026-12-26T12:00:00Z for contradicted"
    );
}

#[test]
fn a_claim_can_be_superseded_and_revoked() {
    let claims = Claims::new(MemoryStore::new());
    claims
        .record(claim("c1", "s-1", "the gate is open"))
        .expect("held");
    claims
        .record(successor("c1", "c2", "s-1", "the gate is closed"))
        .expect("the successor is recorded");
    claims
        .revoke(revocation("c1", "key_compromised"))
        .expect("a superseded claim can still be withdrawn");

    let status = claims.standing("c1").expect("held");
    assert!(status.superseded() && status.revoked());
    assert!(!status.current());
    assert!(!status.valid_history());
    assert_eq!(status.code(), "superseded_and_revoked");
    assert_eq!(status.to_string(), "superseded_and_revoked");

    // The successor is untouched by the withdrawal of its predecessor.
    let successor_status = claims.standing("c2").expect("held");
    assert!(successor_status.current());
    assert_eq!(
        claims.resolve("s-1").expect("a resolution"),
        Resolution::Current(claims.recorded("c2").expect("held"))
    );
}

#[test]
fn a_revoked_claim_can_be_superseded_afterwards() {
    // The order of the two records must not matter: neither operation is a state the other refuses on.
    let claims = Claims::new(MemoryStore::new());
    claims
        .record(claim("c1", "s-1", "the gate is open"))
        .expect("held");
    claims
        .revoke(revocation("c1", "withdrawn_by_author"))
        .expect("the claim is withdrawn");
    claims
        .record(successor("c1", "c2", "s-1", "the gate is closed"))
        .expect("a withdrawn claim can still be superseded");

    let status = claims.standing("c1").expect("held");
    assert!(status.superseded() && status.revoked());
    assert_eq!(status.code(), "superseded_and_revoked");
}

#[test]
fn the_current_claim_follows_the_links() {
    let claims = Claims::new(MemoryStore::new());
    claims.record(claim("c1", "s-1", "first")).expect("held");
    claims
        .record(successor("c1", "c2", "s-1", "second"))
        .expect("held");
    claims
        .record(successor("c2", "c3", "s-1", "third"))
        .expect("held");

    assert!(claims.standing("c1").expect("held").superseded());
    assert!(claims.standing("c2").expect("held").superseded());
    assert!(claims.standing("c3").expect("held").current());
    let resolution = claims.resolve("s-1").expect("a resolution");
    assert!(
        matches!(&resolution, Resolution::Current(claim) if claim.id() == "c3"),
        "{resolution:?}"
    );
}

#[test]
fn a_superseded_claim_still_resolves_as_a_historical_record() {
    let claims = Claims::new(MemoryStore::new());
    claims.record(claim("c1", "s-1", "first")).expect("held");
    claims
        .record(successor("c1", "c2", "s-1", "second"))
        .expect("held");
    claims
        .record(successor("c2", "c3", "s-1", "third"))
        .expect("held");

    // The history is every claim, in identifier order, with nothing dropped for being superseded.
    let history = claims.history("s-1").expect("a history");
    let statements: Vec<&str> = history.iter().map(Claim::statement).collect();
    assert_eq!(statements, ["first", "second", "third"]);

    // The chain from the newest claim back to the first one reads the same records.
    let chain = claims.ancestry("c3").expect("a chain");
    let chain_ids: Vec<&str> = chain.iter().map(Claim::id).collect();
    assert_eq!(chain_ids, ["c3", "c2", "c1"]);
    assert_eq!(chain.last().map(|claim| claim.statement()), Some("first"));
}

#[test]
fn a_subject_whose_successor_was_withdrawn_reports_no_current_claim() {
    // The honest answer when the only claim that spoke was withdrawn. Falling back to the claim it
    // superseded would say that claim speaks again, which no record says.
    let claims = Claims::new(MemoryStore::new());
    claims.record(claim("c1", "s-1", "first")).expect("held");
    claims
        .record(successor("c1", "c2", "s-1", "second"))
        .expect("held");
    claims
        .revoke(revocation("c2", "contradicted"))
        .expect("the successor is withdrawn");

    assert!(
        claims.standing("c1").expect("held").superseded(),
        "the link survives the withdrawal of the claim that carried it"
    );
    assert!(
        claims.standing("c1").expect("held").valid_history(),
        "the predecessor was not withdrawn, so it is still valid history"
    );
    let report = claims.report("s-1").expect("a report");
    assert!(report.current().is_empty());
    assert!(!report.is_forked());
    assert_eq!(
        report.to_string(),
        "subject s-1: no current claim, every claim is superseded or revoked"
    );
    assert_eq!(
        claims.resolve("s-1").expect("a resolution"),
        Resolution::NoCurrent
    );
}

#[test]
fn the_four_standings_have_four_distinct_codes() {
    // Four combinations, four codes, built from the records rather than from a constructor: the flags
    // are separable by construction and the codes say so.
    let alone = Claims::new(MemoryStore::new());
    alone.record(claim("c1", "s-1", "first")).expect("held");

    let replaced = Claims::new(MemoryStore::new());
    replaced.record(claim("c1", "s-1", "first")).expect("held");
    replaced
        .record(successor("c1", "c2", "s-1", "second"))
        .expect("held");

    let withdrawn = Claims::new(MemoryStore::new());
    withdrawn.record(claim("c1", "s-1", "first")).expect("held");
    withdrawn
        .revoke(revocation("c1", "contradicted"))
        .expect("withdrawn");

    let both = Claims::new(MemoryStore::new());
    both.record(claim("c1", "s-1", "first")).expect("held");
    both.record(successor("c1", "c2", "s-1", "second"))
        .expect("held");
    both.revoke(revocation("c1", "contradicted"))
        .expect("withdrawn");

    let codes = [
        alone.standing("c1").expect("held").code(),
        replaced.standing("c1").expect("held").code(),
        withdrawn.standing("c1").expect("held").code(),
        both.standing("c1").expect("held").code(),
    ];
    assert_eq!(
        codes,
        ["current", "superseded", "revoked", "superseded_and_revoked"]
    );
    let mut unique = codes.to_vec();
    unique.sort_unstable();
    unique.dedup();
    assert_eq!(unique.len(), 4, "two standings share a code");
}
