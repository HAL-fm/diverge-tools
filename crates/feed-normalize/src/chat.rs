//! Chat room events in, canonical records out: messages, post-style events, and bridged users.
//!
//! A room event is the shape with the most deployment in it. A user who is really a user of another
//! service arrives as a *ghost*: a local part that encodes the remote identity after a prefix this
//! crate must not know (`_something_alice_example.social`). A room may belong to a bridge. An event
//! kind may be a newer post-style kind rather than a message. All of that is declared in
//! [`ChatRules`], and none of it is guessed here.
//!
//! # The order of decisions
//!
//! 1. **Is this a kind this deployment maps?** It must be one of [`ChatRules::message_kinds`] or
//!    [`ChatRules::post_kinds`]; anything else is `None`. This is the reference's allowed-kind set,
//!    with the set poured out of the source and into the caller's hands.
//! 2. **Is there a timestamp?** No timestamp is `None`: a record with no time cannot be placed in a
//!    timeline.
//! 3. **Is there text or an attachment?** Neither is `None`. A message that says nothing and shows
//!    nothing is not a record.
//! 4. **Which bridge?** The first rule in declaration order that matches, whether by room, sender
//!    prefix or event-kind prefix. That order is the priority order, and it is the caller's: the
//!    reference's own order is what the shipped test config declares, not something in this crate.
//! 5. **What is the handle?** The matched sender prefix is removed, then the bridge's
//!    [`HandleShape`] decodes the rest: an account-at-host split, a labelled remote id, an agent
//!    display fallback, or nothing at all.
//!
//! # Text and attachments
//!
//! A stated message type is text only when [`ChatRules::text_message_types`] lists it; any other
//! stated type has no body text, which is the reference's rule and the reason a location message
//! does not become a record with a coordinate string as its body. A post-style kind whose text is
//! still empty falls back to its own text field.
//!
//! An attachment needs a location: either the event states one, or the body names one with a
//! declared pointer prefix. Its kind comes from a declared message-type rule first, then from the
//! MIME type (video, then audio), then image. That precedence is stated because the reference's was
//! implicit; it differed in exactly one pathological case, a file message carrying an audio MIME
//! type, where the reference reported audio and this crate reports a link. The MIME type is kept as
//! the attachment's description, and the location as its remote id, so the source can still resolve
//! what it is.
//!
//! # Ordering
//!
//! [`parse_events`] preserves the order it was given, with refused events deleted. Tags keep the
//! order they were written in: the event's own labels first, then the hashtags found in the text,
//! each first spelling kept and later spellings that differ only in case dropped.

use crate::config::{BridgeRule, ChatRules, Config, HandleShape};
use crate::microblog::present;
use crate::record::{Attachment, Author, Bridge, MediaType, Origin, Post, Tag};
use crate::time::Timestamp;

/// One room event, as the adapter read it out of the source's payload.
///
/// The relation that says an event answers another is flattened into [`Self::reply_to`] by the
/// adapter, because there are several shapes for it and none of them is this crate's business.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ChatEvent<'a> {
    /// The source's identifier for the event.
    pub id: Option<&'a str>,
    /// The event kind.
    pub kind: Option<&'a str>,
    /// The sender, in the transport's own encoded form.
    pub sender: Option<&'a str>,
    /// When it happened, in milliseconds since the epoch.
    pub timestamp_ms: Option<i64>,
    /// The message type the event states, when it states one.
    pub message_type: Option<&'a str>,
    /// The message body.
    pub body: Option<&'a str>,
    /// The text a post-style event carries when the body is empty.
    pub post_text: Option<&'a str>,
    /// The permalink the bridge supplied for the original object.
    pub external_url: Option<&'a str>,
    /// Any other permalink the event carries.
    pub source_url: Option<&'a str>,
    /// The id of the event this one answers.
    pub reply_to: Option<&'a str>,
    /// The labels the event carries.
    pub tags: &'a [&'a str],
    /// The media the event states, when it states any.
    pub media: Option<ChatMedia<'a>>,
}

/// The media one event states.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ChatMedia<'a> {
    /// Where the object is.
    pub url: Option<&'a str>,
    /// The MIME type.
    pub mimetype: Option<&'a str>,
    /// Width in pixels.
    pub width: Option<u32>,
    /// Height in pixels.
    pub height: Option<u32>,
    /// The placeholder gradient, when the source supplied one.
    pub blurhash: Option<&'a str>,
}

/// Map one room event, or refuse it with `None`.
///
/// `room` is the room the event was read from, and `display_name` is a name the caller resolved for
/// the sender from room state, if it resolved one.
#[must_use]
pub fn parse_event(
    event: &ChatEvent<'_>,
    room: &str,
    display_name: Option<&str>,
    config: &Config,
) -> Option<Post> {
    let rules = &config.chat;
    let kind = event.kind?;
    let is_post_style = rules.post_kinds.iter().any(|declared| declared == kind);
    if !is_post_style && !rules.message_kinds.iter().any(|declared| declared == kind) {
        return None;
    }

    let created_at = Timestamp::from_unix_millis(event.timestamp_ms?);
    let id = present(event.id)?;

    let mut text = body_text(event, rules);
    if text.is_empty() && is_post_style {
        text = present(event.post_text)
            .map(str::trim)
            .unwrap_or("")
            .to_owned();
    }

    let attachments = attachments(event, rules);
    if text.is_empty() && attachments.is_empty() {
        return None;
    }

    let sender = event.sender.unwrap_or("");
    let matched = detect(sender, room, kind, rules);
    let author = author_of(sender, display_name, matched, rules);

    let mut tags: Vec<Tag> = Vec::new();
    let mut seen: Vec<String> = Vec::new();
    for name in event.tags {
        let Some(name) = present(Some(*name)) else {
            continue;
        };
        let folded = name.to_lowercase();
        if !seen.contains(&folded) {
            seen.push(folded);
            tags.push(Tag {
                name: name.to_owned(),
                url: None,
            });
        }
    }
    for hashtag in hashtags(&text) {
        let folded = hashtag.to_lowercase();
        if !seen.contains(&folded) {
            seen.push(folded);
            tags.push(Tag {
                name: hashtag,
                url: None,
            });
        }
    }

    let url = present(event.external_url)
        .or_else(|| present(event.source_url))
        .map(str::to_owned)
        .or_else(|| {
            rules
                .venue_prefix
                .as_ref()
                .map(|prefix| format!("{prefix}room/{room}/{id}"))
        });

    Some(Post {
        id: id.to_owned(),
        origin: Origin::Chat,
        author,
        title: None,
        content: text,
        created_at,
        updated_at: None,
        url,
        evidence_url: None,
        attachments,
        tags,
        community: present(Some(room)).map(str::to_owned),
        in_reply_to: present(event.reply_to).map(str::to_owned),
        reactions: Vec::new(),
        visibility: None,
        score: 0,
        upvotes: 0,
        downvotes: 0,
        comments: 0,
        is_agent: false,
        epistemic: None,
        graduated_ref: None,
    })
}

/// Map a page of events, dropping the ones [`parse_event`] refused and preserving page order.
#[must_use]
pub fn parse_events(events: &[ChatEvent<'_>], room: &str, config: &Config) -> Vec<Post> {
    events
        .iter()
        .filter_map(|event| parse_event(event, room, None, config))
        .collect()
}

/// The bridge a sender, room and kind belong to, by the first declared rule that matches.
///
/// A rule's label is reported as written. Because the shape of a handle is looked up by label, a rule
/// that names a label the bridge table does not declare still matches and yields a verbatim handle;
/// [`Config::validate`] is where a caller finds that out.
struct Matched<'a> {
    label: &'a str,
    strip: Option<&'a str>,
}

fn detect<'a>(sender: &str, room: &str, kind: &str, rules: &'a ChatRules) -> Option<Matched<'a>> {
    for rule in &rules.bridge_rules {
        match rule {
            BridgeRule::Room { marker, label } if room == marker => {
                return Some(Matched { label, strip: None });
            }
            BridgeRule::Sender { prefix, label }
                if local_part(sender).starts_with(prefix.as_str()) =>
            {
                return Some(Matched {
                    label,
                    strip: Some(prefix),
                });
            }
            BridgeRule::Event { prefix, label } if kind.starts_with(prefix.as_str()) => {
                return Some(Matched { label, strip: None });
            }
            _ => {}
        }
    }
    None
}

/// The local part of a sender: everything after the leading `@`es, before the first colon.
fn local_part(sender: &str) -> &str {
    sender
        .trim_start_matches('@')
        .split(':')
        .next()
        .unwrap_or("")
}

/// The homeserver a sender belongs to, when the sender states one.
fn sender_homeserver(sender: &str) -> Option<&str> {
    sender
        .trim_start_matches('@')
        .split_once(':')
        .map(|(_, host)| host)
        .filter(|host| !host.is_empty())
}

fn author_of(
    sender: &str,
    display_name: Option<&str>,
    matched: Option<Matched<'_>>,
    rules: &ChatRules,
) -> Author {
    let local = matched
        .as_ref()
        .and_then(|matched| matched.strip)
        .map_or_else(
            || local_part(sender),
            |prefix| {
                local_part(sender)
                    .strip_prefix(prefix)
                    .unwrap_or_else(|| local_part(sender))
            },
        );

    let shape = matched.as_ref().and_then(|matched| {
        rules
            .bridges
            .iter()
            .find(|bridge| bridge.label == matched.label)
            .map(|bridge| &bridge.shape)
    });

    let (handle, agent) = match shape {
        None | Some(HandleShape::Verbatim) => (local.to_owned(), None),
        Some(HandleShape::AccountAtHost) if local.starts_with('+') => (local.to_owned(), None),
        Some(HandleShape::AccountAtHost) => match local.rsplit_once('_') {
            Some((user, host)) if !user.is_empty() && !host.is_empty() => {
                (format!("{user}@{host}"), None)
            }
            _ => (local.to_owned(), None),
        },
        Some(HandleShape::Labelled { scheme }) => (format!("{scheme}:{local}"), None),
        Some(HandleShape::Agent { label }) => {
            (local.to_owned(), Some(format!("{label} [{local}]")))
        }
    };

    let display_name = present(display_name)
        .map(str::to_owned)
        .or(agent)
        .unwrap_or_else(|| handle.clone());

    let homeserver = sender_homeserver(sender).map(str::to_owned);
    let local_sender = if rules.homeservers.is_empty() {
        None
    } else {
        Some(homeserver.as_ref().is_some_and(|host| {
            rules
                .homeservers
                .iter()
                .any(|declared| declared.eq_ignore_ascii_case(host))
        }))
    };

    let bridge = matched.map_or(Bridge::Native, |matched| {
        crate::config::bridge_named(matched.label)
    });

    Author {
        handle,
        display_name,
        bridge,
        homeserver,
        local: local_sender,
    }
}

/// The event's text: its body when the stated message type is a text type, nothing otherwise.
fn body_text(event: &ChatEvent<'_>, rules: &ChatRules) -> String {
    match event.message_type {
        Some(kind)
            if !rules
                .text_message_types
                .iter()
                .any(|declared| declared == kind) =>
        {
            String::new()
        }
        _ => present(event.body).map(str::trim).unwrap_or("").to_owned(),
    }
}

/// The attachments one event carries: at most one, the way the reference read them.
fn attachments(event: &ChatEvent<'_>, rules: &ChatRules) -> Vec<Attachment> {
    let stated = event.media.and_then(|media| present(media.url));
    let Some(url) = stated.or_else(|| pointer_in(event.body.unwrap_or(""), rules)) else {
        return Vec::new();
    };
    let mimetype = event.media.and_then(|media| present(media.mimetype));
    let media = media_type(event.message_type, mimetype, rules);
    vec![Attachment {
        media,
        url: url.to_owned(),
        alt: mimetype.map(str::to_owned),
        remote_id: Some(url.to_owned()),
        width: event.media.and_then(|media| media.width),
        height: event.media.and_then(|media| media.height),
        blurhash: event
            .media
            .and_then(|media| present(media.blurhash))
            .map(str::to_owned),
    }]
}

/// The kind of an attachment: a declared message-type rule first, then the MIME type, then image.
fn media_type(message_type: Option<&str>, mimetype: Option<&str>, rules: &ChatRules) -> MediaType {
    if let Some(kind) = message_type
        && let Some(rule) = rules
            .media_kinds
            .iter()
            .find(|rule| rule.message_type == kind)
    {
        return rule.media;
    }
    match mimetype {
        Some(mimetype) if mimetype.to_ascii_lowercase().contains("video") => MediaType::Video,
        Some(mimetype) if mimetype.to_ascii_lowercase().contains("audio") => MediaType::Audio,
        _ => MediaType::Image,
    }
}

/// The first body token that begins with a declared pointer prefix.
fn pointer_in<'a>(body: &'a str, rules: &ChatRules) -> Option<&'a str> {
    let bytes = body.as_bytes();
    let mut best: Option<usize> = None;
    for prefix in &rules.pointer_prefixes {
        if let Some(found) = body.find(prefix.as_str())
            && best.is_none_or(|position| found < position)
        {
            best = Some(found);
        }
    }
    let start = best?;
    let mut end = start;
    while end < bytes.len()
        && !bytes[end].is_ascii_whitespace()
        && bytes[end] != b'"'
        && bytes[end] != b'\''
    {
        end += 1;
    }
    Some(&body[start..end])
}

/// Every hashtag in the text, in the order they appear, with repeats dropped case-insensitively.
fn hashtags(text: &str) -> Vec<String> {
    let bytes = text.as_bytes();
    let mut found: Vec<String> = Vec::new();
    let mut at = 0_usize;
    while at < bytes.len() {
        if bytes[at] != b'#' {
            at += 1;
            continue;
        }
        let start = at + 1;
        let mut end = start;
        while end < bytes.len()
            && (bytes[end].is_ascii_alphanumeric() || bytes[end] == b'_' || bytes[end] == b'-')
        {
            end += 1;
        }
        if end > start {
            let tag = &text[start..end];
            if !found
                .iter()
                .any(|seen| seen.to_lowercase() == tag.to_lowercase())
            {
                found.push(tag.to_owned());
            }
            at = end;
        } else {
            at += 1;
        }
    }
    found
}
