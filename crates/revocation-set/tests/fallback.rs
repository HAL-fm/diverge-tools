//! The four ways a lookup can go wrong, and the one way a fast view is allowed to end it.
//!
//! Every test here is one arm of the same table:
//!
//! | the cache | the source | the answer |
//! |---|---|---|
//! | revoked | never asked | revoked, evidence cache |
//! | unsupported | answered | the source's answer |
//! | failed | answered | the source's answer |
//! | claimed not revoked | says revoked | revoked, evidence source |
//! | anything | failed | a refusal |
//!
//! The middle three rows are the crate. A cache that could not refuse on its own must reach the
//! authority, and must never stand in for it - which is exactly the mistake a stale replica makes,
//! because a stale replica answers "not revoked" in perfect confidence.

use std::cell::{Cell, RefCell};

use revocation_set::{
    CacheError, Cached, Evidence, Identifier, Refusal, RevocationCache, RevocationSet,
    RevocationSource, SourceAnswer, SourceError, Verdict,
};

/// A fast view that answers from a script and counts how often it was asked.
struct Viewed {
    answer: Result<Cached, CacheError>,
    asked: Cell<usize>,
}

impl Viewed {
    fn says(answer: Cached) -> Self {
        Self {
            answer: Ok(answer),
            asked: Cell::new(0),
        }
    }

    fn fails(message: &str) -> Self {
        Self {
            answer: Err(CacheError::new(message)),
            asked: Cell::new(0),
        }
    }

    fn asked(&self) -> usize {
        self.asked.get()
    }
}

impl RevocationCache for Viewed {
    fn lookup(&self, _identifier: &Identifier) -> Result<Cached, CacheError> {
        self.asked.set(self.asked.get() + 1);
        self.answer.clone()
    }
}

/// The authority: answers from a script, and remembers every identifier it was asked about.
struct Authority {
    answer: Result<SourceAnswer, SourceError>,
    asked: RefCell<Vec<String>>,
}

impl Authority {
    fn says(answer: SourceAnswer) -> Self {
        Self {
            answer: Ok(answer),
            asked: RefCell::new(Vec::new()),
        }
    }

    fn fails(message: &str) -> Self {
        Self {
            answer: Err(SourceError::new(message)),
            asked: RefCell::new(Vec::new()),
        }
    }

    fn asked(&self) -> Vec<String> {
        self.asked.borrow().clone()
    }
}

impl RevocationSource for Authority {
    fn lookup(&self, identifier: &Identifier) -> Result<SourceAnswer, SourceError> {
        self.asked.borrow_mut().push(identifier.as_str().to_owned());
        self.answer.clone()
    }
}

fn identifier(text: &str) -> Identifier {
    Identifier::parse(text).expect("a well formed identifier")
}

fn revoked(reason: &str) -> SourceAnswer {
    SourceAnswer::Revoked {
        reason: reason.to_owned(),
    }
}

fn clear_at(revision: &str) -> SourceAnswer {
    SourceAnswer::NotRevoked {
        revision: revision.to_owned(),
    }
}

#[test]
fn an_unsupported_cache_falls_back_to_the_source() {
    // The view was never populated for this identifier. It said so, and that is not a clearance.
    let set = RevocationSet::new(
        Viewed::says(Cached::Unsupported),
        Authority::says(clear_at("rev-7")),
    );
    match set.lookup(&identifier("key-1")) {
        Ok(Verdict::Clear(clearance)) => assert_eq!(clearance.revision(), "rev-7"),
        other => panic!("expected the source's clearance: {other:?}"),
    }
    assert_eq!(set.cache().asked(), 1, "the cache is read exactly once");
    assert_eq!(
        set.source().asked(),
        ["key-1"],
        "an unsupported cache must hand the identifier to the source"
    );
}

#[test]
fn an_unsupported_cache_does_not_hide_a_revocation() {
    let set = RevocationSet::new(
        Viewed::says(Cached::Unsupported),
        Authority::says(revoked("withdrawn")),
    );
    match set.lookup(&identifier("key-1")) {
        Ok(Verdict::Revoked(revocation)) => {
            assert_eq!(revocation.reason(), "withdrawn");
            assert_eq!(revocation.evidence(), Evidence::Source);
        }
        other => panic!("expected a revocation from the source: {other:?}"),
    }
}

#[test]
fn an_erroring_cache_falls_back_to_the_source() {
    // A read that did not complete said nothing. It is not a "no", and it is not a "yes".
    let set = RevocationSet::new(
        Viewed::fails("the replica socket is closed"),
        Authority::says(revoked("leaked")),
    );
    match set.lookup(&identifier("key-1")) {
        Ok(Verdict::Revoked(revocation)) => {
            assert_eq!(
                revocation.reason(),
                "leaked",
                "the answer is the source's, not the cache's"
            );
            assert_eq!(
                revocation.evidence(),
                Evidence::Source,
                "a cache that failed contributed no evidence"
            );
        }
        other => panic!("expected a revocation from the source: {other:?}"),
    }
    assert_eq!(set.source().asked(), ["key-1"]);
}

#[test]
fn an_erroring_cache_does_not_become_a_clearance() {
    // The failure mode the crate is named for: the cache is down, and "down" must not read as "fine".
    let set = RevocationSet::new(
        Viewed::fails("the replica is unreachable"),
        Authority::says(clear_at("rev-9")),
    );
    match set.lookup(&identifier("key-1")) {
        Ok(Verdict::Clear(clearance)) => assert_eq!(
            clearance.revision(),
            "rev-9",
            "the clearance is the source's answer at its own revision"
        ),
        other => panic!("expected the source's clearance: {other:?}"),
    }
}

#[test]
fn a_stale_cache_claim_of_not_revoked_loses_to_the_source() {
    // A replica answering in perfect confidence from a list that has moved on. This is the case a
    // fast path gets wrong, and the reason `Cached::NotRevoked` cannot be a `Verdict`.
    let set = RevocationSet::new(
        Viewed::says(Cached::NotRevoked),
        Authority::says(revoked("withdrawn 2026-12-01")),
    );
    match set.lookup(&identifier("key-1")) {
        Ok(Verdict::Revoked(revocation)) => {
            assert_eq!(revocation.reason(), "withdrawn 2026-12-01");
            assert_eq!(revocation.evidence(), Evidence::Source);
        }
        Ok(Verdict::Clear(clearance)) => panic!(
            "the cache's claim was presented as a clearance, at revision {}",
            clearance.revision()
        ),
        Err(refusal) => panic!("the source answered and was refused: {refusal}"),
    }
    assert_eq!(
        set.source().asked(),
        ["key-1"],
        "the cache's claim is never the last word"
    );
}

#[test]
fn a_cache_claim_of_not_revoked_is_confirmed_by_the_source_before_it_is_believed() {
    let set = RevocationSet::new(
        Viewed::says(Cached::NotRevoked),
        Authority::says(clear_at("rev-7")),
    );
    match set.lookup(&identifier("key-1")) {
        Ok(Verdict::Clear(clearance)) => {
            assert_eq!(clearance.revision(), "rev-7");
            assert_eq!(
                clearance.to_string(),
                "not revoked, as the source answered at revision rev-7"
            );
        }
        other => panic!("expected the source's clearance: {other:?}"),
    }
    assert_eq!(set.source().asked(), ["key-1"]);
}

#[test]
fn a_cache_hit_is_trusted_and_the_source_is_not_asked() {
    // A positive hit fails closed: the worst it can do is deny something that was fine, and the
    // identifier is on its way to being refused anyway.
    let set = RevocationSet::new(
        Viewed::says(Cached::Revoked {
            reason: "leaked in a paste".to_owned(),
        }),
        Authority::says(clear_at("rev-7")),
    );
    match set.lookup(&identifier("key-1")) {
        Ok(Verdict::Revoked(revocation)) => {
            assert_eq!(revocation.reason(), "leaked in a paste");
            assert_eq!(revocation.evidence(), Evidence::Cache);
        }
        other => panic!("expected the cache's revocation: {other:?}"),
    }
    assert!(
        set.source().asked().is_empty(),
        "a positive hit short-circuits, so the authority is not even asked"
    );
}

#[test]
fn a_cache_hit_is_trusted_even_when_the_source_cannot_be_reached() {
    // The same rule where it matters most: the fast view's refusal is not weakened by an outage
    // behind it, because a refusal cannot be the wrong kind of answer.
    let set = RevocationSet::new(
        Viewed::says(Cached::Revoked {
            reason: "leaked".to_owned(),
        }),
        Authority::fails("the authority is unreachable"),
    );
    match set.lookup(&identifier("key-1")) {
        Ok(Verdict::Revoked(revocation)) => assert_eq!(revocation.evidence(), Evidence::Cache),
        other => panic!("a cache hit must survive a source outage: {other:?}"),
    }
    assert!(set.source().asked().is_empty());
}

#[test]
fn both_failing_is_an_explicit_refusal_and_never_not_revoked() {
    // Nothing here has said the identifier is safe: the cache could not be read and the authority
    // could not be reached. The honest answer is that there is no answer.
    let set = RevocationSet::new(
        Viewed::fails("the replica socket is closed"),
        Authority::fails("the authority is unreachable"),
    );
    match set.lookup(&identifier("key-1")) {
        Ok(verdict) => panic!("a failure on both seams produced a verdict: {verdict}"),
        Err(refusal) => {
            assert_eq!(refusal.code(), "source_failed");
            match &refusal {
                Refusal::SourceFailed { cache, problem } => {
                    assert_eq!(problem.message(), "the authority is unreachable");
                    assert_eq!(cache.code(), "cache_failed");
                }
                other => panic!("expected a source failure, got {other}"),
            }
            let text = refusal.to_string();
            assert!(
                text.contains("the replica socket is closed"),
                "the refusal carries the cache's failure: {text}"
            );
            assert!(
                text.contains("the authority is unreachable"),
                "the refusal carries the source's failure: {text}"
            );
            assert!(
                text.contains("not evidence"),
                "the refusal says why a failed cache is not a clearance: {text}"
            );
        }
    }
}

#[test]
fn a_cache_claim_of_not_revoked_before_a_source_failure_is_recorded_as_a_claim() {
    // The combination worth reading apart in a log: both components spoke, neither could establish
    // anything, and one of them claimed the identifier was clear.
    let set = RevocationSet::new(
        Viewed::says(Cached::NotRevoked),
        Authority::fails("the authority is unreachable"),
    );
    let refusal = set
        .lookup(&identifier("key-1"))
        .expect_err("the source failed, so there is no verdict");
    assert_eq!(refusal.code(), "source_failed");
    match refusal.cache_note() {
        Some(note) => assert_eq!(note.code(), "cache_claimed_not_revoked"),
        None => panic!("a source failure from a fallback carries the cache's note"),
    }
}

#[test]
fn an_unsupported_cache_before_a_source_failure_is_recorded_as_unsupported() {
    let set = RevocationSet::new(
        Viewed::says(Cached::Unsupported),
        Authority::fails("the authority is unreachable"),
    );
    let refusal = set
        .lookup(&identifier("key-1"))
        .expect_err("the source failed, so there is no verdict");
    match refusal.cache_note() {
        Some(note) => assert_eq!(note.code(), "cache_unsupported"),
        None => panic!("a source failure from a fallback carries the cache's note"),
    }
}

#[test]
fn only_a_positive_hit_skips_the_source() {
    // The whole table in one test: the source's asked count is 0 for exactly one cache answer.
    let cases = [
        (
            Cached::Revoked {
                reason: "x".to_owned(),
            },
            0_usize,
        ),
        (Cached::NotRevoked, 1),
        (Cached::Unsupported, 1),
    ];
    for (answer, expected) in cases {
        let code = answer.code();
        let set = RevocationSet::new(Viewed::says(answer), Authority::says(clear_at("rev-1")));
        let _ = set
            .lookup(&identifier("key-1"))
            .expect("the source answers every fallback");
        assert_eq!(
            set.source().asked().len(),
            expected,
            "a cache answer of {code} asked the source {expected} times"
        );
    }
}
