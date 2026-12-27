//! Three source shapes mapped into one canonical post record, and the parts that are dangerous:
//! text out of untrusted HTML, counts out of a page of reactions, and identities out of a bridged
//! handle.
//!
//! A microblog status, a link-aggregator post view and a chat room event have almost nothing in
//! common, and a timeline needs them to. This crate is the mapping and nothing else: no HTTP, no
//! client, no writer, no cache, no clock. Every input is a typed struct the caller's adapter fills
//! from a payload it already read, and every output is a [`Post`]. That is also why there are no
//! runtime dependencies: there is no JSON here to parse, because the shape a deployment sees is the
//! adapter's business and not this crate's.
//!
//! # The three mappers
//!
//! | module | input | what it does |
//! |---|---|---|
//! | [`microblog`] | [`microblog::Status`] | body HTML to text, attachments, author, timestamp, visibility |
//! | [`aggregator`] | [`aggregator::PostView`] | title, body, community, counts, and a lifecycle state derived by rule |
//! | [`chat`] | [`chat::ChatEvent`] | messages, post-style events, ghost-user handles, bridge origin, tags |
//!
//! Plus two things that are not a fourth source: [`reaction::apply_reactions`] merges annotation
//! events onto the records they name, and [`chat::parse_event`] reports which bridge a sender
//! belongs to when it maps one.
//!
//! # Configuration is the caller's, and its absence is not a default
//!
//! Ghost-user prefixes, homeservers, room markers, bridge labels, event kinds, the labels that mean
//! a claim is settled, and the counts that separate contested from corroborated are all facts about
//! one deployment. They arrive in [`Config`]. This crate ships no prefix, no homeserver, no room id
//! and no threshold. A mapper with no config uses [`Config::empty`], and then:
//!
//! - microblog statuses map unchanged, because they need nothing;
//! - link-aggregator posts map their ids, bodies, attachments and counts, but no community from a
//!   tag, no mention link, and **no lifecycle state** - `epistemic` is `None`, not a guess;
//! - chat room events are **all refused**, because no event kind is declared to map;
//! - every sender is [`Bridge::Native`] with an unchanged local part, and `local` is `None`.
//!
//! # Text extraction is a boundary, not a formatter
//!
//! [`text::strip_html`] is fed content written by strangers. It removes tags with a scanner that
//! respects quoted attribute values, drops script and style bodies, neutralises a construct that
//! never closes, and decodes entities once. It is **not** a sanitizer for re-publication: what comes
//! back is text that may contain `<`, `&` and quotes, and a caller that renders it as HTML must
//! escape it first. [`text`] says exactly what is and is not guaranteed, and
//! `tests/strip_html.rs` is the hostile shapes it is held to.
//!
//! # The lifecycle rule
//!
//! [`aggregator::classify`], in order: a settled label or a graduation marker in the body is
//! [`Epistemic::Crystallized`], and the marker's identifier is kept as `graduated_ref`; any downvote
//! with as many downvotes as upvotes, or enough replies at a low enough score, is
//! [`Epistemic::Contested`]; a high enough score, or enough upvotes with no downvote, is
//! [`Epistemic::Corroborated`]; everything else is [`Epistemic::Hypothesis`]. The four counts that
//! decide the middle three are [`config::EpistemicThresholds`], declared by the caller.
//!
//! # Reactions roll up to one answer
//!
//! [`reaction::apply_reactions`] counts annotation events per key and target, ignores anything that
//! is not an annotation, has no key or names a record that is not there, and sorts each record's keys
//! by byte order. Two arrivals of the same page give the same counts *and* the same rendered line.
//! A duplicate annotation counts twice, which is what the reference did and what the shape supports.
//! A favourite is an annotation with whatever key the caller gives it, so one roll-up serves both
//! shapes and the page of records is never reordered.
//!
//! # Ordering, stated once
//!
//! - [`microblog::parse_statuses`], [`aggregator::parse_posts`] and [`chat::parse_events`] keep the
//!   page order they were given and drop the records they refused. Nothing is re-sorted, so the
//!   caller's pagination order survives the mapping.
//! - Every list a mapper produces from its input - attachments, tags, reactions - keeps the order it
//!   was written in, except that reactions are sorted by key after a roll-up.
//! - Nothing in this crate iterates a hash map. The one map used for counting is ordered, and every
//!   list that leaves the crate has a stated order.
//!
//! # Where this port differs from the reference
//!
//! Each difference is deliberate, is recorded with both answers in `tests/vectors/reference.json`,
//! and has a test. The reference was three adapters over live payloads, written as nowhere-trusted
//! text and constants; this crate is one record shape and a config.
//!
//! 1. **Text extraction is a scanner, not a bracket expression.** The reference's `<[^>]+>` let the
//!    rest of a tag through when an attribute value held `>`, and printed script and style bodies as
//!    if they were prose. Both are dropped here, and an unterminated construct drops the tail rather
//!    than printing what follows it.
//! 2. **Entities are decoded once.** `&amp;lt;` is `&lt;` here and was `<` there: the reference
//!    replaced each entity over the whole string in turn, so an entity it had just produced was
//!    decoded again.
//! 3. **A record with no location has `url: None`.** The reference wrote the empty string, which is
//!    indistinguishable from a source that meant to publish an empty link.
//! 4. **A chat event with no id is refused.** The reference accepted `""`, which cannot be deduped,
//!    replied to or reacted to - and then built a canonical location ending in a bare `/`.
//! 5. **Every deployment fact is data.** The reference hardcoded five bridge protocol names, their
//!    ghost prefixes, one room id, a homeserver in a writer default, a mention-link template, a
//!    community tag prefix, an `urn:`-style graduation prefix, and four epistemic thresholds. All of
//!    it is [`Config`] here, and the config is empty until a caller fills it.
//! 6. **A lifecycle state is not invented.** With no thresholds declared the state is `None`; the
//!    reference always had four constants to apply.
//! 7. **Two timestamp shapes the reference accepted are refused**: an ISO week date, and an hour of
//!    24, which the reference silently rolled into the next day. The sources emit neither, and a
//!    calendar week is not an instant this crate is willing to guess at.
//! 8. **A chat attachment's kind is stated, not implied.** The reference's precedence - a message
//!    type before a MIME type - is kept, but the message types are declared, and the one pathological
//!    case where the reference's two arms interleaved differently (a file message carrying an audio
//!    MIME type) is a link here. [`chat`] states the precedence.
//! 9. **Reaction order is sorted.** The reference's dictionary order was arrival order, so the same
//!    counts printed two ways.
//! 10. **There are no writers, clients or probes.** The reference also shipped a transport layer; a
//!     tool here declares its seams in its own crate and takes an implementation, so none of it
//!     belongs in a mapper.
//!
//! The one behaviour that is *not* a difference, and is worth stating because it looks like one: a
//! status with no body, no media and no labels is still a record here, and a media entry with no
//! location is still skipped rather than fatal. That is what the reference did.
//!
//! # Example
//!
//! ```
//! use feed_normalize::{Config, Epistemic, Status, microblog};
//!
//! let status = Status {
//!     id: Some("110"),
//!     created_at: Some("2026-09-29T12:00:00Z"),
//!     content: Some("<p>first <b>post</b></p>"),
//!     url: Some("https://social.example/@alice/110"),
//!     ..Status::default()
//! };
//! let post = microblog::parse_status(&status).ok_or("a status with an id and a time maps")?;
//! assert_eq!(post.content, "first post");
//! assert_eq!(post.created_at.to_rfc3339(), "2026-09-29T12:00:00+00:00");
//! assert_eq!(post.epistemic, None);
//! // A status is never classified: the lifecycle rule is the aggregator's.
//! assert_ne!(Some(Epistemic::Hypothesis), post.epistemic);
//! assert!(Config::empty().is_empty());
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

#![deny(missing_docs)]

pub mod aggregator;
pub mod chat;
pub mod config;
pub mod microblog;
pub mod reaction;
pub mod record;
pub mod text;
pub mod time;

pub use aggregator::{
    AggregatedPost, AggregatorAuthor, Counts, MediaRef, PostView, parse_post, parse_posts,
};
pub use chat::{ChatEvent, ChatMedia, parse_event, parse_events};
pub use config::{
    AggregatorRules, BridgeEntry, BridgeRule, ChatRules, Config, ConfigError, EpistemicRules,
    EpistemicThresholds, HandleShape, MediaKindRule,
};
pub use microblog::{Account, Status, StatusMedia, StatusTag, parse_attachment, parse_status};
pub use reaction::{ReactionEvent, apply_reactions, roll_up};
pub use record::{Attachment, Author, Bridge, Epistemic, MediaType, Origin, Post, Reaction, Tag};
pub use text::{Text, extract, strip_html};
pub use time::Timestamp;
