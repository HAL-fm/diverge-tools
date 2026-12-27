//! Shared test support: the recorded vectors, the one test config, and the shape a comparison uses.
//!
//! `tests/vectors/reference.json` was produced by running the reference implementation over the same
//! inputs. Each case carries the typed `input`, the reference's answer as `reference`, and - only
//! where this crate answers differently - `port` with the reason. A test that compares against
//! `reference` alone is therefore a test that would fail if the port quietly agreed with a bug.

#![allow(dead_code)]

use std::path::PathBuf;

use feed_normalize::{
    Account, AggregatedPost, AggregatorAuthor, AggregatorRules, Attachment, Bridge, BridgeEntry,
    BridgeRule, ChatEvent, ChatMedia, ChatRules, Config, Counts, Epistemic, EpistemicRules,
    EpistemicThresholds, HandleShape, MediaKindRule, MediaRef, MediaType, Post, PostView, Status,
    StatusMedia, StatusTag, aggregator, chat, microblog,
};
use serde_json::{Value, json};

fn load(name: &str) -> Value {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/vectors")
        .join(name);
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    serde_json::from_str(&text).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}

/// The recorded vectors.
pub fn vectors() -> Value {
    load("reference.json")
}

/// The one configuration the vectors were recorded against.
///
/// Every value in it is a caller's declaration: this is what a deployment looks like, written down,
/// and the crate carries none of it.
pub fn config() -> Config {
    Config {
        aggregator: AggregatorRules {
            community_prefix: Some("!".to_owned()),
            mention_url_template: Some("https://{host}/u/{user}".to_owned()),
            epistemic: EpistemicRules {
                crystallized_tags: vec!["crystallized".to_owned()],
                graduated_tags: vec!["graduated".to_owned()],
                graduation_markers: vec!["urn:example:".to_owned()],
                thresholds: Some(EpistemicThresholds::default()),
            },
        },
        chat: ChatRules {
            bridges: vec![
                BridgeEntry {
                    label: "microblog".to_owned(),
                    shape: HandleShape::AccountAtHost,
                },
                BridgeEntry {
                    label: "chat".to_owned(),
                    shape: HandleShape::Labelled {
                        scheme: "chat".to_owned(),
                    },
                },
                BridgeEntry {
                    label: "phone".to_owned(),
                    shape: HandleShape::AccountAtHost,
                },
                BridgeEntry {
                    label: "agent".to_owned(),
                    shape: HandleShape::Agent {
                        label: "Agent".to_owned(),
                    },
                },
            ],
            bridge_rules: vec![
                BridgeRule::Room {
                    marker: "agent-traces".to_owned(),
                    label: "agent".to_owned(),
                },
                BridgeRule::Sender {
                    prefix: "_agent_".to_owned(),
                    label: "agent".to_owned(),
                },
                BridgeRule::Sender {
                    prefix: "_micro_".to_owned(),
                    label: "microblog".to_owned(),
                },
                BridgeRule::Sender {
                    prefix: "micro_".to_owned(),
                    label: "microblog".to_owned(),
                },
                BridgeRule::Event {
                    prefix: "social.".to_owned(),
                    label: "microblog".to_owned(),
                },
                BridgeRule::Sender {
                    prefix: "_chat_".to_owned(),
                    label: "chat".to_owned(),
                },
                BridgeRule::Sender {
                    prefix: "_phone_".to_owned(),
                    label: "phone".to_owned(),
                },
            ],
            homeservers: vec!["example.com".to_owned()],
            message_kinds: vec!["note".to_owned()],
            post_kinds: vec!["social.post".to_owned(), "social.repost".to_owned()],
            text_message_types: vec!["text".to_owned()],
            media_kinds: vec![
                MediaKindRule {
                    message_type: "video".to_owned(),
                    media: MediaType::Video,
                },
                MediaKindRule {
                    message_type: "audio".to_owned(),
                    media: MediaType::Audio,
                },
                MediaKindRule {
                    message_type: "file".to_owned(),
                    media: MediaType::Link,
                },
            ],
            pointer_prefixes: vec!["attachment://".to_owned()],
            venue_prefix: Some("chat:".to_owned()),
        },
    }
}

/// A field that is present and not null.
pub fn field<'a>(value: &'a Value, key: &str) -> Option<&'a Value> {
    value.get(key).filter(|entry| !entry.is_null())
}

/// A string field.
pub fn text<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    field(value, key).and_then(Value::as_str)
}

/// An integer field.
pub fn number(value: &Value, key: &str) -> Option<i64> {
    field(value, key).and_then(Value::as_i64)
}

/// A small integer field.
pub fn small(value: &Value, key: &str) -> Option<u32> {
    number(value, key).and_then(|value| u32::try_from(value).ok())
}

/// An array field as a slice of values.
pub fn items<'a>(value: &'a Value, key: &str) -> &'a [Value] {
    field(value, key)
        .and_then(Value::as_array)
        .map_or(&[][..], Vec::as_slice)
}

/// An array of strings.
pub fn strings(value: &Value, key: &str) -> Vec<String> {
    items(value, key)
        .iter()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect()
}

/// Map one microblog case exactly as a caller would.
pub fn map_status(value: &Value) -> Option<Post> {
    let media = items(value, "media")
        .iter()
        .map(|entry| StatusMedia {
            id: text(entry, "id"),
            kind: text(entry, "kind"),
            url: text(entry, "url"),
            preview_url: text(entry, "preview_url"),
            description: text(entry, "description"),
            width: small(entry, "width"),
            height: small(entry, "height"),
            blurhash: text(entry, "blurhash"),
        })
        .collect::<Vec<StatusMedia<'_>>>();
    let tags = items(value, "tags")
        .iter()
        .map(|entry| StatusTag {
            name: text(entry, "name"),
            url: text(entry, "url"),
        })
        .collect::<Vec<StatusTag<'_>>>();
    let author = field(value, "author").map(|author| Account {
        handle: text(author, "handle"),
        display_name: text(author, "display_name"),
    });
    let status = Status {
        id: text(value, "id"),
        author,
        created_at: text(value, "created_at"),
        content: text(value, "content"),
        url: text(value, "url"),
        uri: text(value, "uri"),
        media: &media,
        tags: &tags,
        in_reply_to: text(value, "in_reply_to"),
        visibility: text(value, "visibility"),
    };
    microblog::parse_status(&status)
}

/// Map a whole microblog page, preserving the order the cases are written in.
pub fn map_statuses(values: &[Value]) -> Vec<Post> {
    let media = values
        .iter()
        .map(|value| {
            items(value, "media")
                .iter()
                .map(|entry| StatusMedia {
                    id: text(entry, "id"),
                    kind: text(entry, "kind"),
                    url: text(entry, "url"),
                    preview_url: text(entry, "preview_url"),
                    description: text(entry, "description"),
                    width: small(entry, "width"),
                    height: small(entry, "height"),
                    blurhash: text(entry, "blurhash"),
                })
                .collect::<Vec<StatusMedia<'_>>>()
        })
        .collect::<Vec<Vec<StatusMedia<'_>>>>();
    let tags = values
        .iter()
        .map(|value| {
            items(value, "tags")
                .iter()
                .map(|entry| StatusTag {
                    name: text(entry, "name"),
                    url: text(entry, "url"),
                })
                .collect::<Vec<StatusTag<'_>>>()
        })
        .collect::<Vec<Vec<StatusTag<'_>>>>();
    let page = values
        .iter()
        .enumerate()
        .map(|(index, value)| Status {
            id: text(value, "id"),
            author: field(value, "author").map(|author| Account {
                handle: text(author, "handle"),
                display_name: text(author, "display_name"),
            }),
            created_at: text(value, "created_at"),
            content: text(value, "content"),
            url: text(value, "url"),
            uri: text(value, "uri"),
            media: &media[index],
            tags: &tags[index],
            in_reply_to: text(value, "in_reply_to"),
            visibility: text(value, "visibility"),
        })
        .collect::<Vec<Status<'_>>>();
    microblog::parse_statuses(&page)
}

/// Map one aggregator case exactly as a caller would.
pub fn map_view(value: &Value, config: &Config) -> Option<Post> {
    let post = field(value, "post").unwrap_or(&Value::Null);
    let names = strings(post, "tags");
    let borrowed = names.iter().map(String::as_str).collect::<Vec<&str>>();
    let counts = field(value, "counts").map(|counts| Counts {
        score: number(counts, "score"),
        upvotes: number(counts, "upvotes"),
        downvotes: number(counts, "downvotes"),
        comments: number(counts, "comments"),
    });
    let thumbnail = field(value, "thumbnail").map(|thumbnail| MediaRef {
        url: text(thumbnail, "url"),
        alt: text(thumbnail, "alt"),
        width: small(thumbnail, "width"),
        height: small(thumbnail, "height"),
    });
    let view = PostView {
        post: AggregatedPost {
            id: text(post, "id"),
            title: text(post, "title"),
            body: text(post, "body"),
            url: text(post, "url"),
            link: text(post, "link"),
            published: text(post, "published"),
            updated: text(post, "updated"),
            tags: &borrowed,
        },
        author: field(value, "author").map(|author| AggregatorAuthor {
            actor: text(author, "actor"),
            display_name: text(author, "display_name"),
            name: text(author, "name"),
            bot: field(author, "bot")
                .and_then(Value::as_bool)
                .unwrap_or(false),
        }),
        community_title: text(value, "community_title"),
        counts,
        thumbnail,
        embed_url: text(value, "embed_url"),
        reply_to_post: text(value, "reply_to_post"),
    };
    aggregator::parse_post(&view, config)
}

/// Map one chat case exactly as a caller would.
pub fn map_event(value: &Value, room: &str, config: &Config) -> Option<Post> {
    let names = strings(value, "tags");
    let borrowed = names.iter().map(String::as_str).collect::<Vec<&str>>();
    let media = field(value, "media").map(|media| ChatMedia {
        url: text(media, "url"),
        mimetype: text(media, "mimetype"),
        width: small(media, "width"),
        height: small(media, "height"),
        blurhash: text(media, "blurhash"),
    });
    let event = ChatEvent {
        id: text(value, "id"),
        kind: text(value, "kind"),
        sender: text(value, "sender"),
        timestamp_ms: number(value, "timestamp_ms"),
        message_type: text(value, "message_type"),
        body: text(value, "body"),
        post_text: text(value, "post_text"),
        external_url: text(value, "external_url"),
        source_url: text(value, "source_url"),
        reply_to: text(value, "reply_to"),
        tags: &borrowed,
        media,
    };
    chat::parse_event(&event, room, None, config)
}

/// The recorded shape of one record, in the reference's own vocabulary.
///
/// The two implementations are compared as documents rather than as structs, because the point of
/// the exercise is that two independent implementations can disagree about a value.
pub fn shape(post: Option<&Post>) -> Value {
    let Some(post) = post else {
        return Value::Null;
    };
    json!({
        "id": post.id,
        "author_handle": post.author.handle,
        "author_display_name": post.author.display_name,
        "content": post.content,
        "title": post.title,
        "created_at": post.created_at.to_rfc3339(),
        "updated_at": post.updated_at.map(|value| value.to_rfc3339()),
        "url": post.url,
        "evidence_url": post.evidence_url,
        "community": post.community,
        "in_reply_to": post.in_reply_to,
        "attachments": post.attachments.iter().map(attachment_shape).collect::<Vec<Value>>(),
        "tags": post.tags.iter().map(|tag| json!({"name": tag.name, "url": tag.url})).collect::<Vec<Value>>(),
        "score": post.score,
        "upvotes": post.upvotes,
        "downvotes": post.downvotes,
        "comments": post.comments,
        "is_agent": post.is_agent,
        "epistemic": post.epistemic.map(epistemic_name),
        "graduated_ref": post.graduated_ref,
        "bridge": match &post.author.bridge {
            Bridge::Native => "native".to_owned(),
            Bridge::Bridged { label } => label.clone(),
        },
    })
}

fn attachment_shape(attachment: &Attachment) -> Value {
    json!({
        "type": match attachment.media {
            MediaType::Image => "image",
            MediaType::Video => "video",
            MediaType::Audio => "audio",
            MediaType::Link => "link",
            MediaType::Unknown => "unknown",
        },
        "url": attachment.url,
        "alt": attachment.alt,
        "remote_id": attachment.remote_id,
        "width": attachment.width,
        "height": attachment.height,
        "blurhash": attachment.blurhash,
    })
}

fn epistemic_name(state: Epistemic) -> &'static str {
    match state {
        Epistemic::Hypothesis => "hypothesis",
        Epistemic::Contested => "contested",
        Epistemic::Corroborated => "corroborated",
        Epistemic::Crystallized => "crystallized",
    }
}

/// Compare one case against the recorded answer, or against the recorded divergence.
///
/// A case that carries `port` also has to carry a `note`, and the two answers have to actually
/// differ: a divergence recorded as an agreement is a lie in the evidence, so it fails here.
pub fn check(name: &str, case: &Value, post: Option<&Post>) {
    let actual = shape(post);
    if let Some(expected) = case.get("port") {
        assert!(
            text(case, "note").is_some(),
            "{name}: a recorded divergence needs a reason on the same line"
        );
        assert_ne!(
            expected, &case["reference"],
            "{name}: recorded as a divergence but the two answers agree"
        );
        assert_eq!(
            &actual, expected,
            "{name}: the port does not match its record"
        );
    } else {
        assert_eq!(
            &actual, &case["reference"],
            "{name}: the port does not match the reference"
        );
    }
}
