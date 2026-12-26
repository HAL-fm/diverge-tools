//! The surfaces: what a verdict reads like, and what a caller can reach without a match.
//!
//! The point of this file is that the two seams stay visible and that every answer is legible in a
//! log without the caller having to carry the crate's vocabulary into a string.

use std::cell::{Cell, RefCell};

use revocation_set::{
    CacheError, CacheNote, Cached, Evidence, Identifier, RevocationCache, RevocationSet,
    RevocationSource, SourceAnswer, SourceError, Verdict,
};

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

#[test]
fn an_identifier_that_is_not_one_never_reaches_a_seam() {
    let set = RevocationSet::new(
        Viewed::says(Cached::NotRevoked),
        Authority::says(SourceAnswer::NotRevoked {
            revision: "rev-1".to_owned(),
        }),
    );
    assert!(Identifier::parse("").is_err());
    assert!(Identifier::parse("key 1").is_err());
    assert_eq!(
        set.cache().asked(),
        0,
        "a malformed identifier is refused before the fast view"
    );
    assert!(
        set.source().asked().is_empty(),
        "a malformed identifier is refused before the authority"
    );
}

#[test]
fn the_set_hands_back_both_seams() {
    let set = RevocationSet::new(
        Viewed::says(Cached::Unsupported),
        Authority::says(SourceAnswer::Revoked {
            reason: "leaked".to_owned(),
        }),
    );
    let _ = set
        .lookup(&identifier("key-1"))
        .expect("the source answers");
    assert_eq!(set.cache().asked(), 1);
    assert_eq!(set.source().asked(), ["key-1"]);
    assert_eq!(
        set.to_string(),
        "a revocation set: a fast view over a durable source"
    );
}

#[test]
fn a_verdict_reads_differently_by_the_seam_that_gave_it() {
    let cached = RevocationSet::new(
        Viewed::says(Cached::Revoked {
            reason: "leaked".to_owned(),
        }),
        Authority::says(SourceAnswer::NotRevoked {
            revision: "rev-1".to_owned(),
        }),
    )
    .lookup(&identifier("key-1"))
    .expect("the cache answers");
    assert_eq!(cached.to_string(), "revoked (cache): leaked");

    let sourced = RevocationSet::new(
        Viewed::says(Cached::NotRevoked),
        Authority::says(SourceAnswer::Revoked {
            reason: "withdrawn".to_owned(),
        }),
    )
    .lookup(&identifier("key-1"))
    .expect("the source answers");
    assert_eq!(sourced.to_string(), "revoked (source): withdrawn");
    assert_ne!(cached.to_string(), sourced.to_string());
}

#[test]
fn the_verdict_accessors_classify_without_standing_in_for_a_match() {
    let clear = RevocationSet::new(
        Viewed::says(Cached::NotRevoked),
        Authority::says(SourceAnswer::NotRevoked {
            revision: "rev-4".to_owned(),
        }),
    )
    .lookup(&identifier("key-1"))
    .expect("the source answers");
    assert!(!clear.is_revoked());
    assert_eq!(clear.evidence(), Evidence::Source);
    assert_eq!(clear.revocation(), None);
    match clear.clearance() {
        Some(clearance) => assert_eq!(clearance.revision(), "rev-4"),
        None => panic!("a clearance verdict hands over its clearance"),
    }
    assert!(matches!(clear, Verdict::Clear(_)));

    let revoked = RevocationSet::new(
        Viewed::says(Cached::Revoked {
            reason: "leaked".to_owned(),
        }),
        Authority::says(SourceAnswer::NotRevoked {
            revision: "rev-4".to_owned(),
        }),
    )
    .lookup(&identifier("key-1"))
    .expect("the cache answers");
    assert!(revoked.is_revoked());
    assert_eq!(revoked.evidence(), Evidence::Cache);
    assert_eq!(revoked.clearance(), None);
    match revoked.revocation() {
        Some(revocation) => assert_eq!(revocation.reason(), "leaked"),
        None => panic!("a revocation verdict hands over its revocation"),
    }
}

#[test]
fn every_cache_answer_has_a_stable_name() {
    assert_eq!(
        Cached::Revoked {
            reason: "leaked".to_owned()
        }
        .code(),
        "revoked"
    );
    assert_eq!(Cached::NotRevoked.code(), "not_revoked");
    assert_eq!(Cached::Unsupported.code(), "unsupported");
    assert!(
        Cached::NotRevoked
            .to_string()
            .contains("holds no revocation")
    );
    assert!(Cached::Unsupported.to_string().contains("cannot answer"));
}

#[test]
fn every_cache_note_has_a_stable_name() {
    assert_eq!(CacheNote::NotRevoked.code(), "cache_claimed_not_revoked");
    assert_eq!(CacheNote::Unsupported.code(), "cache_unsupported");
    assert_eq!(
        CacheNote::Failed(CacheError::new("closed")).code(),
        "cache_failed"
    );
}

#[test]
fn every_seam_has_a_stable_name() {
    assert_eq!(Evidence::Cache.as_str(), "cache");
    assert_eq!(Evidence::Source.as_str(), "source");
    assert_eq!(Evidence::Cache.to_string(), "cache");
    assert_eq!(Evidence::Source.to_string(), "source");
}

#[test]
fn the_two_source_answers_read_as_what_they_are() {
    let revoked = SourceAnswer::Revoked {
        reason: "leaked".to_owned(),
    };
    let clear = SourceAnswer::NotRevoked {
        revision: "rev-7".to_owned(),
    };
    assert_eq!(revoked.code(), "revoked");
    assert_eq!(clear.code(), "not_revoked");
    assert_eq!(revoked.to_string(), "revoked: leaked");
    assert_eq!(clear.to_string(), "not revoked at revision rev-7");
}

#[test]
fn a_seam_error_carries_its_own_message() {
    let cache_error = CacheError::new("the replica socket is closed");
    assert_eq!(cache_error.message(), "the replica socket is closed");
    assert_eq!(cache_error.to_string(), "the replica socket is closed");
    let source_error = SourceError::new("the authority is unreachable");
    assert_eq!(source_error.message(), "the authority is unreachable");
    assert_eq!(source_error.to_string(), "the authority is unreachable");
    assert_ne!(
        CacheError::new("x"),
        CacheError::new("y"),
        "two failures with different messages are different failures"
    );
}
