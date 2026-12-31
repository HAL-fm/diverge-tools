# shadow-ingest

Read-only ingestion of public payloads from watched targets. A watched target is never followed,
subscribed to or written to, and nothing this crate produces links the watcher to it. That invariant is
structural rather than promised: there is no writer, no client, no socket and no clock, `ingest_posts`
takes the target behind a shared reference, and a record's access is a type with one inhabitant.

## Inputs and outputs

- `Target` is what is watched: id, owner, `Source` (the payload shape), the handle exactly as it was
  registered, and the creation time. `Target::clean_handle` trims whitespace and removes one leading
  `@`, which is presentation; the registered handle is identity.
- One parser per payload shape, each `(&shape, &Target, &Config) -> Option<Record>`:
  `parse_syndication_item`, `parse_federated_status`, `parse_public_record`, `parse_feed_item`.
- `Payload::Syndication(item)`, `::FederatedStatus`, `::PublicRecord`, `::FeedItem` wraps one payload;
  `ingest_posts(&Target, &[Payload], observed_at: Timestamp, &Config) -> Ingested`.
- `Ingested` carries `records: Vec<Record>` in payload order and an `observation: Observation` saying
  what the sync did: the target id, the source, the instant supplied, how many payloads arrived and how
  many were `dropped`.
- `Record` is the shared shape: `source`, `id`, `author: Author`, `target_handle` beside the cleaned
  `author.handle`, `body`, `published_at`, `location`, media, tags and labels.
  `is_writable()` is false for every record that exists, and `Access` has exactly one variant.
- `guard::check(name) -> Result<Action, Refusal>` is the allow-list of declared reads, and
  `Registry` holds targets with `add`, `remove`, `list(Filter)` sorted by creation time then id.
- `text::extract` and `text::strip_html` flatten markup: quoted attribute values are respected, script
  and style bodies dropped, entities decoded once, and the tail of an unclosed construct dropped.

## Refusal codes

| code | raised by | what it means |
|---|---|---|
| `empty_action` | `guard::check` | the action name is empty or nothing but whitespace |
| `action_not_declared` | `guard::check` | the name is not one of the declared reads, `read-public` or `ingest`; a padded spelling lands here too |
| `empty_template` | `ConfigError` | a location template was declared empty |
| `empty_id` | `RegistryError` | a target needs an id to be addressed by |
| `duplicate_id` | `RegistryError` | a target with this id is already registered, so nothing is silently replaced |

`guard::check` is an allow-list, not a denylist: a name this crate has not declared is not a read, and
a read is the only thing a shadow target permits. A parser answers `None` for a payload it cannot key
(no id, no content id), and `ingest_posts` counts it in `Observation::dropped` rather than inventing a
record or a code for it.

## Seams the caller supplies

There is no trait. Four things are injected instead, and each is one of the reference's ambient
readings: the `Config` with its location templates and the embed type a public record must name, the
target with its id and creation time, the observation instant, and the payloads themselves.

Fetching a payload is an adapter outside the crate, which is what keeps the invariant structural: the
crate cannot call a target because it has no client to call it with. A config that declares nothing is
a valid config and means no location is invented, so a record's `url` is `None` rather than a host the
library chose.

## Example

This is the crate's own doctest, verbatim.

```rust
use shadow_ingest::{
    Config, Media, Payload, Source, SyndicationItem, Target, Timestamp, ingest_posts,
};

let target = Target {
    id: "wt-1".to_owned(),
    user_id: 7,
    platform: Source::Syndication,
    handle: " @watched".to_owned(),
    display_name: None,
    avatar_url: None,
    endpoint_url: None,
    tags: Vec::new(),
    channel_ids: Vec::new(),
    created_at: Timestamp::from_unix_seconds(0),
    is_active: true,
};
let item = SyndicationItem {
    id_str: Some("100"),
    full_text: Some("a public item"),
    created_at: Some("2026-03-15T12:00:00Z"),
    extended_media: &[Media {
        id: Some("m1"),
        url: Some("https://cdn.example/a.jpg"),
        ..Media::default()
    }],
    ..SyndicationItem::default()
};
let page = [Payload::Syndication(item)];
let ingested = ingest_posts(
    &target,
    &page,
    Timestamp::from_unix_seconds(1_800_000_000),
    &Config::empty(),
);
assert_eq!(ingested.records.len(), 1);
let record = &ingested.records[0];
assert_eq!(record.id, "syndication-100");
assert!(!record.is_writable());
assert_eq!(record.target_handle, " @watched");
assert_eq!(record.author.handle, "watched");
assert_eq!(record.url, None, "no template means no invented host");
assert_eq!(ingested.observation.dropped, 0);
```
