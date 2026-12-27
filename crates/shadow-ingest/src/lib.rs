//! Read-only ingestion of public payloads from watched targets, with no follow and no write.
//!
//! A watched target is never followed, subscribed to or written to, and nothing this crate produces
//! links the watcher to it. That is the invariant the crate exists for, and it is structural rather
//! than promised: there is no writer, no client, no socket and no clock here, `ingest_posts` takes
//! the target behind a shared reference and returns a value, a record's access is a type with one
//! inhabitant, and the only actions this crate will name are declared reads.
//!
//! The crate parses payloads it is handed. Fetching them is an adapter outside the crate, and so is
//! every side effect: the instant a snapshot was taken arrives as an argument, and there is nothing
//! else this crate needs from the world. No environment variable, no file, no socket, no shell, no
//! clock and no random source is read anywhere in it, and no other crate in the workspace is
//! depended on.
//!
//! # One record, four shapes
//!
//! | module | payload | what it does |
//! |---|---|---|
//! | [`syndication`] | [`SyndicationItem`] | id precedence, body precedence, entity media and hashtags |
//! | [`federated`] | [`FederatedStatus`] | markup flattened, attachments, tags, location fallback |
//! | [`public_record`] | [`PublicRecord`] | key from the path or the content id, value or record body, image embeds |
//! | [`feed`] | [`FeedItem`] | a deterministic id, title and description composition, one enclosure, link fallback |
//!
//! Every parser produces a [`Record`]. It carries the source kind ([`Record::source`], and its label,
//! which is also the id's prefix), the author taken from the target rather than from the payload, the
//! target's handle exactly as it was registered ([`Record::target_handle`]) beside the cleaned form
//! ([`Author::handle`]), the body as text, an optional publication time, an optional location, media
//! and labels. Every list in it is in the payload's order.
//!
//! # Read-only is a type, not a flag
//!
//! [`Access`] has one variant, [`Access::ReadOnly`], so a record cannot be built that claims
//! otherwise and `is_writable` is `false` for every record that exists. The reference carried a
//! boolean `is_shadow` beside a backend enum, which is a pair of fields that can disagree; here
//! there is nothing to disagree with.
//!
//! # The handle rule
//!
//! [`Target::clean_handle`] trims surrounding whitespace and removes **one** leading `@`. A
//! `name@instance` handle is otherwise unchanged, because the instance is part of the identity.
//! `@@name` keeps its second `@`, and a handle of nothing but `@` cleans to the empty string. The
//! registered handle is what a record carries, so the two forms cannot be confused: cleaning is
//! presentation and joining, registering is identity.
//!
//! # The no-follow allow-list
//!
//! [`Action`] declares two reads, `read-public` and `ingest`, and [`guard::check`] refuses every
//! other name. A name is ASCII case-folded and otherwise taken as written, so `INGEST` is `ingest`
//! and ` ingest` is not; surrounding whitespace is significant, and a padded spelling is refused
//! rather than repaired. The refusal codes are `empty_action` and `action_not_declared`. This is the
//! inverse of the reference's denylist of four forbidden names, which allowed `post`, `like`,
//! `reply`, `follow ` and every name nobody had listed yet: a denylist is a list of the mistakes
//! somebody already made.
//!
//! # Configuration is the caller's, and its absence is not a default
//!
//! Every location template and the embed type a public record must name arrive in [`Config`]. With
//! no template and no location in the payload, a record's [`Record::url`] is `None`: this crate
//! invents no host, and the reference's hardcoded public hosts are gone. A config that declares
//! nothing is a valid config, and [`Config::empty`] is what a parser uses when a caller passes one.
//!
//! # Ordering, stated once
//!
//! - [`ingest_posts`] keeps the payload order and drops the payloads a parser refused, so the
//!   caller's pagination order survives.
//! - [`Registry::list`] returns active targets sorted by creation time and then by id, never by
//!   insertion order.
//! - Attachments, tags and hashtags keep the order the payload wrote them in.
//! - No hash map is iterated to produce an observable list. The registry's map is ordered, and its
//!   listing is sorted by fields.
//!
//! # Where this port differs from the reference
//!
//! Each difference is one of the story's named gotchas, is recorded with both answers in
//! `tests/vectors/reference.json`, and has a test.
//!
//! 1. **The feed id is stable.** The reference's `abs(hash(guid)) % 10^10` is salted per process, so
//!    the same item got a new id after every restart and dedupe was impossible. [`feed::stable_key`]
//!    uses the guid verbatim when it is a stable token and a documented FNV-1a 64-bit digest of it
//!    otherwise.
//! 2. **No clock, and the dead fallback is fixed.** The reference fell back to the wall clock for a
//!    missing or unreadable time, and decided whether to try its second date grammar by comparing a
//!    parsed value to the clock, which never matched. [`Timestamp::parse`] tries its grammars in a
//!    stated order, each judged on its own result, and an unreadable time stays `None`; the
//!    observation time is an argument to [`ingest_posts`].
//! 3. **The action check is an allow-list.** See above.
//! 4. **No hardcoded hosts.** Every canonical location is a [`Template`] the caller declares, the
//!    federated fallback names no instance, and an absent template means an absent location.
//! 5. **Markup is flattened by a scanner.** [`text::extract`] respects quoted attribute values,
//!    drops script and style bodies, handles comments and declarations, decodes entities once, and
//!    drops the tail of a construct that never closes. The reference's `<[^>]+>` did none of that.
//! 6. **Target ids and creation times are the caller's.** The reference minted a random id and
//!    stamped the wall clock; here both are fields a caller fills, and a registry refuses an empty
//!    or duplicate id instead of silently replacing a row.
//! 7. **A listing has a stated total order.** Creation time, then id - not the reference's insertion
//!    order.
//! 8. **A sync is reported, not stamped.** [`ingest_posts`] returns an [`Observation`] and mutates
//!    nothing, so a page that yielded nothing says so.
//!
//! The behaviour that is *not* a difference, and is worth stating because it looks like one: the
//! image embed type a public record must name is compared exactly, as the reference compared it, but
//! the identifier arrives from the caller rather than being compiled in.
//!
//! # Example
//!
//! ```
//! use shadow_ingest::{
//!     Config, Media, Payload, Source, SyndicationItem, Target, Timestamp, ingest_posts,
//! };
//!
//! let target = Target {
//!     id: "wt-1".to_owned(),
//!     user_id: 7,
//!     platform: Source::Syndication,
//!     handle: " @watched".to_owned(),
//!     display_name: None,
//!     avatar_url: None,
//!     endpoint_url: None,
//!     tags: Vec::new(),
//!     channel_ids: Vec::new(),
//!     created_at: Timestamp::from_unix_seconds(0),
//!     is_active: true,
//! };
//! let item = SyndicationItem {
//!     id_str: Some("100"),
//!     full_text: Some("a public item"),
//!     created_at: Some("2026-03-15T12:00:00Z"),
//!     extended_media: &[Media {
//!         id: Some("m1"),
//!         url: Some("https://cdn.example/a.jpg"),
//!         ..Media::default()
//!     }],
//!     ..SyndicationItem::default()
//! };
//! let page = [Payload::Syndication(item)];
//! let ingested = ingest_posts(
//!     &target,
//!     &page,
//!     Timestamp::from_unix_seconds(1_800_000_000),
//!     &Config::empty(),
//! );
//! assert_eq!(ingested.records.len(), 1);
//! let record = &ingested.records[0];
//! assert_eq!(record.id, "syndication-100");
//! assert!(!record.is_writable());
//! assert_eq!(record.target_handle, " @watched");
//! assert_eq!(record.author.handle, "watched");
//! assert_eq!(record.url, None, "no template means no invented host");
//! assert_eq!(ingested.observation.dropped, 0);
//! ```

#![deny(missing_docs)]

pub mod config;
pub mod federated;
pub mod feed;
pub mod guard;
pub mod ingest;
pub mod public_record;
pub mod record;
pub mod registry;
pub mod shapes;
pub mod syndication;
pub mod target;
pub mod text;
pub mod timestamp;

pub use config::{Config, ConfigError, Template};
pub use federated::parse as parse_federated_status;
pub use feed::parse as parse_feed_item;
pub use guard::{Action, Refusal, check};
pub use ingest::{Ingested, Observation, Payload, ingest_posts};
pub use public_record::parse as parse_public_record;
pub use record::{Access, Attachment, Author, MediaType, Record, Source, Tag};
pub use registry::{Filter, Registry, RegistryError};
pub use shapes::{
    EmbedImage, Enclosure, FederatedStatus, FeedItem, Media, PublicRecord, RecordBody,
    SyndicationItem,
};
pub use syndication::parse as parse_syndication_item;
pub use target::Target;
pub use text::{Text, extract, strip_html};
pub use timestamp::Timestamp;
