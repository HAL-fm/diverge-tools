//! The seam: load at a revision, save conditionally, and refuse a lost write.
//!
//! The two stores below are the point of the trait. They are a few lines each and they show that the
//! surface takes its answers from whatever implements `ClaimStore`: one where another write always
//! landed first, and one that cannot be read at all. Neither is a special case inside the crate.

use claim_lineage::{
    Claim, ClaimStore, Claims, Lineage, LineageRevision, MemoryStore, Revocation, StoreError,
};

fn claim(id: &str, subject: &str) -> Claim {
    Claim::new(id, subject, "the gate is open", "2026-12-26T10:00:00Z").expect("a claim")
}

fn successor(predecessor: &str, id: &str, subject: &str) -> Claim {
    Claim::superseding(
        predecessor,
        id,
        subject,
        "the gate is closed",
        "2026-12-26T11:00:00Z",
    )
    .expect("a successor")
}

/// A store where every save finds another write had landed: the caller always loses the race.
struct LosingStore;

impl ClaimStore for LosingStore {
    fn load(&self) -> Result<(Lineage, LineageRevision), StoreError> {
        Ok((Lineage::new(), LineageRevision::initial()))
    }

    fn save(&self, _lineage: &Lineage, _expected: LineageRevision) -> Result<bool, StoreError> {
        Ok(false)
    }
}

/// A store that cannot be read or written.
struct UnreadableStore;

impl ClaimStore for UnreadableStore {
    fn load(&self) -> Result<(Lineage, LineageRevision), StoreError> {
        Err(StoreError::new("the collection is unreachable"))
    }

    fn save(&self, _lineage: &Lineage, _expected: LineageRevision) -> Result<bool, StoreError> {
        Err(StoreError::new("the collection is unreachable"))
    }
}

#[test]
fn an_empty_store_is_empty_at_the_initial_revision() {
    let store = MemoryStore::new();
    let (lineage, at) = store.load().expect("it loads");
    assert!(lineage.is_empty());
    assert_eq!(lineage.claim_count(), 0);
    assert_eq!(at, LineageRevision::initial());
    assert_eq!(at.value(), 0);
    assert_eq!(at.to_string(), "revision 0");
}

#[test]
fn a_save_that_finds_another_revision_does_not_write() {
    // Two writers load the same revision, as two processes would.
    let store = MemoryStore::new();
    let (first, at) = store.load().expect("it loads");
    let (second, at_too) = store.load().expect("it loads");
    assert_eq!(at, at_too);
    assert!(store.save(&first, at).expect("the store is writable"));
    assert!(
        !store.save(&second, at_too).expect("the store is reachable"),
        "the second writer loaded a revision that has moved"
    );
    assert_eq!(store.revision().value(), 1, "one write landed, not two");
}

#[test]
fn a_lost_write_on_the_surface_is_a_conflict() {
    let claims = Claims::new(LosingStore);
    let refused = claims
        .record(claim("c1", "s-1"))
        .expect_err("the write was lost");
    assert_eq!(refused.code(), "conflict");
    // A conflict says nothing about the claim itself, and nothing else is written either: the store
    // this one answers is empty, so a withdrawal has no claim to name, which is its own refusal.
    let withdrawal =
        Revocation::new("c1", "contradicted", "2026-12-26T12:00:00Z").expect("a revocation");
    assert_eq!(
        claims
            .revoke(withdrawal)
            .expect_err("there is nothing to withdraw")
            .code(),
        "unknown_claim"
    );
}

#[test]
fn an_unreadable_store_is_reported_rather_than_swallowed() {
    let claims = Claims::new(UnreadableStore);
    assert_eq!(
        claims
            .record(claim("c1", "s-1"))
            .expect_err("it cannot be read")
            .code(),
        "store_failure"
    );
    assert_eq!(
        claims.recorded("c1").expect_err("it cannot be read").code(),
        "store_failure"
    );
    assert_eq!(
        claims.resolve("s-1").expect_err("it cannot be read").code(),
        "store_failure"
    );
    assert_eq!(
        claims.report("s-1").expect_err("it cannot be read").code(),
        "store_failure"
    );
    assert_eq!(
        claims.history("s-1").expect_err("it cannot be read").code(),
        "store_failure"
    );
    assert_eq!(
        claims.ancestry("c1").expect_err("it cannot be read").code(),
        "store_failure"
    );
    assert_eq!(
        claims.standing("c1").expect_err("it cannot be read").code(),
        "store_failure"
    );
}

#[test]
fn every_successful_save_advances_the_revision() {
    let claims = Claims::new(MemoryStore::new());
    claims.record(claim("c1", "s-1")).expect("held");
    assert_eq!(claims.store().revision().value(), 1);
    claims.record(successor("c1", "c2", "s-1")).expect("held");
    assert_eq!(claims.store().revision().value(), 2);

    // A save of the lineage that was just read is still a write, so it still moves the token.
    let (lineage, at) = claims.store().load().expect("it loads");
    assert!(claims.store().save(&lineage, at).expect("writable"));
    assert_eq!(claims.store().revision().value(), 3);
}

#[test]
fn what_was_saved_is_what_loads() {
    let claims = Claims::new(MemoryStore::new());
    claims.record(claim("c1", "s-1")).expect("held");
    claims.record(successor("c1", "c2", "s-1")).expect("held");
    claims
        .revoke(
            Revocation::new("c1", "contradicted", "2026-12-26T12:00:00Z").expect("a revocation"),
        )
        .expect("withdrawn");

    let (lineage, _) = claims.store().load().expect("it loads");
    let first = lineage.claim("c1").expect("held");
    assert_eq!(first.statement(), "the gate is open");
    assert_eq!(first.supersedes(), None);
    let second = lineage.claim("c2").expect("held");
    assert_eq!(second.supersedes(), Some("c1"));
    assert_eq!(second.subject(), "s-1");
    assert_eq!(
        lineage
            .revocation("c1")
            .expect("the revocation was saved with the lineage")
            .reason(),
        "contradicted"
    );
    // The standing comes back the same after the round trip: two facts, both true.
    let status = lineage.status("c1").expect("held");
    assert!(status.superseded() && status.revoked());
}
