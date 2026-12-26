//! A canonical post: one key, one subject identifier, and the fields a reader sees.
//!
//! Each test names the rule it pins. The vocabulary in these tests is deliberately reserved
//! (`example`, `forum.example`): a source name is data, and the crate is asked to classify it rather
//! than to know it.

use std::collections::BTreeMap;

use naming_profile::Profile;
use post_model::{
    Attachment, ContentAddress, Contract, Error, PARTICIPANT_ROLE, Post, PostKind, Rules, Tag,
};

fn rules() -> Rules {
    Rules::new(
        Profile::default_profile_for_estate("example").expect("an estate name"),
        Contract::default(),
    )
    .expect("the default profile declares subject")
}

fn other_estate_rules() -> Rules {
    Rules::new(
        Profile::default_profile_for_estate("example-alt").expect("an estate name"),
        Contract::default(),
    )
    .expect("the default profile declares subject")
}

fn post() -> Post {
    Post::new(
        &rules(),
        "forum.example",
        "abc123",
        PostKind::Announcement,
        "A canonical post.",
        "2026-12-26T10:00:00Z",
    )
    .expect("a well-formed post")
}

fn digest(character: char) -> String {
    let hex: String = std::iter::repeat_n(character, 64).collect();
    hex
}

fn attachment() -> Attachment {
    Attachment::new(format!("artifact://sha256/{}", digest('a')), "image/png")
        .with_description("A diagram.")
        .with_size(2048)
}

fn code<T>(result: Result<T, Error>) -> &'static str {
    match result {
        Ok(_) => panic!("expected a refusal"),
        Err(error) => error.code(),
    }
}

// One post, one key. The key is (source, id) and nothing else.
#[test]
fn the_key_is_the_source_and_the_id() {
    let post = post();
    assert_eq!(post.dedupe_key(), "forum.example:abc123");
    assert_eq!(
        post.dedupe_key(),
        post_model::dedupe_key("forum.example", "abc123")
    );
    assert_eq!(post.subject, "urn:example:forum.example:post:abc123");
    assert_eq!(post.schema, "post-model.post/v0");
    assert_eq!(post.kind, PostKind::Announcement);
    post.validate(&rules()).expect("it conforms");
}

// The key is derived, so a round trip cannot move it: this is the property the merge relies on.
#[test]
fn the_key_survives_a_json_round_trip() {
    let post = post()
        .with_title("A title")
        .with_author("diverge:participant:ada")
        .with_tag(Tag::new("release").in_vocabulary("topic"))
        .with_attachment(attachment())
        .in_reply_to("chat.example:parent-1")
        .edited_at("2026-12-26T11:00:00Z");
    post.validate(&rules()).expect("it conforms");

    let encoded = serde_json::to_string(&post).expect("it serialises");
    assert!(
        !encoded.contains("dedupe_key"),
        "the key is computed, not stored: {encoded}"
    );
    let decoded: Post = serde_json::from_str(&encoded).expect("it deserialises");
    assert_eq!(decoded, post, "the record round-trips unchanged");
    assert_eq!(decoded.dedupe_key(), post.dedupe_key());
    assert_eq!(decoded.dedupe_key(), "forum.example:abc123");
    decoded.validate(&rules()).expect("it still conforms");
}

// Everything except (source, id) can change and the key stays put; the merge is what decides which
// body under one key is acceptable.
#[test]
fn a_revision_keeps_the_key_and_is_a_different_record() {
    let first = post();
    let revised = post()
        .with_title("A title")
        .edited_at("2026-12-26T11:00:00Z");
    assert_eq!(first.dedupe_key(), revised.dedupe_key());
    assert_ne!(first, revised);
}

// The subject identifier is the profile's answer: the estate name comes from the profile, and a
// record minted under one deployment is refused by another.
#[test]
fn the_subject_is_minted_from_the_profile() {
    let post = post();
    assert_eq!(post.subject, "urn:example:forum.example:post:abc123");
    let other = Post::new(
        &other_estate_rules(),
        "forum.example",
        "abc123",
        PostKind::Note,
        "A canonical post.",
        "2026-12-26T10:00:00Z",
    )
    .expect("a post in the other estate");
    assert_eq!(other.subject, "urn:example-alt:forum.example:post:abc123");
    assert_ne!(post.subject, other.subject);
    assert_eq!(
        code(post.validate(&other_estate_rules())),
        "schema_violation",
        "the subject names another deployment"
    );
}

#[test]
fn a_profile_without_a_subject_role_cannot_record_a_post() {
    let empty = Profile {
        roles: BTreeMap::new(),
    };
    assert_eq!(
        code(Rules::new(empty, Contract::default())),
        "undeclared_role"
    );
}

#[test]
fn a_source_must_classify_as_a_platform() {
    for bad in [
        "",
        "Forum.Example",
        "forum example",
        "forum/example",
        "forum_example",
        "-forum.example",
        "forum.example:",
    ] {
        let error = Post::new(
            &rules(),
            bad,
            "abc123",
            PostKind::Note,
            "A post.",
            "2026-12-26T10:00:00Z",
        )
        .expect_err("a refusal");
        assert_eq!(error.code(), "invalid_identifier", "{bad:?}");
    }
    // A platform slug with a dot and a hyphen is exactly what the profile's subject pattern accepts.
    Post::new(
        &rules(),
        "forum-1.example",
        "abc123",
        PostKind::Note,
        "A post.",
        "2026-12-26T10:00:00Z",
    )
    .expect("a platform slug");
}

#[test]
fn an_id_must_be_a_token_the_subject_accepts() {
    for bad in ["", "abc 123", "ABC", "abc:def", "-abc", "abc\n"] {
        let error = Post::new(
            &rules(),
            "forum.example",
            bad,
            PostKind::Note,
            "A post.",
            "2026-12-26T10:00:00Z",
        )
        .expect_err("a refusal");
        assert_eq!(error.code(), "invalid_identifier", "{bad:?}");
    }
}

#[test]
fn a_post_needs_a_body() {
    for bad in ["", "   ", "\n\t"] {
        let error = Post::new(
            &rules(),
            "forum.example",
            "abc123",
            PostKind::Note,
            bad,
            "2026-12-26T10:00:00Z",
        )
        .expect_err("a refusal");
        assert_eq!(error.code(), "missing_field", "{bad:?}");
    }
    let mut blanked = post();
    blanked.body = "  ".to_owned();
    assert_eq!(code(blanked.validate(&rules())), "missing_field");
}

#[test]
fn a_subject_cannot_be_swapped() {
    let correct = "urn:example:forum.example:post:abc123";
    Post::with_id(
        &rules(),
        "forum.example",
        "abc123",
        correct,
        PostKind::Note,
        "A post.",
        "2026-12-26T10:00:00Z",
    )
    .expect("the subject names this post");
    for bad in [
        "urn:example:forum.example:post:other",
        "urn:example:chat.example:post:abc123",
        "urn:example-alt:forum.example:post:abc123",
        "forum.example:abc123",
    ] {
        let error = Post::with_id(
            &rules(),
            "forum.example",
            "abc123",
            bad,
            PostKind::Note,
            "A post.",
            "2026-12-26T10:00:00Z",
        )
        .expect_err("a refusal");
        assert_eq!(error.code(), "schema_violation", "{bad:?}");
    }
}

#[test]
fn tags_are_a_set() {
    post()
        .with_tag(Tag::new("release"))
        .with_tag(Tag::new("release").in_vocabulary("topic"))
        .validate(&rules())
        .expect("the same word in two vocabularies is two tags");

    let twice = post()
        .with_tag(Tag::new("release"))
        .with_tag(Tag::new("release"));
    assert_eq!(code(twice.validate(&rules())), "schema_violation");

    for bad in ["", " ", "#release", "Release", "re lease"] {
        let expected = if bad.trim().is_empty() {
            "missing_field"
        } else {
            "schema_violation"
        };
        assert_eq!(code(Tag::new(bad).validate()), expected, "{bad:?}");
    }
    assert_eq!(
        code(Tag::new("release").in_vocabulary("").validate()),
        "missing_field"
    );
}

#[test]
fn an_attachment_is_a_content_address() {
    let rules = rules();
    attachment().validate(&rules).expect("a digest is evidence");
    for bad in [
        "https://example.test/diagram.png".to_owned(),
        "artifact://sha256/not-a-digest".to_owned(),
        format!("artifact://sha256/{}", digest('A')),
        format!("artifact://sha512/{}", digest('a')),
        format!("sha256/{}", digest('a')),
    ] {
        assert_eq!(
            code(Attachment::new(bad.clone(), "image/png").validate(&rules)),
            "invalid_content_address",
            "{bad:?}"
        );
    }
    for bad in [
        "",
        "image",
        "Image/PNG",
        "image/png; charset=utf-8",
        "image/",
    ] {
        let expected = if bad.trim().is_empty() {
            "missing_field"
        } else {
            "schema_violation"
        };
        assert_eq!(
            code(
                Attachment::new(format!("artifact://sha256/{}", digest('a')), bad).validate(&rules)
            ),
            expected,
            "{bad:?}"
        );
    }
    let twice = post()
        .with_attachment(attachment())
        .with_attachment(attachment());
    assert_eq!(code(twice.validate(&rules)), "schema_violation");
}

#[test]
fn a_timestamp_must_be_an_instant() {
    for bad in [
        "yesterday",
        "",
        "2026-12-26",
        "2026-12-26 10:00:00Z",
        "2026-12-26T10:00:00",
        "2026-02-30T00:00:00Z",
        "2026-12-26T25:00:00Z",
    ] {
        let error = Post::new(
            &rules(),
            "forum.example",
            "abc123",
            PostKind::Note,
            "A post.",
            bad,
        )
        .expect_err("a refusal");
        assert!(
            matches!(error.code(), "invalid_timestamp" | "missing_field"),
            "{bad:?} gave {}",
            error.code()
        );
    }
    for good in [
        "2026-12-26T10:00:00Z",
        "2026-12-26T10:00:00.250Z",
        "2026-12-26T12:00:00+02:00",
        "2024-02-29T23:59:59-05:00",
    ] {
        Post::new(
            &rules(),
            "forum.example",
            "abc123",
            PostKind::Note,
            "A post.",
            good,
        )
        .unwrap_or_else(|error| panic!("{good:?}: {error}"));
    }
}

#[test]
fn an_edit_follows_the_post() {
    post()
        .edited_at("2026-12-26T10:00:00Z")
        .validate(&rules())
        .expect("an edit at the instant of the post is not earlier than it");
    post()
        .edited_at("2026-12-26T11:30:00Z")
        .validate(&rules())
        .expect("a later edit");
    assert_eq!(
        code(post().edited_at("2026-12-26T09:59:59Z").validate(&rules())),
        "schema_violation"
    );
    assert_eq!(
        code(post().edited_at("yesterday").validate(&rules())),
        "invalid_timestamp"
    );
    // Two instants are compared as instants, not as text: 09:30+02:00 is 07:30Z, before 10:00Z.
    assert_eq!(
        code(
            post()
                .edited_at("2026-12-26T09:30:00+02:00")
                .validate(&rules())
        ),
        "schema_violation"
    );
}

#[test]
fn a_reply_names_another_post() {
    post()
        .in_reply_to("chat.example:parent-1")
        .validate(&rules())
        .expect("a reply to another post");
    for bad in [
        "parent-1",
        "chat.example:",
        ":parent-1",
        "chat.example:a:b",
        "chat example:a",
    ] {
        assert_eq!(
            code(post().in_reply_to(bad).validate(&rules())),
            "schema_violation",
            "{bad:?}"
        );
    }
    assert_eq!(
        code(post().in_reply_to(post().dedupe_key()).validate(&rules())),
        "schema_violation",
        "a post cannot reply to itself"
    );
}

#[test]
fn an_author_is_a_participant() {
    post()
        .with_author("diverge:participant:ada")
        .validate(&rules())
        .expect("an author resolves");
    for bad in [
        "ada",
        "urn:example:forum.example:participant:ada",
        "diverge:event:something",
    ] {
        assert_eq!(
            code(post().with_author(bad).validate(&rules())),
            "invalid_identifier",
            "{bad:?}"
        );
    }
    assert_eq!(PARTICIPANT_ROLE, "participant");
}

#[test]
fn a_post_from_another_contract_is_refused() {
    let other = Rules::new(
        Profile::default_profile_for_estate("example").expect("an estate name"),
        Contract::new(
            "another-deployment.post/v1",
            "another-deployment.submission/v1",
            ContentAddress::new("artifact", "sha256").expect("a rule"),
        )
        .expect("a contract"),
    )
    .expect("rules");
    assert_eq!(code(post().validate(&other)), "schema_violation");
}

#[test]
fn a_contract_tag_must_be_shaped() {
    let address = ContentAddress::new("artifact", "sha256").expect("a rule");
    assert_eq!(
        code(Contract::new("", "x.submission/v0", address.clone())),
        "missing_field"
    );
    for bad in ["post", "post/v", "Post/v0", "post/0", "/v0"] {
        assert_eq!(
            code(Contract::new(bad, "x.submission/v0", address.clone())),
            "schema_violation",
            "{bad:?}"
        );
    }
    assert_eq!(code(ContentAddress::new("artifact", "")), "missing_field");
    assert_eq!(
        code(ContentAddress::new("Artifact", "sha256")),
        "schema_violation"
    );
}

#[test]
fn kind_round_trips_and_refuses_anything_else() {
    for kind in PostKind::ALL {
        assert_eq!(PostKind::parse(kind.as_str()), Ok(kind));
    }
    assert_eq!(PostKind::parse("announcement"), Ok(PostKind::Announcement));
    assert_eq!(PostKind::parse("note"), Ok(PostKind::Note));
    assert_eq!(code(PostKind::parse("article")), "unknown_kind");
    assert_eq!(
        serde_json::to_string(&PostKind::Note).expect("it serialises"),
        "\"note\""
    );
}

#[test]
fn a_required_field_may_not_be_blanked_after_construction() {
    let mut blank = post();
    blank.schema = String::new();
    assert_eq!(code(blank.validate(&rules())), "missing_field");
    let mut moved = post();
    moved.id = "other".to_owned();
    assert_eq!(
        code(moved.validate(&rules())),
        "schema_violation",
        "a changed id no longer matches the subject"
    );
    let mut moved = post();
    moved.source = "chat.example".to_owned();
    assert_eq!(
        code(moved.validate(&rules())),
        "schema_violation",
        "a changed source no longer matches the subject"
    );
}
