//! Every way a link, a record or a reference can fail to hold is a coded refusal.
//!
//! None of these is repaired, ignored or defaulted. Each test names the code a caller routes on, and
//! the last two check the two properties the codes exist for: no two refusals share a code, and a
//! refused write leaves the store exactly as it was.

use claim_lineage::{
    Claim, Claims, IDENTIFIER_MAX_BYTES, Lineage, MemoryStore, Refusal, Revocation,
    STATEMENT_MAX_BYTES, StoreError,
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

fn revocation(claim: &str, reason: &str) -> Revocation {
    Revocation::new(claim, reason, "2026-12-26T12:00:00Z").expect("a revocation")
}

fn recorded() -> Claims<MemoryStore> {
    let claims = Claims::new(MemoryStore::new());
    claims.record(claim("c1", "s-1")).expect("the first claim");
    claims
}

#[test]
fn a_missing_predecessor_is_refused() {
    let claims = recorded();
    let refused = claims
        .record(successor("c9", "c2", "s-1"))
        .expect_err("the predecessor is not held");
    assert_eq!(
        refused,
        Refusal::UnknownPredecessor {
            successor: "c2".to_owned(),
            predecessor: "c9".to_owned(),
        }
    );
    assert_eq!(refused.code(), "unknown_predecessor");
    // The predecessor was not created to make the link hold.
    assert!(!refused.to_string().is_empty());
    assert_eq!(claims.store().snapshot().claim_count(), 1);
}

#[test]
fn a_link_across_subjects_is_refused() {
    let claims = recorded();
    let refused = claims
        .record(successor("c1", "c2", "s-2"))
        .expect_err("the predecessor is about another subject");
    assert_eq!(
        refused,
        Refusal::CrossSubjectLink {
            successor: "c2".to_owned(),
            predecessor: "c1".to_owned(),
            successor_subject: "s-2".to_owned(),
            predecessor_subject: "s-1".to_owned(),
        }
    );
    assert_eq!(refused.code(), "cross_subject_link");
}

#[test]
fn a_subject_that_differs_only_in_case_is_another_subject() {
    // Compared byte for byte: no trimming, no case folding, no normalisation.
    let claims = recorded();
    let refused = claims
        .record(successor("c1", "c2", "S-1"))
        .expect_err("the subject is not exactly the same");
    assert_eq!(refused.code(), "cross_subject_link");
    assert_eq!(claims.store().snapshot().claim_count(), 1);
}

#[test]
fn a_claim_that_names_itself_is_a_cycle() {
    let mut lineage = Lineage::new();
    lineage.append(claim("c1", "s-1")).expect("the first claim");
    let itself =
        Claim::superseding("c2", "c2", "s-1", "again", "2026-12-26T11:00:00Z").expect("a claim");
    let refused = lineage.append(itself).expect_err("a self link is a cycle");
    assert_eq!(refused.code(), "cycle");
    assert!(
        matches!(
            &refused,
            Refusal::Cycle { path, .. }
                if path == &["c2".to_owned(), "c2".to_owned()]
        ),
        "{refused:?}"
    );
    assert_eq!(lineage.claim_count(), 1);
}

#[test]
fn a_longer_cycle_is_refused_when_the_records_are_adopted() {
    // Append cannot build this, because every link must already be held. A set of records that
    // arrived together can contain it, and Lineage::assemble is the door it comes through.
    let records = [
        Claim::superseding("c2", "c1", "s-1", "a", "2026-12-26T10:00:00Z").expect("a claim"),
        Claim::superseding("c3", "c2", "s-1", "b", "2026-12-26T10:01:00Z").expect("a claim"),
        Claim::superseding("c1", "c3", "s-1", "c", "2026-12-26T10:02:00Z").expect("a claim"),
    ];
    let refused = Lineage::assemble(records, []).expect_err("a cycle is refused");
    assert_eq!(refused.code(), "cycle");
    assert!(
        matches!(
            &refused,
            Refusal::Cycle { subject, path }
                if subject == "s-1"
                    && path == &["c1".to_owned(), "c2".to_owned(), "c3".to_owned(), "c1".to_owned()]
        ),
        "{refused:?}"
    );
}

#[test]
fn adopted_records_must_resolve_and_share_a_subject_too() {
    let missing =
        [Claim::superseding("c9", "c1", "s-1", "a", "2026-12-26T10:00:00Z").expect("a claim")];
    assert_eq!(
        Lineage::assemble(missing, [])
            .expect_err("the predecessor is missing")
            .code(),
        "unknown_predecessor"
    );

    let crossed = [
        Claim::new("c1", "s-1", "a", "2026-12-26T10:00:00Z").expect("a claim"),
        Claim::superseding("c1", "c2", "s-2", "b", "2026-12-26T10:01:00Z").expect("a claim"),
    ];
    assert_eq!(
        Lineage::assemble(crossed, [])
            .expect_err("the subjects differ")
            .code(),
        "cross_subject_link"
    );

    let duplicated = [
        Claim::new("c1", "s-1", "a", "2026-12-26T10:00:00Z").expect("a claim"),
        Claim::new("c1", "s-1", "b", "2026-12-26T10:01:00Z").expect("a claim"),
    ];
    assert_eq!(
        Lineage::assemble(duplicated, [])
            .expect_err("one identifier, one record")
            .code(),
        "duplicate_claim"
    );
}

#[test]
fn a_duplicate_claim_is_refused_rather_than_treated_as_an_update() {
    let claims = recorded();
    let later = Claim::new("c1", "s-1", "a different statement", "2026-12-26T11:00:00Z")
        .expect("a well-formed claim");
    let refused = claims.record(later).expect_err("the identifier is held");
    assert_eq!(refused, Refusal::DuplicateClaim("c1".to_owned()));
    assert_eq!(refused.code(), "duplicate_claim");
    // The stored claim is the one that was recorded, not the later one.
    assert_eq!(
        claims.recorded("c1").expect("held").statement(),
        "the gate is open"
    );
}

#[test]
fn a_second_revocation_of_one_claim_is_refused() {
    let claims = recorded();
    claims
        .revoke(revocation("c1", "contradicted"))
        .expect("the claim is withdrawn");
    let refused = claims
        .revoke(revocation("c1", "withdrawn_by_author"))
        .expect_err("it is already withdrawn");
    assert_eq!(refused, Refusal::DuplicateRevocation("c1".to_owned()));
    assert_eq!(refused.code(), "duplicate_revocation");
    let lineage = claims.store().snapshot();
    let held = lineage
        .revocation("c1")
        .expect("the first revocation stands");
    assert_eq!(held.reason(), "contradicted");
}

#[test]
fn a_revocation_of_an_unknown_claim_is_refused() {
    let claims = recorded();
    let refused = claims
        .revoke(revocation("c9", "contradicted"))
        .expect_err("there is nothing to withdraw");
    assert_eq!(refused, Refusal::UnknownClaim("c9".to_owned()));
    assert_eq!(refused.code(), "unknown_claim");
}

#[test]
fn an_identifier_that_is_empty_or_carries_whitespace_is_refused() {
    assert_eq!(
        Claim::new("", "s-1", "a", "2026-12-26T10:00:00Z").expect_err("empty"),
        Refusal::EmptyField("claim id".to_owned())
    );
    assert_eq!(
        Claim::new("c1", " ", "a", "2026-12-26T10:00:00Z").expect_err("empty"),
        Refusal::EmptyField("subject".to_owned())
    );
    for id in ["c 1", " c1", "c1 ", "c\t1", "c\u{7}1"] {
        assert_eq!(
            Claim::new(id, "s-1", "a", "2026-12-26T10:00:00Z")
                .expect_err("not a token")
                .code(),
            "invalid_token",
            "{id:?} was accepted"
        );
    }
}

#[test]
fn an_identifier_longer_than_the_bound_is_refused() {
    let too_long = "a".repeat(IDENTIFIER_MAX_BYTES + 1);
    assert_eq!(
        Claim::new(too_long.as_str(), "s-1", "a", "2026-12-26T10:00:00Z")
            .expect_err("too long")
            .code(),
        "invalid_token"
    );
    let at_the_bound = "a".repeat(IDENTIFIER_MAX_BYTES);
    assert!(
        Claim::new(at_the_bound.as_str(), "s-1", "a", "2026-12-26T10:00:00Z").is_ok(),
        "exactly at the bound is accepted"
    );
}

#[test]
fn a_malformed_instant_is_refused() {
    for instant in [
        "yesterday",
        "2026-12-26",
        "2026-12-26T10:00:00",
        "2026-02-30T10:00:00Z",
        "2026-13-01T10:00:00Z",
        "2026-12-26T24:00:00Z",
        "2026-12-26T10:60:00Z",
        "2026-12-26T10:00:60Z",
        "2026-12-26T10:00:00+2:00",
    ] {
        let refused = Claim::new("c1", "s-1", "a", instant).expect_err("a malformed instant");
        assert_eq!(refused.code(), "invalid_timestamp", "{instant:?}");
    }
    // And the shapes that are well formed are accepted, including a leap day and an offset.
    for instant in [
        "2026-12-26T10:00:00Z",
        "2026-12-26T10:00:00.123456789Z",
        "2026-12-26T10:00:00+02:00",
        "2026-12-26T10:00:00-05:00",
        "2024-02-29T00:00:00Z",
    ] {
        assert!(
            Claim::new("c1", "s-1", "a", instant).is_ok(),
            "{instant:?} was refused"
        );
    }
}

#[test]
fn a_statement_that_says_nothing_is_refused() {
    for statement in ["", "   ", "a\u{7}b"] {
        let refused = Claim::new("c1", "s-1", statement, "2026-12-26T10:00:00Z")
            .expect_err("the statement is refused");
        assert_eq!(refused.code(), "invalid_statement", "{statement:?}");
    }
    let too_long = "a".repeat(STATEMENT_MAX_BYTES + 1);
    assert_eq!(
        Claim::new("c1", "s-1", too_long.as_str(), "2026-12-26T10:00:00Z")
            .expect_err("too long")
            .code(),
        "invalid_statement"
    );
}

#[test]
fn a_revocation_reason_that_is_not_a_name_is_refused() {
    assert_eq!(
        Revocation::new("c1", "", "2026-12-26T12:00:00Z")
            .expect_err("empty")
            .code(),
        "empty_field"
    );
    assert_eq!(
        Revocation::new("c1", "Contradicted", "2026-12-26T12:00:00Z")
            .expect_err("not a slug")
            .code(),
        "invalid_name"
    );
    assert_eq!(
        Revocation::new("c1", "contradicted", "12:00")
            .expect_err("not an instant")
            .code(),
        "invalid_timestamp"
    );
}

#[test]
fn an_unknown_claim_and_an_unknown_subject_are_refused() {
    let claims = recorded();
    assert_eq!(
        claims.recorded("c9").expect_err("nothing held").code(),
        "unknown_claim"
    );
    assert_eq!(
        claims.standing("c9").expect_err("nothing held").code(),
        "unknown_claim"
    );
    assert_eq!(
        claims.ancestry("c9").expect_err("nothing held").code(),
        "unknown_claim"
    );
    // A subject nothing is recorded about is not an empty history: it is an unknown subject.
    assert_eq!(
        claims.history("s-9").expect_err("nothing held").code(),
        "unknown_subject"
    );
    assert_eq!(
        claims.report("s-9").expect_err("nothing held").code(),
        "unknown_subject"
    );
    assert_eq!(
        claims.resolve("s-9").expect_err("nothing held").code(),
        "unknown_subject"
    );
}

#[test]
fn a_refused_write_leaves_the_store_as_it_was() {
    let claims = recorded();
    let revision = claims.store().revision();
    let count = claims.store().snapshot().claim_count();
    let refused = claims
        .record(successor("c9", "c2", "s-1"))
        .expect_err("the predecessor is not held");
    assert_eq!(refused.code(), "unknown_predecessor");
    assert_eq!(claims.store().revision(), revision, "nothing was written");
    assert_eq!(claims.store().snapshot().claim_count(), count);
}

#[test]
fn the_refusal_codes_do_not_collide_and_every_refusal_says_something() {
    let refusals = [
        Refusal::EmptyField("claim id".to_owned()),
        Refusal::InvalidToken {
            field: "claim id".to_owned(),
            token: "c 1".to_owned(),
        },
        Refusal::InvalidName {
            kind: "revocation reason".to_owned(),
            name: "Contradicted".to_owned(),
        },
        Refusal::InvalidTimestamp {
            field: "recorded_at".to_owned(),
            text: "later".to_owned(),
            problem: "not a timestamp",
        },
        Refusal::InvalidStatement {
            problem: "the statement is empty or whitespace only",
        },
        Refusal::DuplicateClaim("c1".to_owned()),
        Refusal::UnknownPredecessor {
            successor: "c2".to_owned(),
            predecessor: "c9".to_owned(),
        },
        Refusal::CrossSubjectLink {
            successor: "c2".to_owned(),
            predecessor: "c1".to_owned(),
            successor_subject: "s-2".to_owned(),
            predecessor_subject: "s-1".to_owned(),
        },
        Refusal::Cycle {
            subject: "s-1".to_owned(),
            path: vec!["c1".to_owned(), "c1".to_owned()],
        },
        Refusal::UnknownClaim("c1".to_owned()),
        Refusal::UnknownSubject("s-1".to_owned()),
        Refusal::DuplicateRevocation("c1".to_owned()),
        Refusal::Conflict,
        Refusal::Store(StoreError::new("the collection is unreachable")),
    ];
    let codes: Vec<&str> = refusals.iter().map(Refusal::code).collect();
    let mut unique = codes.clone();
    unique.sort_unstable();
    unique.dedup();
    assert_eq!(unique.len(), codes.len(), "two refusals share a code");
    assert_eq!(codes.last(), Some(&"store_failure"));
    for refusal in &refusals {
        assert!(!refusal.to_string().is_empty(), "{refusal:?}");
    }
    // A refusal is an error, so it can be returned through a caller's own error type.
    let boxed: Box<dyn std::error::Error> = Box::new(Refusal::Conflict);
    assert_eq!(boxed.to_string(), Refusal::Conflict.to_string());
}
