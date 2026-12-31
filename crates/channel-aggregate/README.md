# channel-aggregate

Several feeds read as one timeline. Each feed is a `ChannelSource` with its own filters, its own
bridge and its own declared policy for what happens when that bridge is not well. `Timeline` merges
what the sources contribute into one order; `DispatchPlan` resolves where the channel writes
outward. Both are values built from arguments, and nothing in the crate reads the world.

## Inputs and outputs

A source is `ChannelSource::new(SourceId, Name, SourceType, OnUnavailable, RoutePolicy)`, chained
with `.through(BridgeId)` and `.filtered_by(Filters)`. A channel is `Channel::new(ChannelId, Name,
sources)`. A post is `Post::new(PostId, Backend, Author, body, Instant)`, chained with `.through`
and `.with_tags`. Health is a `HealthSnapshot` of `BridgeReport` readings the caller took.

`Timeline::aggregate(&channel, &snapshot, &posts)` returns a `Timeline`: `entries()` gives `Entry`
values carrying their annotations, `omissions()` gives one `Omission` per dropped source, and `len()`
counts entries. `channel.dispatch(&snapshot)` returns a `DispatchPlan` whose `routes()` are
`Route::Direct`, `Route::Fallback` or `Route::Refused`, alongside `excluded()` and `warnings()`.

## Refusal codes

| code | meaning |
|---|---|
| `malformed_identifier` | a channel, source, bridge, backend, post, tag, author or community token is not an identifier |
| `malformed_text` | a name, title, body, url or note is not text this crate will carry |
| `duplicate_source` | a channel declares two sources under one identifier |
| `duplicate_measurement` | a health snapshot reports one bridge twice, so its state is ambiguous |

## Seams the caller supplies

There is no trait in this crate, and that is the design: every fact about the world is a value the
caller produced. Posts arrive already normalised, a bridge's health is a reading the caller took,
and every instant is an `Instant` argument. No socket, file, process, environment variable or clock
is reachable, so no call can block, and an unmeasured bridge is a named state rather than a healthy
one - it takes the offline path through both the read and the write side.

## Example

```rust
use channel_aggregate::{
    Author, Backend, BridgeId, Channel, ChannelId, ChannelSource, Filters, HealthSnapshot,
    Instant, Name, OnUnavailable, Post, PostId, Refusal, Route, RoutePolicy, SourceId,
    SourceType, Tag, Timeline,
};

fn main() -> Result<(), Refusal> {
let source = ChannelSource::new(
    SourceId::parse("feed-a")?,
    Name::parse("Feed A")?,
    SourceType::Federated,
    OnUnavailable::Annotate,
    RoutePolicy::Refuse,
)
.through(BridgeId::parse("bridge-a")?)
.filtered_by(Filters::none().tagging(vec![Tag::parse("ops")?]));

let channel = Channel::new(
    ChannelId::parse("ch-ops")?,
    Name::parse("Ops")?,
    vec![source],
)?;

let post = Post::new(
    PostId::parse("p-1")?,
    Backend::parse("microblog")?,
    Author::parse("ana@node-a")?,
    "deploy finished",
    Instant::from_seconds(1_774_000_800),
)?
.through(BridgeId::parse("bridge-a")?)
.with_tags(vec![Tag::parse("ops")?]);

// No reading for bridge-a: unmeasured, so annotated rather than trusted.
let snapshot = HealthSnapshot::empty();
let timeline = Timeline::aggregate(&channel, &snapshot, &[post]);
assert_eq!(timeline.len(), 1);
assert!(timeline.entries()[0].is_annotated());

// On the write path the same absence refuses the dispatch instead of addressing it.
let plan = channel.dispatch(&snapshot);
assert!(matches!(plan.routes()[0], Route::Refused { .. }));
Ok(())
}
```
