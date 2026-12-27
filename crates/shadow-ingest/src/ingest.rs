//! One page of payloads in, records and a sync observation out.
//!
//! [`ingest_posts`] is the whole read path: it takes a target, the payloads a caller's fetcher
//! already read, the instant the snapshot was taken, and the caller's config. It parses each payload
//! with the parser for the target's platform, keeps the records in the order the payloads arrived,
//! drops the ones a parser refused, and returns what happened as a value.
//!
//! # Nothing is mutated, and the time is an argument
//!
//! The reference's ingest stamped `last_synced_at` on the target as it worked, which meant a sync
//! that dropped every item still claimed to have synced, and a caller could not tell a sync that
//! found three items from one that found none. Here the target is behind a shared reference, so
//! there is nothing to stamp, and the sync is [`Observation`] - when the snapshot was taken, how
//! many payloads arrived, how many became records, how many did not. A caller that keeps
//! `last_synced_at` writes its own field from the observation when, and if, it wants to.
//!
//! The observation time is the caller's, so the output is a pure function of its arguments: two
//! calls with the same payloads and different observation times produce the same records, and
//! observations that differ only in `observed_at`.
//!
//! # A payload of another shape
//!
//! A target is watched as one payload shape, so a page built for it holds that shape. A payload of
//! another shape in the list cannot be parsed for this target and is dropped like any other refusal,
//! and the observation counts it. That is a caller's bug rather than a payload's, and it is reported
//! rather than fatal: one malformed entry does not stop the page.
//!
//! # Order
//!
//! The records come back in the order the payloads were given, which is the caller's pagination
//! order and is input, not invention. Nothing is sorted here, and nothing is deduped: a page with a
//! repeated item yields a repeated record, because dropping one would be this crate deciding which
//! of two identical deletions was the mistake.

use crate::config::Config;
use crate::federated;
use crate::feed;
use crate::guard::{self, Action};
use crate::public_record;
use crate::record::{Record, Source};
use crate::shapes::{FederatedStatus, FeedItem, PublicRecord, SyndicationItem};
use crate::syndication;
use crate::target::Target;
use crate::timestamp::Timestamp;

/// One payload a caller's fetcher read, tagged with the shape it was read as.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Payload<'a> {
    /// A syndication item.
    Syndication(SyndicationItem<'a>),
    /// A federated status.
    FederatedStatus(FederatedStatus<'a>),
    /// A public record.
    PublicRecord(PublicRecord<'a>),
    /// A feed item.
    Feed(FeedItem<'a>),
}

impl Payload<'_> {
    /// The shape this payload was read as.
    #[must_use]
    pub const fn source(&self) -> Source {
        match self {
            Self::Syndication(_) => Source::Syndication,
            Self::FederatedStatus(_) => Source::FederatedStatus,
            Self::PublicRecord(_) => Source::PublicRecord,
            Self::Feed(_) => Source::Feed,
        }
    }
}

impl<'a> From<SyndicationItem<'a>> for Payload<'a> {
    fn from(item: SyndicationItem<'a>) -> Self {
        Self::Syndication(item)
    }
}

impl<'a> From<FederatedStatus<'a>> for Payload<'a> {
    fn from(status: FederatedStatus<'a>) -> Self {
        Self::FederatedStatus(status)
    }
}

impl<'a> From<PublicRecord<'a>> for Payload<'a> {
    fn from(record: PublicRecord<'a>) -> Self {
        Self::PublicRecord(record)
    }
}

impl<'a> From<FeedItem<'a>> for Payload<'a> {
    fn from(item: FeedItem<'a>) -> Self {
        Self::Feed(item)
    }
}

/// What one sync did, as a value the caller keeps or reports.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Observation {
    /// The id of the target that was read.
    pub target_id: String,
    /// The payload shape it was read as.
    pub source: Source,
    /// When the snapshot was taken, supplied by the caller.
    pub observed_at: Timestamp,
    /// How many payloads were offered.
    pub received: usize,
    /// How many became records.
    pub kept: usize,
    /// How many yielded nothing.
    pub dropped: usize,
}

impl Observation {
    /// Whether every payload offered became a record.
    #[must_use]
    pub const fn is_complete(&self) -> bool {
        self.dropped == 0
    }

    /// Whether the sync found nothing to keep.
    ///
    /// A sync that read a page and kept nothing is not a sync that happened: the caller decides what
    /// an empty page means, and this crate does not call it a success or a failure for them.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.kept == 0
    }
}

/// The records one sync produced, and what the sync did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ingested {
    /// The records, in the order the payloads arrived.
    pub records: Vec<Record>,
    /// What the sync did.
    pub observation: Observation,
}

/// Parse one page of payloads from one target.
///
/// The guard is consulted first: `ingest` is a declared read action, and nothing else would be
/// allowed here. That check cannot fail, and it is written down so the read path names the rule it
/// relies on.
#[must_use]
pub fn ingest_posts(
    target: &Target,
    payloads: &[Payload<'_>],
    observed_at: Timestamp,
    config: &Config,
) -> Ingested {
    debug_assert!(
        guard::check(Action::Ingest.name()).is_ok(),
        "ingest is a declared read action"
    );

    let mut records = Vec::with_capacity(payloads.len());
    let mut dropped = 0_usize;
    for payload in payloads {
        let record = match (target.platform, payload) {
            (Source::Syndication, Payload::Syndication(item)) => {
                syndication::parse(item, target, config)
            }
            (Source::FederatedStatus, Payload::FederatedStatus(status)) => {
                federated::parse(status, target, config)
            }
            (Source::PublicRecord, Payload::PublicRecord(record)) => {
                public_record::parse(record, target, config)
            }
            (Source::Feed, Payload::Feed(item)) => feed::parse(item, target, config),
            _ => None,
        };
        match record {
            Some(record) => records.push(record),
            None => dropped += 1,
        }
    }

    Ingested {
        observation: Observation {
            target_id: target.id.clone(),
            source: target.platform,
            observed_at,
            received: payloads.len(),
            kept: records.len(),
            dropped,
        },
        records,
    }
}
