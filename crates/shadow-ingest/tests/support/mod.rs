//! Shared test support: the recorded vectors, the shapes an adapter produces, and the comparison.
//!
//! `tests/vectors/reference.json` was produced by running the reference implementation over the same
//! inputs, with the four product labels it hardcodes substituted for the generic roles this port
//! uses before the module was imported. Each case carries the payload an adapter would flatten, the
//! reference's answer, and - only where this crate answers differently - `port` with the reason. A
//! test that compares against `reference` alone is therefore a test that would fail if the port
//! quietly agreed with a bug.
//!
//! The flatteners here are the adapter this crate deliberately does not ship: they decide which JSON
//! key becomes which field, and nothing else. Precedence between two fields is the crate's.

#![allow(dead_code)]

use std::path::PathBuf;

use serde_json::{Value, json};
use shadow_ingest::{
    Config, EmbedImage, Enclosure, FederatedStatus, FeedItem, Media, PublicRecord, Record,
    RecordBody, Source, SyndicationItem, Target, Template, Timestamp, parse_federated_status,
    parse_feed_item, parse_public_record, parse_syndication_item,
};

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

/// The configuration the vectors were recorded against, read from the file so it cannot drift.
pub fn config() -> Config {
    let section = &vectors()["config"];
    Config {
        syndication_url: template(section, "syndication_url"),
        federated_url: template(section, "federated_url"),
        public_record_url: template(section, "public_record_url"),
        feed_placeholder: template(section, "feed_placeholder"),
        image_embed_kind: section["image_embed_kind"].as_str().map(str::to_owned),
    }
}

fn template(section: &Value, key: &str) -> Option<Template> {
    section[key]
        .as_str()
        .map(|raw| Template::parse(raw).expect("a recorded template is not empty"))
}

/// A target a test builds by hand, with every optional field absent.
pub fn target(id: &str, platform: Source, handle: &str) -> Target {
    Target {
        id: id.to_owned(),
        user_id: 1,
        platform,
        handle: handle.to_owned(),
        display_name: None,
        avatar_url: None,
        endpoint_url: None,
        tags: Vec::new(),
        channel_ids: Vec::new(),
        created_at: Timestamp::from_unix_seconds(0),
        is_active: true,
    }
}

/// One of the targets the vectors were recorded against.
pub fn recorded_target(name: &str) -> Target {
    let section = &vectors()["targets"][name];
    let platform = section["platform"]
        .as_str()
        .and_then(Source::from_label)
        .unwrap_or_else(|| panic!("{name}: a declared platform"));
    Target {
        id: text(section, "id").unwrap_or_default().to_owned(),
        user_id: section["user_id"].as_u64().unwrap_or(0),
        platform,
        handle: text(section, "handle").unwrap_or_default().to_owned(),
        display_name: text(section, "display_name").map(str::to_owned),
        avatar_url: None,
        endpoint_url: text(section, "endpoint_url").map(str::to_owned),
        tags: Vec::new(),
        channel_ids: Vec::new(),
        created_at: Timestamp::from_unix_seconds(0),
        is_active: true,
    }
}

fn text<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

fn pointer<'a>(value: &'a Value, path: &str) -> Option<&'a str> {
    value.pointer(path).and_then(Value::as_str)
}

/// Which two keys a media entry's locations are read from.
#[derive(Clone, Copy)]
enum MediaShape {
    /// The syndication shape: a secure location and a plain-http copy of it.
    Syndication,
    /// The federated shape: a full-size location and a preview.
    Federated,
}

fn media<'a>(value: Option<&'a Value>, shape: MediaShape) -> Vec<Media<'a>> {
    let Some(entries) = value.and_then(Value::as_array) else {
        return Vec::new();
    };
    entries
        .iter()
        .map(|entry| Media {
            id: text(entry, "id_str").or_else(|| text(entry, "id")),
            url: match shape {
                MediaShape::Syndication => text(entry, "media_url_https"),
                MediaShape::Federated => text(entry, "url"),
            },
            alternate_url: match shape {
                MediaShape::Syndication => text(entry, "media_url"),
                MediaShape::Federated => text(entry, "preview_url"),
            },
            kind: text(entry, "type"),
            alt: text(entry, "ext_alt_text").or_else(|| text(entry, "description")),
        })
        .collect()
}

fn labels<'a>(value: Option<&'a Value>, key: &str) -> Vec<Option<&'a str>> {
    let Some(entries) = value.and_then(Value::as_array) else {
        return Vec::new();
    };
    entries.iter().map(|entry| text(entry, key)).collect()
}

/// Flatten a syndication item and parse it.
pub fn map_syndication(input: &Value, target: &Target, config: &Config) -> Option<Record> {
    let extended = media(
        input.pointer("/extended_entities/media"),
        MediaShape::Syndication,
    );
    let plain = media(input.pointer("/entities/media"), MediaShape::Syndication);
    let hashtags = labels(input.pointer("/entities/hashtags"), "text");
    let item = SyndicationItem {
        id_str: text(input, "id_str"),
        id: text(input, "id"),
        full_text: text(input, "full_text"),
        text: text(input, "text"),
        created_at: text(input, "created_at"),
        url: text(input, "url"),
        extended_media: &extended,
        media: &plain,
        hashtags: &hashtags,
    };
    parse_syndication_item(&item, target, config)
}

/// Flatten a federated status and parse it.
pub fn map_federated(input: &Value, target: &Target, config: &Config) -> Option<Record> {
    let media = media(input.pointer("/media_attachments"), MediaShape::Federated);
    let tags = labels(input.pointer("/tags"), "name");
    let status = FederatedStatus {
        id: text(input, "id"),
        content: text(input, "content"),
        created_at: text(input, "created_at"),
        url: text(input, "url"),
        media: &media,
        tags: &tags,
    };
    parse_federated_status(&status, target, config)
}

fn embed_images<'a>(value: Option<&'a Value>) -> Vec<EmbedImage<'a>> {
    let Some(entries) = value.and_then(Value::as_array) else {
        return Vec::new();
    };
    entries
        .iter()
        .map(|entry| EmbedImage {
            thumb: text(entry, "thumb"),
            blob_link: pointer(entry, "/image/ref/$link"),
            alt: text(entry, "alt"),
        })
        .collect()
}

/// Flatten a public record and parse it.
pub fn map_public_record(input: &Value, target: &Target, config: &Config) -> Option<Record> {
    let value_images = embed_images(input.pointer("/value/embed/images"));
    let own_images = embed_images(input.pointer("/embed/images"));
    let value = input.get("value").map(|value| RecordBody {
        text: text(value, "text"),
        created_at: text(value, "createdAt"),
        embed_kind: pointer(value, "/embed/$type"),
        images: &value_images,
    });
    let record = PublicRecord {
        uri: text(input, "uri"),
        cid: text(input, "cid"),
        value,
        record: RecordBody {
            text: text(input, "text"),
            created_at: text(input, "createdAt"),
            embed_kind: pointer(input, "/embed/$type"),
            images: &own_images,
        },
    };
    parse_public_record(&record, target, config)
}

/// Flatten a feed item and parse it.
pub fn map_feed(input: &Value, target: &Target, config: &Config) -> Option<Record> {
    let enclosure = input.get("enclosure").map(|entry| Enclosure {
        url: text(entry, "url"),
        mime: text(entry, "type"),
    });
    let item = FeedItem {
        guid: text(input, "guid"),
        id: text(input, "id"),
        link: text(input, "link"),
        title: text(input, "title"),
        description: text(input, "description"),
        summary: text(input, "summary"),
        content: text(input, "content"),
        pub_date: text(input, "pubDate"),
        published: text(input, "published"),
        updated: text(input, "updated"),
        enclosure,
    };
    parse_feed_item(&item, target, config)
}

/// A record as the vectors record one.
pub fn render(record: &Record) -> Value {
    json!({
        "id": record.id,
        "source": record.source_label(),
        "read_only": !record.is_writable(),
        "author_handle": record.author.handle,
        "author_display_name": record.author.display_name,
        "target_handle": record.target_handle,
        "content": record.content,
        "created_at": record.created_at.map(|stamp| stamp.to_rfc3339()),
        "url": record.url,
        "attachments": record
            .attachments
            .iter()
            .map(|attachment| json!({
                "media": attachment.media.label(),
                "url": attachment.url,
                "alt": attachment.alt,
                "remote_id": attachment.remote_id,
            }))
            .collect::<Vec<Value>>(),
        "tags": record.tags.iter().map(|tag| json!(tag.name)).collect::<Vec<Value>>(),
    })
}

/// The answer a case expects: the reference's, with the recorded divergence applied over it.
pub fn expected(case: &Value) -> Value {
    match case.get("port") {
        Some(port) => merge(&case["reference"], port),
        None => case["reference"].clone(),
    }
}

fn merge(base: &Value, overrides: &Value) -> Value {
    let mut merged = base.as_object().cloned().unwrap_or_default();
    for (key, value) in overrides.as_object().cloned().unwrap_or_default() {
        merged.insert(key, value);
    }
    Value::Object(merged)
}

/// Compare one case's record against the vectors, and check the divergence is real.
pub fn check(name: &str, case: &Value, actual: Option<Record>) {
    let rendered = actual.as_ref().map_or(Value::Null, render);
    assert_eq!(rendered, expected(case), "{name}");
    if case.get("port").is_some() {
        assert!(
            case.get("note").and_then(Value::as_str).is_some(),
            "{name}: a divergence needs a reason"
        );
        assert_ne!(
            expected(case),
            case["reference"],
            "{name}: recorded twice but not divergent"
        );
    }
}

/// The named cases of a section, as (name, case) pairs in file order.
pub fn cases(section: &Value) -> Vec<(String, Value)> {
    section
        .as_object()
        .unwrap_or_else(|| panic!("a case map"))
        .iter()
        .map(|(name, case)| (name.clone(), case.clone()))
        .collect()
}
