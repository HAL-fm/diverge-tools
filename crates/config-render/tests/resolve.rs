//! The fallback resolver, ported from the reference's resolver tests.
//!
//! The reference wrote its cache to a file; here the cache is a snapshot the caller passes in and the
//! entry to store comes back beside the answer, so these tests read the plan instead of a file. That
//! is the gotcha the crate cites (a failed store must not discard a good answer) and the reason the
//! "the cache is written with mode 600" port asserts the plan, not a file mode: the mode is the
//! caller's.

mod common;

use config_render::{
    Attempt, Cache, CacheEntry, Resolution, ResolveRequest, Source, key_to_hex, parse_txt, resolve,
};

fn dns_txt(key: &str) -> String {
    format!(
        "v=v1; relay=relay.example.test; community={}; key={key}",
        common::COMMUNITY
    )
}

fn request<'a>(
    name: &'a str,
    dns: Attempt<&'a str>,
    well_known: Attempt<&'a str>,
    cache: &'a Cache,
) -> ResolveRequest<'a> {
    ResolveRequest {
        name,
        dns,
        well_known,
        cache,
        now: 1_700_000_000,
    }
}

fn well_known(relay: &str, purpose: &str) -> String {
    format!(
        "{{\"relay\": \"{relay}\", \"community_id\": \"{}\", \"identities\": {{\"alpha\": {{\"key\": \"{}\", \"purpose\": \"{purpose}\", \"subject\": \"agent:alpha\"}}}}}}",
        common::COMMUNITY,
        common::PUBLIC_ALPHA
    )
}

fn resolve_with(request: &ResolveRequest<'_>) -> Result<Resolution, config_render::ResolveError> {
    resolve(request, &common::identity_deployment(), &common::profile())
}

// ported: resolve_identity.py tests/test_resolve_identity.py::test_dns_is_preferred_and_normalised_to_hex
#[test]
fn dns_is_preferred_and_normalised_to_hex() {
    let cache = Cache::new();
    let txt = dns_txt(common::PUBLIC_ALPHA_B64);
    let resolution = resolve_with(&request(
        "alpha",
        Attempt::Read(&txt),
        Attempt::Read("{}"),
        &cache,
    ))
    .expect("a DNS answer");
    assert_eq!(resolution.answer.key, common::PUBLIC_ALPHA);
    assert_eq!(resolution.answer.relay, "wss://relay.example.test");
    assert_eq!(
        resolution.answer.community_id.as_deref(),
        Some(common::COMMUNITY)
    );
    assert_eq!(resolution.answer.provenance.source, Source::Dns);
    assert!(!resolution.answer.provenance.stale);
    assert!(resolution.answer.purpose.is_none());
    assert!(resolution.answer.subject.is_none());
    assert_eq!(
        resolution.answer.provenance.checked,
        ["dns:alpha._identity.example.test"]
    );
}

// ported: resolve_identity.py tests/test_resolve_identity.py::test_well_known_answers_when_dns_does_not
#[test]
fn well_known_answers_when_dns_does_not() {
    let cache = Cache::new();
    let document = well_known(common::RELAY, "officer");
    let resolution = resolve_with(&request(
        "alpha",
        Attempt::Unreadable("no record".to_owned()),
        Attempt::Read(&document),
        &cache,
    ))
    .expect("a document answer");
    assert_eq!(resolution.answer.purpose.as_deref(), Some("officer"));
    assert_eq!(resolution.answer.provenance.source, Source::WellKnown);
    assert_eq!(
        resolution.answer.provenance.checked,
        [
            "dns:alpha._identity.example.test".to_owned(),
            format!("well-known:{}/.well-known/identity", common::RELAY)
        ]
    );
}

// ported: resolve_identity.py tests/test_resolve_identity.py::test_a_miss_falls_back_to_last_known_good_and_says_so
#[test]
fn a_miss_falls_back_to_last_known_good_and_says_so() {
    let mut cache = Cache::new();
    cache.insert(
        "alpha",
        CacheEntry {
            relay: common::RELAY.to_owned(),
            community_id: Some(common::COMMUNITY.to_owned()),
            key: common::PUBLIC_ALPHA.to_owned(),
            purpose: Some("officer".to_owned()),
            subject: Some("agent:alpha".to_owned()),
            fetched_at: 1_699_999_940,
            source: Source::WellKnown,
        },
    );
    let resolution = resolve_with(&request(
        "alpha",
        Attempt::Unreadable("no record".to_owned()),
        Attempt::Unreadable("offline".to_owned()),
        &cache,
    ))
    .expect("a cache answer");
    assert_eq!(resolution.answer.key, common::PUBLIC_ALPHA);
    assert_eq!(resolution.answer.provenance.source, Source::Cache);
    assert!(resolution.answer.provenance.stale);
    assert_eq!(
        resolution.answer.provenance.detail,
        "last-known-good from 1699999940 (60s old)"
    );
    assert!(resolution.cache_update.is_none());
}

// ported: resolve_identity.py tests/test_resolve_identity.py::test_a_miss_with_no_cache_fails_loudly
#[test]
fn a_miss_with_no_cache_fails_loudly() {
    let cache = Cache::new();
    let error = resolve_with(&request(
        "alpha",
        Attempt::Unreadable("no record".to_owned()),
        Attempt::Unreadable("offline".to_owned()),
        &cache,
    ))
    .expect_err("nothing answers");
    assert_eq!(error.code(), "unresolved");
    assert_eq!(error.attempts().len(), 2);
    let message = error.to_string();
    assert!(message.contains("cannot resolve \"alpha\""));
    assert!(message.contains("dns: no record"));
    assert!(message.contains("well-known: offline"));
}

// ported: resolve_identity.py tests/test_resolve_identity.py::test_a_wrong_protocol_version_is_rejected
#[test]
fn a_wrong_protocol_version_is_rejected() {
    let refused =
        parse_txt("v=v0; relay=relay.example.test; key=abc", "v1").expect_err("a version");
    assert_eq!(refused.code(), "txt-not-versioned");
}

// ported: resolve_identity.py tests/test_resolve_identity.py::test_a_txt_without_a_key_is_rejected
#[test]
fn a_txt_without_a_key_is_rejected() {
    let refused = parse_txt("v=v1; relay=relay.example.test", "v1").expect_err("no key");
    assert_eq!(refused.code(), "missing-txt-field");
    assert!(refused.to_string().contains("key"));
}

// ported: resolve_identity.py tests/test_resolve_identity.py::test_cache_is_written_mode_600
//
// The mode and the write are the caller's; what the crate owes is the entry and its source.
#[test]
fn the_answer_plan_carries_the_entry_and_its_source() {
    let cache = Cache::new();
    let txt = dns_txt(common::PUBLIC_ALPHA_B64);
    let resolution = resolve_with(&request(
        "alpha",
        Attempt::Read(&txt),
        Attempt::Skipped,
        &cache,
    ))
    .expect("a DNS answer");
    let plan = resolution.cache_update.expect("a cache update");
    assert_eq!(plan.key, common::PUBLIC_ALPHA);
    assert_eq!(plan.source, Source::Dns);
    assert_eq!(plan.fetched_at, 1_700_000_000);
}

// The gotcha, not the reference: a repeated TXT field is refused rather than last-wins.
#[test]
fn a_repeated_txt_field_is_refused() {
    let refused = parse_txt(
        "v=v1; relay=one.example.test; relay=two.example.test; key=abc",
        "v1",
    )
    .expect_err("a repeated field");
    assert_eq!(refused.code(), "repeated-txt-field");
}

// The gotcha, not the reference: a DNS answer carries no purpose, and the cache entry keeps the one
// the document supplied instead of erasing it.
#[test]
fn a_dns_answer_does_not_erase_the_cached_purpose() {
    let mut cache = Cache::new();
    cache.insert(
        "alpha",
        CacheEntry {
            relay: common::RELAY.to_owned(),
            community_id: Some(common::COMMUNITY.to_owned()),
            key: common::PUBLIC_ALPHA.to_owned(),
            purpose: Some("officer".to_owned()),
            subject: Some("agent:alpha".to_owned()),
            fetched_at: 1_699_999_000,
            source: Source::WellKnown,
        },
    );
    let txt = dns_txt(common::PUBLIC_ALPHA_B64);
    let resolution = resolve_with(&request(
        "alpha",
        Attempt::Read(&txt),
        Attempt::Skipped,
        &cache,
    ))
    .expect("a DNS answer");
    // The answer stays faithful to DNS: it carries no purpose.
    assert!(resolution.answer.purpose.is_none());
    // The entry the caller stores keeps what the document knew.
    let plan = resolution.cache_update.expect("a cache update");
    assert_eq!(plan.purpose.as_deref(), Some("officer"));
    assert_eq!(plan.subject.as_deref(), Some("agent:alpha"));
    assert_eq!(plan.source, Source::Dns);
}

// The gotcha, not the reference: a store that refuses is the caller's to report, and cannot be a
// reason to lose the answer. The crate returns the answer and the plan together, and holds no file.
#[test]
fn a_failed_store_cannot_discard_the_answer() {
    let cache = Cache::new();
    let txt = dns_txt(common::PUBLIC_ALPHA_B64);
    let resolution = resolve_with(&request(
        "alpha",
        Attempt::Read(&txt),
        Attempt::Unreadable("not read".to_owned()),
        &cache,
    ))
    .expect("a DNS answer");
    assert_eq!(resolution.answer.provenance.source, Source::Dns);
    assert!(resolution.cache_update.is_some());
}

#[test]
fn a_key_is_accepted_as_hex_or_base64_and_refused_otherwise() {
    assert_eq!(
        key_to_hex(common::PUBLIC_ALPHA).expect("hex"),
        common::PUBLIC_ALPHA
    );
    assert_eq!(
        key_to_hex(common::PUBLIC_ALPHA_B64).expect("base64"),
        common::PUBLIC_ALPHA
    );
    assert_eq!(
        key_to_hex("AAAA")
            .expect_err("three bytes, not thirty-two")
            .code(),
        "invalid-key"
    );
    assert_eq!(
        key_to_hex("*").expect_err("not base64").code(),
        "invalid-base64"
    );
}

#[test]
fn a_document_without_a_relay_is_refused_rather_than_answered_with_a_bare_scheme() {
    let cache = Cache::new();
    let document = format!(
        "{{\"identities\": {{\"alpha\": {{\"key\": \"{}\"}}}}}}",
        common::PUBLIC_ALPHA
    );
    let error = resolve_with(&request(
        "alpha",
        Attempt::Skipped,
        Attempt::Read(&document),
        &cache,
    ))
    .expect_err("no relay");
    assert!(error.to_string().contains("relay"));
}

#[test]
fn a_name_that_is_not_published_is_reported() {
    let cache = Cache::new();
    let document = well_known(common::RELAY, "officer");
    let error = resolve_with(&request(
        "beta",
        Attempt::Skipped,
        Attempt::Read(&document),
        &cache,
    ))
    .expect_err("not published");
    assert!(error.to_string().contains("not in the published document"));
}

#[test]
fn a_relay_without_a_scheme_gets_one_from_the_document_too() {
    let cache = Cache::new();
    let document = well_known("relay.example.test", "officer");
    let resolution = resolve_with(&request(
        "alpha",
        Attempt::Skipped,
        Attempt::Read(&document),
        &cache,
    ))
    .expect("a document answer");
    assert_eq!(resolution.answer.relay, "wss://relay.example.test");
}
