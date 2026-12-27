//! Compound channel timeline aggregation over caller-supplied sources, and outbound dispatch
//! routing over caller-supplied health.
//!
//! A channel is several feeds read as one timeline: a federated feed, a read-only follow, a trace of
//! an agent's steps, a linear stream. Each is a [`ChannelSource`], each selects its own posts, and
//! each declares what the channel does when the bridge in front of it is not well. [`Timeline`]
//! merges what they contribute into one order; [`DispatchPlan`] resolves where the channel writes
//! outward. Both are values, built from arguments, with nothing read from the world.
//!
//! ```
//! use channel_aggregate::{
//!     Author, Backend, BridgeId, Channel, ChannelId, ChannelSource, Filters, HealthSnapshot,
//!     Instant, Name, OnUnavailable, Post, PostId, Refusal, Route, RoutePolicy, SourceId,
//!     SourceType, Tag, Timeline,
//! };
//!
//! # fn main() -> Result<(), Refusal> {
//! let source = ChannelSource::new(
//!     SourceId::parse("feed-a")?,
//!     Name::parse("Feed A")?,
//!     SourceType::Federated,
//!     OnUnavailable::Annotate,
//!     RoutePolicy::Refuse,
//! )
//! .through(BridgeId::parse("bridge-a")?)
//! .filtered_by(Filters::none().tagging(vec![Tag::parse("ops")?]));
//!
//! let channel = Channel::new(
//!     ChannelId::parse("ch-ops")?,
//!     Name::parse("Ops")?,
//!     vec![source],
//! )?;
//!
//! let post = Post::new(
//!     PostId::parse("p-1")?,
//!     Backend::parse("microblog")?,
//!     Author::parse("ana@node-a")?,
//!     "deploy finished",
//!     Instant::from_seconds(1_774_000_800),
//! )?
//! .through(BridgeId::parse("bridge-a")?)
//! .with_tags(vec![Tag::parse("ops")?]);
//!
//! // No reading for bridge-a: unmeasured, so annotated rather than trusted.
//! let snapshot = HealthSnapshot::empty();
//! let timeline = Timeline::aggregate(&channel, &snapshot, &[post]);
//! assert_eq!(timeline.len(), 1);
//! assert!(timeline.entries()[0].is_annotated());
//!
//! // On the write path the same absence refuses the dispatch instead of addressing it.
//! let plan = channel.dispatch(&snapshot);
//! assert!(matches!(plan.routes()[0], Route::Refused { .. }));
//! # Ok(())
//! # }
//! ```
//!
//! # The four per-source filters
//!
//! A source contributes a post when the post is in its scope and passes its filters. Filters are the
//! source's, never a channel-wide switch: two sources in one channel select two different
//! intersections, which is what makes a compound channel worth having.
//!
//! | filter | declared with | selects |
//! |---|---|---|
//! | tag | [`Filters::tagging`] | a post carrying at least one of the tags, ignoring ASCII case |
//! | score | [`Filters::scoring_at_least`] | a post whose score is at least the value |
//! | epistemic | [`Filters::asserting`] | a post whose asserted state is one of them |
//! | bots only | [`Filters::bots_only`] | a post whose author is a bot |
//!
//! An absent filter narrows nothing. So does an empty list: a declared empty tag list or epistemic
//! list has never meant "select nothing", and reading it that way would quietly empty a source.
//! Scope is separate and exact: the source's backend, bridge and community, each declared or absent.
//!
//! A [`SourceType::Stream`] source contributes no post: it is a linear feed, and the reference's
//! aggregation had no arm for it. It is a source a channel can declare and read the health of, and
//! the health summary and the dispatch plan both name it rather than counting it or dropping it.
//!
//! # Health is a snapshot, and unmeasured is not healthy
//!
//! [`HealthSnapshot`] is a list of readings the caller took. This crate probes nothing: no socket, no
//! file, no clock, no environment. A bridge the snapshot does not mention is
//! [`BridgeState::Unmeasured`], which is a named state and not an absent one, and it takes **the same
//! path as offline** - dropped or annotated on the read path, rerouted or refused on the write path,
//! whichever the source declared. Treating "nobody measured it" as "it is fine" is the failure this
//! layer exists to prevent: a bridge panel that never reported looks exactly like a fleet of green
//! bridges, and only one of those is a reason to trust a timeline. `tests/health.rs` and
//! `tests/dispatch.rs` exercise that arm directly.
//!
//! # Offline and degraded are the source's policy to declare
//!
//! | the reading | [`OnUnavailable::Drop`] | [`OnUnavailable::Annotate`] |
//! |---|---|---|
//! | healthy | the posts | the posts, unannotated |
//! | degraded | dropped, with an [`Omission`] | the posts, annotated |
//! | offline | dropped, with an [`Omission`] | the posts, annotated |
//! | unmeasured | dropped, with an [`Omission`] | the posts, annotated |
//!
//! The annotation says what was wrong - the state, the bridge, and the reading's own note, or the
//! sentence saying no note was supplied - because an annotation that says only "degraded" leaves a
//! reader unable to tell a slow bridge from one that answered garbage. A drop is not silent either:
//! the timeline carries one [`Omission`] per dropped source, and reprints it.
//!
//! # One post from two sources, and which copy wins
//!
//! The merge key is `(backend, id)`, so the same post arriving through two sources is one entry. The
//! winner is stated:
//!
//! 1. more of the optional parts present, then more tags, then a longer body;
//! 2. on a tie in all three, the copy whose canonical rendering sorts lower, byte order.
//!
//! Never "whichever the loop met first". The entry still names every source that carried it, and
//! carries every annotation any of them contributed, so a losing copy never loses the fact that
//! another source saw the post or that a bridge was unwell.
//!
//! # The sort, and its tie-break
//!
//! Newest first by `published_at`, then by `(backend, id)` ascending. The key is unique inside a
//! timeline, so no pair of entries is left unordered and the sort's stability is never consulted.
//! The reference sorted by instant alone and kept insertion order for ties, which made the order of
//! two simultaneous posts an accident of source order; here the accident is named and replaced.
//!
//! # Determinism, proved by permutation
//!
//! Every output - the entries, every rendering, and the dispatch plan - is a function of the *sets*
//! of sources, posts and readings, and never of the order they were assembled in. `tests/determinism.rs`
//! proves it rather than asserting it: it enumerates every permutation of a four-source channel
//! (twenty-four) and every permutation of a four-post pool (twenty-four), aggregates all 576
//! combinations, and compares every timeline, every rendering and every plan to the first.
//!
//! # Values from the reference
//!
//! `tests/vectors/reference.json` is a case table driven through the source implementation by a
//! script kept outside this repository, recording what the reference did and what this crate does
//! with the same inputs. Rows where the two differ say why. The behaviour this port keeps, and that
//! the vectors pin, includes: the four filters and their exact comparisons (a score equal to the
//! threshold passes, because the reference used a strict less-than); the backend, bridge and
//! community scope; newest-first ordering; and degraded delivery on the write path with a warning.
//!
//! # Stricter than the reference, and why
//!
//! 1. **An unmeasured bridge is not healthy.** The reference asked a prober that had no reading for
//!    a bridge, got "unknown", and neither dropped, annotated nor rerouted: the posts were kept with
//!    no caveat and the dispatch was addressed to the bridge with status `healthy`. Here unknown is
//!    [`BridgeState::Unmeasured`] and takes the offline path.
//! 2. **Dedupe prefers the more complete copy, not the first.** The reference's merge kept the first
//!    occurrence by `(backend, id)`, which made the survivor a function of source order. A sparse
//!    copy winning over a complete one is a loss of data, and the first-arriving copy winning is a
//!    loss of determinism.
//! 3. **The sort tie is broken by key.** Two posts at the same instant were ordered by whichever the
//!    reference's stable sort saw first, which was source order and then pool order.
//! 4. **A refusal replaces a warning on the write path.** The reference emitted "delivery may fail"
//!    and routed anyway when no fallback applied. A route that is not delivered is refused here,
//!    with a code, so a caller cannot mistake a warning for a delivery.
//! 5. **Every source is accounted for.** Stream and inactive sources are excluded with a reason
//!    instead of being skipped silently, and the plan states that routes plus exclusions equal the
//!    channel's declaration.
//! 6. **Nothing is mutated.** The reference wrote `bridge_status` into the post's own metadata map,
//!    so a post shared by two sources carried one source's warning into the other's contribution, and
//!    the caller's value changed under it. Here the annotation lives on the entry.
//! 7. **A source is dropped as a whole, not post by post.** The reference's drop flag was global,
//!    and its shadow and trace arms did not honour it at all. Here the policy is the source's and one
//!    code path applies it to every kind.
//!
//! # Not ported, and why
//!
//! - **The platform enums and their names.** Backends, bridges and communities are tokens the caller
//!   declares, so a deployment that is not the one this was ported from uses the same crate without
//!   a public crate naming a product.
//! - **Stream metadata, stream service names and the trace-event converter.** They are the
//!   reference's ingestion clients: they read a platform's shape and produce a post. A post arrives
//!   here already normalised, and the source kind is a label.
//! - **The prober, the shadow registry and the manager's CRUD.** They are side effects and storage.
//!   The reading is supplied, the posts are supplied, and a channel is a value.
//! - **The in-memory channel map.** It made the channel a thing with identity over time; a channel
//!   here is a declaration, and the caller owns whatever holds it.
//!
//! # Purity
//!
//! No environment variable, file, socket, process, command or clock, and no `unsafe`. No `unwrap`,
//! `expect`, `panic!`, `unreachable!`, `todo!` or `unimplemented!` in `src/`: a value that cannot be
//! produced is a [`Refusal`], never a default and never a crash. That is what lets the same tests run
//! under emulated `aarch64` with no network and no fixtures.

#![deny(missing_docs)]

mod channel;
mod dispatch;
mod health;
mod instant;
mod post;
mod refusal;
mod source;
mod timeline;
mod token;

pub use channel::Channel;
pub use dispatch::{DispatchPlan, Exclusion, Route, RouteRefusal, Target, Warning};
pub use health::{BridgeReport, BridgeState, ChannelHealthSummary, HealthSnapshot, HealthStatus};
pub use instant::Instant;
pub use post::{DedupeKey, Epistemic, Post};
pub use refusal::Refusal;
pub use source::{ChannelSource, Filters, OnUnavailable, RoutePolicy, SourceType};
pub use timeline::{Annotation, Entry, Omission, Timeline};
pub use token::{
    Author, Backend, BridgeId, ChannelId, Community, MAX_CONTENT_LEN, MAX_IDENTIFIER_LEN,
    MAX_NAME_LEN, MAX_URL_LEN, Name, PostId, SourceId, Tag,
};
