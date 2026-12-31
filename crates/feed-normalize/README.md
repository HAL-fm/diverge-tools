# feed-normalize

Maps three source shapes - a microblog status, a link-aggregator post view and a chat room event -
into one canonical post record, and handles the parts that are dangerous: text out of untrusted
HTML, counts out of a page of reactions, and identities out of a bridged handle. No HTTP, no client,
no writer, no cache, no clock.

## Inputs and outputs

- `microblog::parse_status(&Status) -> Option<Post>` and `parse_statuses(&[Status]) -> Vec<Post>`. A
  status needs no configuration.
- `aggregator::parse_post(&PostView, &Config) -> Option<Post>` and `parse_posts`.
- `chat::parse_event(&ChatEvent, room: &str, display_name: Option<&str>, &Config) -> Option<Post>`
  and `parse_events`.
- `reaction::apply_reactions(&mut [Post], &[ReactionEvent])` merges annotation events onto the
  records they name; `text::strip_html(&str) -> String` is the extraction boundary and is not a
  sanitizer for re-publication.
- `Config::validate() -> Result<(), ConfigError>` checks a declaration before it is used.

`Post` is the one output: `id`, `origin`, `author`, `title`, `content` (plain text), `created_at`,
`updated_at`, `url`, `evidence_url`, `attachments`, `tags`, `community`, `in_reply_to`, `reactions`,
`visibility`, `score`, `upvotes`, `downvotes`, `comments`, `is_agent`, `epistemic` and
`graduated_ref`. A mapper answers `None` for a record it refuses; the page order of the rest is
kept.

## Refusal codes

| code | what it means |
|---|---|
| `empty_pattern` | a pattern, label or name that is present but empty, so it can never match |
| `unknown_bridge` | a bridge rule names a label the bridge table does not declare |
| `duplicate_bridge` | two bridge entries share a label, so that label's shape is ambiguous |

Those are the codes `Config::validate` returns. A record is refused by answering `None` rather than
by a code, because an adapter that drops twenty of a thousand records is expected to keep the other
nine hundred and eighty in the order they arrived.

## Seams the caller supplies

- `Config` - every deployment fact: ghost-user prefixes, homeservers, room markers, bridge labels,
  event kinds, the labels that mean a claim is settled, and the four epistemic thresholds. The crate
  ships none of them.
- The source payloads, as typed structs the caller's adapter fills. There is no JSON here to parse.
- The timestamp parser takes text and refuses what it cannot read; no clock is read.

`Config::empty()` is legal and is not a default. With it, chat events are all refused because no
event kind is declared to map, and an aggregator post gets `epistemic: None` rather than a guess.

## Example

```rust
use feed_normalize::{Config, Epistemic, Status, microblog};

let status = Status {
    id: Some("110"),
    created_at: Some("2026-09-29T12:00:00Z"),
    content: Some("<p>first <b>post</b></p>"),
    url: Some("https://social.example/@alice/110"),
    ..Status::default()
};
let post = microblog::parse_status(&status).ok_or("a status with an id and a time maps")?;
assert_eq!(post.content, "first post");
assert_eq!(post.created_at.to_rfc3339(), "2026-09-29T12:00:00+00:00");
assert_eq!(post.epistemic, None);
// A status is never classified: the lifecycle rule is the aggregator's.
assert_ne!(Some(Epistemic::Hypothesis), post.epistemic);
assert!(Config::empty().is_empty());
Ok::<(), Box<dyn std::error::Error>>(())
```
