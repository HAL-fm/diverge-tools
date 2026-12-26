//! What a payload contains, how a body is fitted, and what a caller reads when one target fails.
//!
//! These tests use bodies whose length is written out in the test, so the arithmetic of the
//! truncation rule is checked rather than approximated.

use naming_profile::Profile;
use post_model::{Attachment, Contract, Post, PostKind, Rules, Submission, Tag};

use crosspost_normalize::{Capability, Dispatch, Normalizer, Requirement, Table, TargetPlan};

const AT: &str = "2026-12-26T10:00:00Z";
const EDITED: &str = "2026-12-26T11:00:00Z";
const NEWS: &str = "urn:example:chat.example:channel:news";
const FEED: &str = "urn:example:feed.example:timeline:main";
const MIRROR: &str = "urn:example:mirror.example:channel:archive";
const LOUD: &str = "urn:example:social.example:timeline:loud";
const TIGHT: &str = "urn:example:micro.example:timeline:tight";

fn normalizer() -> Normalizer {
    Normalizer::for_estate("example").expect("the default profile declares subject")
}

fn rules() -> Rules {
    Rules::new(
        Profile::default_profile_for_estate("example").expect("an estate name"),
        Contract::default(),
    )
    .expect("the default profile declares subject")
}

fn body() -> &'static str {
    "A body that fits everywhere it is offered."
}

fn post() -> Post {
    Post::new(
        &rules(),
        "forum.example",
        "abc123",
        PostKind::Announcement,
        body(),
        AT,
    )
    .expect("a well-formed post")
}

fn submission() -> Submission {
    Submission::new(&rules(), post(), Vec::new()).expect("a submission with no outcomes yet")
}

fn submission_of(post: Post) -> Submission {
    Submission::new(&rules(), post, Vec::new()).expect("a submission with no outcomes yet")
}

fn table(entries: Vec<Capability>) -> Table {
    Table::new(entries, &normalizer()).expect("a valid table")
}

fn plan_of<'a>(dispatch: &'a Dispatch, target: &str) -> &'a TargetPlan {
    dispatch.plan(target).expect("the table named this target")
}

fn payload_of<'a>(dispatch: &'a Dispatch, target: &str) -> &'a crosspost_normalize::Payload {
    plan_of(dispatch, target).payload().expect("a payload")
}

#[test]
fn a_payload_carries_the_post_it_was_planned_from() {
    let addressed = post()
        .with_title("A title")
        .with_author("diverge:participant:ada")
        .with_tag(Tag::new("news").in_vocabulary("topic"))
        .with_attachment(
            Attachment::new(format!("artifact://sha256/{}", "a".repeat(64)), "image/png")
                .with_description("A diagram")
                .with_size(512),
        )
        .in_reply_to("forum.example:previous")
        .edited_at(EDITED);
    let source = submission_of(addressed.clone());
    let dispatch = table(vec![Capability::new(NEWS)])
        .plan(&source)
        .expect("a plan");
    let payload = payload_of(&dispatch, NEWS);

    assert_eq!(payload.schema, crosspost_normalize::PAYLOAD_SCHEMA);
    assert_eq!(payload.target, NEWS);
    assert_eq!(payload.subject, addressed.subject);
    assert_eq!(payload.dedupe_key, addressed.dedupe_key());
    assert_eq!(payload.source, addressed.source);
    assert_eq!(payload.kind, addressed.kind);
    assert_eq!(payload.posted_at, addressed.posted_at);
    assert_eq!(payload.edited_at.as_deref(), Some(EDITED));
    assert_eq!(payload.title.as_deref(), Some("A title"));
    assert_eq!(payload.author.as_deref(), Some("diverge:participant:ada"));
    assert_eq!(payload.tags, addressed.tags);
    assert_eq!(payload.attachments, addressed.attachments);
    assert_eq!(
        payload.in_reply_to.as_deref(),
        Some("forum.example:previous")
    );
    assert_eq!(payload.body, body());
    assert_eq!(payload.body_chars, body().chars().count());
    assert_eq!(payload.original_body_chars, payload.body_chars);
    assert!(!payload.truncated);
}

#[test]
fn a_body_that_fits_is_carried_byte_for_byte() {
    // Spaces in the middle and at the end: a normaliser that trimmed would change the post.
    let awkward = "  two  spaces  inside, and two at the end.  ";
    let mut written = post();
    written.body = awkward.to_owned();
    let dispatch = table(vec![
        Capability::new(NEWS).limited_to(awkward.chars().count()),
    ])
    .plan(&submission_of(written))
    .expect("a plan");
    let payload = payload_of(&dispatch, NEWS);
    assert_eq!(payload.body, awkward);
    assert!(!payload.truncated);
}

#[test]
fn a_body_over_the_limit_is_cut_at_its_last_space() {
    // 22 characters, a limit of 18 and a three-character marker: a budget of 15 leaves
    // "alpha beta gamm", whose last space is before "gamma", so the cut is "alpha beta".
    let mut long = post();
    long.body = "alpha beta gamma delta".to_owned();
    let dispatch = table(vec![Capability::new(NEWS).limited_to(18).truncating("...")])
        .plan(&submission_of(long))
        .expect("a plan");
    let payload = payload_of(&dispatch, NEWS);
    assert_eq!(payload.body, "alpha beta...");
    assert_eq!(payload.body.chars().count(), 13);
    assert_eq!(payload.original_body_chars, 22);
    assert!(payload.truncated);
}

#[test]
fn a_body_with_no_space_is_cut_at_the_budget() {
    let mut unbroken = post();
    unbroken.body = "abcdefghij".to_owned();
    let dispatch = table(vec![Capability::new(NEWS).limited_to(6).truncating("..")])
        .plan(&submission_of(unbroken))
        .expect("a plan");
    let payload = payload_of(&dispatch, NEWS);
    assert_eq!(payload.body, "abcd..");
    assert_eq!(payload.body.chars().count(), 6);
}

#[test]
fn a_cut_that_would_blank_the_body_keeps_the_head() {
    // The budget is four characters of a body that starts with spaces: the last space leaves an
    // empty cut, so the untrimmed head stands and the body still says something.
    let mut padded = post();
    padded.body = "   xyz".to_owned();
    let dispatch = table(vec![Capability::new(NEWS).limited_to(4).truncating("")])
        .plan(&submission_of(padded))
        .expect("a plan");
    let payload = payload_of(&dispatch, NEWS);
    assert_eq!(payload.body, "   x");
    assert_eq!(payload.body.chars().count(), 4);
    assert!(!payload.body.trim().is_empty());
}

#[test]
fn a_marker_alone_fits_a_short_budget() {
    let mut long = post();
    long.body = String::from("a long body");
    let dispatch = table(vec![Capability::new(NEWS).limited_to(4).truncating("...")])
        .plan(&submission_of(long))
        .expect("a plan");
    let payload = payload_of(&dispatch, NEWS);
    assert_eq!(payload.body, "a...");
    assert_eq!(payload.body.chars().count(), 4);
}

#[test]
fn the_limit_counts_characters_not_bytes() {
    // Five characters, six bytes: the fourth character is what a byte limit would have cut in
    // half.
    let mut wide = post();
    let wide_char = char::from(233_u8);
    wide.body = format!("ab{wide_char}cd");
    let dispatch = table(vec![Capability::new(NEWS).limited_to(4).truncating("")])
        .plan(&submission_of(wide))
        .expect("a plan");
    let payload = payload_of(&dispatch, NEWS);
    assert_eq!(payload.body.chars().count(), 4);
    assert_eq!(payload.body.len(), 5);
    assert_eq!(payload.original_body_chars, 5);
}

#[test]
fn one_bad_target_does_not_poison_the_set() {
    let dispatch = table(vec![
        Capability::new(TIGHT).limited_to(4),
        Capability::new(NEWS).limited_to(24).truncating("..."),
        Capability::new(LOUD),
        Capability::new(MIRROR).read_only(),
        Capability::new(FEED).requiring(Requirement::Title),
    ])
    .plan(&submission())
    .expect("a plan");

    assert_eq!(dispatch.len(), 5);
    assert_eq!(dispatch.ready_count(), 2);
    assert_eq!(dispatch.refused_count(), 3);
    assert!(
        !dispatch.is_complete(),
        "three targets did not get a payload"
    );

    // The set says per target which succeeded, and the refused ones say why.
    let mut refusals: Vec<(&str, &'static str)> = dispatch
        .refusals()
        .iter()
        .map(|refusal| (refusal.target(), refusal.code()))
        .collect();
    refusals.sort_unstable();
    assert_eq!(
        refusals,
        vec![
            (FEED, "missing_field"),
            (TIGHT, "body_too_long"),
            (MIRROR, "read_only"),
        ]
    );

    let mut ready: Vec<&str> = dispatch
        .payloads()
        .iter()
        .map(|payload| payload.target.as_str())
        .collect();
    ready.sort_unstable();
    assert_eq!(ready, vec![NEWS, LOUD]);

    // Every target in the table has a plan, in target order, and the order is the identifiers'.
    let targets: Vec<&str> = dispatch.plans().iter().map(TargetPlan::target).collect();
    let mut sorted = targets.clone();
    sorted.sort_unstable();
    assert_eq!(targets, sorted);
    assert_eq!(
        dispatch.plan("urn:elsewhere:chat.example:channel:nowhere"),
        None
    );
}

#[test]
fn a_refusals_message_is_readable_on_its_own() {
    let dispatch = table(vec![Capability::new(MIRROR).read_only()])
        .plan(&submission())
        .expect("a plan");
    let refusal = plan_of(&dispatch, MIRROR).refusal().expect("a refusal");
    let rendered = refusal.to_string();
    assert!(rendered.contains(MIRROR), "{rendered}");
    assert!(rendered.contains("read-only"), "{rendered}");
    assert_eq!(refusal.code(), "read_only");
    assert_eq!(refusal.target(), MIRROR);
}

#[test]
fn a_payload_renders_as_one_json_object() {
    let addressed = post()
        .with_title("A title")
        .with_tag(Tag::new("news"))
        .with_attachment(Attachment::new(
            format!("artifact://sha256/{}", "b".repeat(64)),
            "text/plain",
        ))
        .edited_at(EDITED);
    let dispatch = table(vec![Capability::new(NEWS).limited_to(20).truncating("...")])
        .plan(&submission_of(addressed))
        .expect("a plan");
    let payload = payload_of(&dispatch, NEWS);
    let rendered = payload.render();
    let parsed: serde_json::Value = serde_json::from_str(&rendered).expect("JSON");
    assert_eq!(parsed["schema"], crosspost_normalize::PAYLOAD_SCHEMA);
    assert_eq!(parsed["target"], NEWS);
    assert_eq!(parsed["body"], payload.body.as_str());
    assert_eq!(parsed["body_chars"], payload.body_chars);
    assert_eq!(parsed["truncated"], true);
    assert_eq!(parsed["title"], "A title");
    assert_eq!(parsed["author"], serde_json::Value::Null);
    assert_eq!(parsed["tags"][0]["name"], "news");
    assert_eq!(parsed["tags"][0]["vocabulary"], serde_json::Value::Null);
    assert_eq!(parsed["attachments"][0]["media_type"], "text/plain");
    assert_eq!(parsed["attachments"][0]["bytes"], serde_json::Value::Null);
    assert_eq!(parsed["in_reply_to"], serde_json::Value::Null);
    assert!(payload.body.chars().count() <= 20);
}

#[test]
fn a_dispatch_renders_one_line_per_target_in_target_order() {
    let dispatch = table(vec![
        Capability::new(MIRROR).read_only(),
        Capability::new(NEWS),
    ])
    .plan(&submission())
    .expect("a plan");
    let rendered = dispatch.render();
    let lines: Vec<&str> = rendered.lines().collect();
    assert_eq!(lines[0], crosspost_normalize::DISPATCH_SCHEMA);
    assert_eq!(lines.len(), 3);
    assert!(lines[1].starts_with(NEWS), "{:?}", lines[1]);
    assert!(lines[1].contains("ready chars="), "{:?}", lines[1]);
    assert!(lines[2].starts_with(MIRROR), "{:?}", lines[2]);
    assert!(
        lines[2].contains("refused code=read_only"),
        "{:?}",
        lines[2]
    );
    assert!(rendered.is_ascii());
}
