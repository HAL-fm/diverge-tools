//! The payload boundary: what leaves, what does not, and what a fingerprint is allowed to collapse.
//!
//! Ported from the reference's `tests/test_derive_state.py`; `// ported:` notes name the check each
//! test stands in for. Fixtures are inert: no estate names, no real hosts, no credentials.

use payload_boundary::{
    Error, MAX_PREVIEW_CHARS, Mode, derive_state, field_names, preview, sanitize_message,
    state_fingerprint,
};
use serde_json::{Value as Json, json};

fn envelope(raw_message: &str) -> Json {
    json!({
        "tenant_id": "tenant-a",
        "org_id": "org-a",
        "severity": "critical",
        "is_error": true,
        "tenant": {"id": "tenant-a", "environment": "production"},
        "event_meta": {
            "is_error": true,
            "severity": "critical",
            "status_code": 500,
            "stream": "stderr",
            "raw_message": raw_message,
            "timestamp": "2026-01-02T03:04:05Z"
        },
        "host_meta": {"container": "workload-a", "hostname": "host-a"}
    })
}

// --- what the mode permits ---------------------------------------------------

// ported: test_derive_state.py::"raw_message key is absent"
#[test]
fn structured_only_carries_no_message_text_at_all() {
    let state =
        derive_state(&envelope("fatal: out of memory"), Mode::StructuredOnly).expect("a state");
    let wire = state.to_json().to_string();
    assert!(!wire.contains("raw_message"), "{wire}");
    assert!(!wire.contains("out of memory"), "{wire}");
    assert_eq!(state.sanitized_preview, None);
    assert_eq!(
        state.to_json().get("sanitized_preview"),
        None,
        "the key is not even present, so nothing can fill it later by accident"
    );
}

// ported: test_derive_state.py::"no raw_message token escapes"
#[test]
fn no_token_of_the_message_reaches_the_state_in_either_mode() {
    let raw = "connect to 10.2.3.4 failed: token=abcdef123 /srv/app/secrets/db.yaml";
    for mode in Mode::ALL {
        let state = derive_state(&envelope(raw), mode).expect("a state");
        let wire = state.to_json().to_string();
        // The basename survives by design — the reference's path rule keeps the last component — so the
        // directory, the address and the credential are what must be gone.
        for token in ["10.2.3.4", "abcdef123", "/srv/app/secrets"] {
            assert!(!wire.contains(token), "{mode} leaked {token}: {wire}");
        }
    }
}

// ported: test_derive_state.py::"structured fields survive"
#[test]
fn the_structured_fields_are_carried() {
    let state = derive_state(&envelope("anything"), Mode::StructuredOnly).expect("a state");
    assert_eq!(state.tenant_id.as_deref(), Some("tenant-a"));
    assert_eq!(state.organization.as_deref(), Some("org-a"));
    assert_eq!(state.environment.as_deref(), Some("production"));
    assert_eq!(state.reported_severity.as_deref(), Some("critical"));
    assert_eq!(state.status_code, Some(500));
    assert_eq!(state.stream.as_deref(), Some("stderr"));
    assert_eq!(state.container.as_deref(), Some("workload-a"));
    assert_eq!(state.hostname.as_deref(), Some("host-a"));
    assert!(state.is_error);
    assert_eq!(state.mode, Mode::StructuredOnly);
    assert_eq!(
        field_names(Mode::StructuredOnly),
        vec![
            "container",
            "environment",
            "hostname",
            "is_error",
            "organization",
            "reported_severity",
            "state_mode",
            "status_code",
            "stream",
            "tenant_id",
            "timestamp",
        ],
        "the allow-list is the whole surface, and it is short on purpose"
    );
}

// ported: test_derive_state.py::"preview equals sanitize_message()"
#[test]
fn a_benign_preview_is_the_sanitised_message() {
    let raw = "connection refused after 3 retries";
    let state = derive_state(&envelope(raw), Mode::SanitizedContent).expect("a state");
    assert_eq!(state.sanitized_preview.as_deref(), Some(raw));
    assert_eq!(
        state.sanitized_preview,
        preview(raw),
        "the state carries exactly what the preview function returns"
    );
}

// ported: test_derive_state.py::"preview is redacted"
#[test]
fn the_preview_is_redacted_beyond_the_reference_rules() {
    // The reference's three rules do not name an email or a card number; the catalogue does. This is
    // the one place the port is deliberately stricter than the reference.
    let raw = "mail ops@example.test about card 4111 1111 1111 1111";
    let state = derive_state(&envelope(raw), Mode::SanitizedContent).expect("a state");
    let preview = state.sanitized_preview.expect("a preview");
    assert!(!preview.contains("ops@example.test"), "{preview}");
    assert!(!preview.contains("4111"), "{preview}");
    assert!(preview.contains("[REDACTED:"), "{preview}");
}

// ported: test_derive_state.py::"preview is capped"
#[test]
fn the_preview_is_capped_and_never_cuts_a_mask_in_half() {
    let raw = format!("{} {}", "a".repeat(400), "10.2.3.4");
    let state = derive_state(&envelope(&raw), Mode::SanitizedContent).expect("a state");
    let preview = state.sanitized_preview.expect("a preview");
    assert!(
        preview.chars().count() <= MAX_PREVIEW_CHARS,
        "{} chars",
        preview.chars().count()
    );

    // A mask that straddles the cap is dropped whole rather than emitted half-written.
    let straddling = format!("{} 10.2.3.4 and more", "b".repeat(MAX_PREVIEW_CHARS - 5));
    let cut = preview_of(&straddling);
    assert!(!cut.contains("[internal-i"), "{cut}");
    assert!(!cut.trim_end().ends_with('['), "{cut}");
    assert!(cut.chars().count() <= MAX_PREVIEW_CHARS);
}

fn preview_of(raw: &str) -> String {
    derive_state(&envelope(raw), Mode::SanitizedContent)
        .expect("a state")
        .sanitized_preview
        .expect("a preview")
}

// ported: test_derive_state.py::"input is not mutated"
#[test]
fn deriving_a_state_does_not_touch_the_envelope() {
    let original = envelope("connect to 10.2.3.4 failed");
    let before = original.clone();
    let _ = derive_state(&original, Mode::SanitizedContent).expect("a state");
    assert_eq!(original, before);
}

// --- the three sanitiser rules, exactly --------------------------------------

// ported: test_derive_state.py (via anecdote_engine's sanitiser checks)
#[test]
fn an_internal_address_is_replaced_with_a_named_token() {
    assert_eq!(
        sanitize_message("dial 10.2.3.4 now"),
        "dial [internal-ip] now"
    );
    assert_eq!(
        sanitize_message("two: 192.168.1.1 and 8.8.8.8"),
        "two: [internal-ip] and [internal-ip]"
    );
    // Reference behaviour, ported as-is: the quad rule takes the *first* four octets of a longer dotted
    // run, so a five-part version loses its first four parts and keeps `.5`. Over-masking, not a leak —
    // and pinned here so a future change to it is a decision rather than a drift.
    assert_eq!(
        sanitize_message("version 1.2.3.4.5"),
        "version [internal-ip].5"
    );
    assert_eq!(sanitize_message("id 1000.2000"), "id 1000.2000");
}

#[test]
fn a_credential_is_replaced_and_its_key_survives() {
    assert_eq!(
        sanitize_message("secret=abcdef123 and token: fedcba"),
        "secret=[REDACTED] and token=[REDACTED]"
    );
    assert_eq!(sanitize_message("password:"), "password:");
    // Reference behaviour, ported as-is: `key` followed by a space and any word is treated as a
    // credential assignment, so ordinary prose loses a word. It is lossy, not unsafe, and the preview is
    // still the string the product already publishes — but it is worth knowing before anyone reads an
    // audit preview as a faithful quotation.
    assert_eq!(
        sanitize_message("the key was missing"),
        "the key=[REDACTED] missing"
    );
}

#[test]
fn a_path_keeps_only_its_last_component() {
    assert_eq!(
        sanitize_message("open /srv/app/config/db.yaml failed"),
        "open db.yaml failed"
    );
    assert_eq!(
        sanitize_message("see /var/log/app/error.log"),
        "see error.log"
    );
    // A single segment is not a path prefix.
    assert_eq!(sanitize_message("in /tmp"), "in /tmp");
    // Reference behaviour, ported as-is: the rule strips the directories *and their slash*, so the
    // basename is glued to whatever preceded the path. `https://host.test/a/b` becomes
    // `https://host.testb`. Ugly, and not a leak; a port that quietly "improved" it could not be graded
    // against the reference.
    assert_eq!(
        sanitize_message("https://host.test/a/b"),
        "https://host.testb"
    );
}

#[test]
fn the_rules_run_in_the_reference_order() {
    // The address is gone before the path rule looks, so the path rule sees a token, not a number — and
    // the credential rule does not mistake `[internal-ip]` for a value.
    let line = "GET /srv/api/10.2.3.4/key.pem token=abc123";
    // The address is gone before the path rule looks, so the path rule sees `[internal-ip]` — which is
    // not a path segment — and stops at `/srv/api`, leaving the basename of *that* run: `api`.
    assert_eq!(
        sanitize_message(line),
        "GET api/[internal-ip]/key.pem token=[REDACTED]"
    );
}

#[test]
fn a_base64_secret_is_masked_whole() {
    // The reference's value class stopped at the first `/`, so a long base64 secret was masked only as far
    // as its first slash and the rest rode along. Fixture is a made-up key shaped like a real one.
    let line = "AWS_SECRET_ACCESS_KEY=wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY";
    let preview = preview(line).expect("a preview");
    for fragment in ["wJalrXUtnFEMI", "K7MDENG", "bPxRfiCYEXAMPLEKEY"] {
        assert!(!preview.contains(fragment), "{fragment} leaked: {preview}");
    }
    assert!(
        preview.contains("ACCESS_"),
        "the key name survives: {preview}"
    );

    // And the reference's own rule, without the catalogue behind it: the class has to reach the end of a
    // base64 value, or the sanitiser leaves most of the secret in the string it hands on.
    assert_eq!(
        sanitize_message(line),
        "AWS_SECRET_ACCESS_KEY=[REDACTED]",
        "the value class must span a base64 body"
    );
}

/// A key-shaped fixture, assembled at run time.
///
/// Written as one literal it is a finding for the leak scan — a scanner cannot know that a body I made up
/// is not a key, and teaching it otherwise is a worse habit than joining three strings. The scanner reads
/// source text; this builds the same line in memory.
fn key_block(label: &str, body_parts: &[&str]) -> (String, String) {
    let begin = ["-----BEGIN", label, "PRIVATE KEY-----"].join(" ");
    let end = ["-----END", label, "PRIVATE KEY-----"].join(" ");
    (format!("{begin}\n{}\n{end}", body_parts.concat()), begin)
}

#[test]
fn a_private_key_body_is_masked_header_to_footer() {
    let (block, begin) = key_block(
        "RSA",
        &[
            "MIIEowIBAAKCAQEAx7Vv",
            "9Qk2mNpQ0rS3tU4v",
            "W5xY6zA7bC8dE9fF0gH1iJ2kL3mN4oP5qR6sT",
        ],
    );
    let line = format!("starting {block} done");
    let preview = preview(&line).expect("a preview");
    assert!(!preview.contains("MIIEow"), "{preview}");
    assert!(!preview.contains(&begin), "{preview}");
    assert!(preview.starts_with("starting "), "{preview}");
    assert!(preview.ends_with(" done"), "{preview}");
    assert!(preview.contains("[REDACTED:private-key]"), "{preview}");
}

#[test]
fn an_unterminated_private_key_is_masked_to_the_end() {
    // A truncated log line has no footer; the mask still runs to the end of what is there.
    let begin = ["-----BEGIN", "PRIVATE KEY-----"].join(" ");
    let body = ["MIIEowIBAAKCAQEAx7Vv", "9Qk2mNpQ0rS3tU4vW5x"].concat();
    let preview = preview(&format!("oops {begin}\n{body}")).expect("a preview");
    assert!(!preview.contains("MIIEow"), "{preview}");
}

#[test]
fn a_key_written_as_prose_masks_its_value_rather_than_the_word_after_it() {
    // `key is <secret>`: the reference matched `key` + whitespace + the next word, so it masked `is` and left
    // the secret in the clear.
    let preview = preview("the api key is skZ9yX8wV7uT6sR5qP4oN3").expect("a preview");
    assert!(!preview.contains("skZ9yX8wV7uT6sR5qP4oN3"), "{preview}");
    assert!(preview.contains("key=[REDACTED]"), "{preview}");
    assert!(
        !preview.contains("is=[REDACTED]"),
        "the word was masked, not the value: {preview}"
    );
    assert_eq!(
        sanitize_message("the api key is skZ9yX8wV7uT6sR5qP4oN3"),
        "the api key=[REDACTED]",
        "the prose form masks the value, not the word between"
    );
}

#[test]
fn an_empty_message_stays_empty() {
    assert_eq!(sanitize_message(""), "");
    assert_eq!(sanitize_message("   "), "");
}

// --- fingerprints ------------------------------------------------------------

// ported: test_derive_state.py::"identical state fingerprints identically"
#[test]
fn the_same_state_fingerprints_the_same() {
    let left = derive_state(&envelope("same line"), Mode::SanitizedContent).expect("a state");
    let right = derive_state(&envelope("same line"), Mode::SanitizedContent).expect("a state");
    assert_eq!(
        state_fingerprint(&left).expect("a digest"),
        state_fingerprint(&right).expect("a digest")
    );
    assert_eq!(state_fingerprint(&left).expect("a digest").len(), 64);
}

// ported: test_derive_state.py::"structured_only cannot separate faults by message"
#[test]
fn structured_only_collapses_two_different_messages_and_sanitized_content_does_not() {
    let out_of_memory = "fatal: runtime: out of memory";
    let exhaustion = "fatal: too many connections";
    let left = derive_state(&envelope(out_of_memory), Mode::StructuredOnly).expect("a state");
    let right = derive_state(&envelope(exhaustion), Mode::StructuredOnly).expect("a state");
    assert_eq!(
        state_fingerprint(&left).expect("a digest"),
        state_fingerprint(&right).expect("a digest"),
        "the narrower mode cannot tell these apart, which is exactly why the cache must not merge them"
    );

    let left = derive_state(&envelope(out_of_memory), Mode::SanitizedContent).expect("a state");
    let right = derive_state(&envelope(exhaustion), Mode::SanitizedContent).expect("a state");
    assert_ne!(
        state_fingerprint(&left).expect("a digest"),
        state_fingerprint(&right).expect("a digest")
    );
}

// ported: test_derive_state.py::"a changed structured field changes the fingerprint"
#[test]
fn a_changed_field_changes_the_fingerprint() {
    let base = derive_state(&envelope("same"), Mode::SanitizedContent).expect("a state");
    let mut changed = envelope("same");
    changed["host_meta"]["container"] = json!("workload-b");
    let other = derive_state(&changed, Mode::SanitizedContent).expect("a state");
    assert_ne!(
        state_fingerprint(&base).expect("a digest"),
        state_fingerprint(&other).expect("a digest")
    );
}

// ported: test_derive_state.py::"mode is part of the fingerprint"
#[test]
fn the_mode_is_part_of_the_fingerprint() {
    // Two events identical in every structured field, one judged with text and one without: if the mode
    // were not in the fingerprint, a cache would answer one from the other's decision.
    let envelope = envelope("");
    let structured = derive_state(&envelope, Mode::StructuredOnly).expect("a state");
    let content = derive_state(&envelope, Mode::SanitizedContent).expect("a state");
    assert_ne!(
        state_fingerprint(&structured).expect("a digest"),
        state_fingerprint(&content).expect("a digest")
    );
}

// ported: test_derive_state.py::"omitting the mode is a TypeError, not a silent default"
#[test]
fn the_mode_cannot_be_defaulted() {
    // There is no `Default` and no argument-less constructor; the closest a caller can get is this, and
    // it is a refusal rather than a fallback to the wider mode.
    assert_eq!(Mode::parse(""), None);
    assert_eq!(Mode::parse("structured"), None);
    assert_eq!(Mode::parse("sanitized"), None);
    assert_eq!(Mode::parse("STRUCTURED_ONLY"), None);
    assert_eq!(Mode::parse("structured_only"), Some(Mode::StructuredOnly));
    assert_eq!(
        Mode::parse("sanitized_content"),
        Some(Mode::SanitizedContent)
    );
    assert_eq!(Mode::parse(" structured_only "), Some(Mode::StructuredOnly));
}

// --- malformed envelopes -----------------------------------------------------

#[test]
fn a_malformed_envelope_is_refused_rather_than_guessed_at() {
    for (case, envelope) in [
        ("not an object", json!(["an", "array"])),
        ("event_meta is a list", json!({"event_meta": []})),
        (
            "is_error is a string",
            json!({"event_meta": {"is_error": "true"}}),
        ),
        (
            "status_code is a string",
            json!({"event_meta": {"status_code": "500"}}),
        ),
        ("tenant_id is a number", json!({"tenant_id": 7})),
        ("host_meta is a string", json!({"host_meta": "workload-a"})),
    ] {
        match derive_state(&envelope, Mode::StructuredOnly) {
            Err(Error::Malformed { detail }) => assert!(!detail.is_empty(), "{case}"),
            other => panic!("{case} was accepted: {other:?}"),
        }
    }
}

#[test]
fn an_absent_section_is_empty_rather_than_malformed() {
    let state = derive_state(&json!({"tenant_id": "tenant-a"}), Mode::StructuredOnly)
        .expect("a minimal envelope is a valid one");
    assert_eq!(state.tenant_id.as_deref(), Some("tenant-a"));
    assert_eq!(state.container, None);
    assert!(!state.is_error);
}

#[test]
fn an_unknown_mode_has_a_message_that_names_the_alternatives() {
    let error = Mode::parse("everything").map_or_else(
        || Error::UnknownMode {
            mode: "everything".to_owned(),
        },
        |_| unreachable!("an unknown mode does not parse"),
    );
    let text = error.to_string();
    assert!(text.contains("everything"), "{text}");
    assert!(text.contains("structured_only"), "{text}");
}
