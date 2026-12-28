//! The identity-plane gate, ported from the reference's drift tests.
//!
//! No network and no system change: the published document arrives as text, the published DNS
//! projection as a map, and the gate compares values.

mod common;

use std::collections::BTreeMap;

use config_render::{
    Attempt, IdentityLive, Source, Verdict, diff_dns, diff_well_known, identity_drift, join_chunks,
    rendered_dns_snapshot,
};

fn rendered() -> config_render::IdentityRender {
    common::identity_render()
}

fn published_dns() -> BTreeMap<String, String> {
    rendered_dns_snapshot(
        &rendered().zone,
        &common::profile(),
        &common::identity_deployment(),
    )
    .expect("the rendered zone parses")
}

// ported: apply_identity.py tests/test_apply_identity.py::test_well_known_identity_added_and_removed
#[test]
fn well_known_identity_added_and_removed() {
    let live = "{\"relay\": \"wss://x\", \"identities\": {\"old\": {\"key\": \"a\"}, \"same\": {\"key\": \"b\"}}}";
    let rendered = "{\"relay\": \"wss://x\", \"identities\": {\"new\": {\"key\": \"c\"}, \"same\": {\"key\": \"b\"}}}";
    let difference = diff_well_known(live, rendered);
    assert!(difference.contains("+ identity new"));
    assert!(difference.contains("- identity old (published, not in the records)"));
}

// ported: apply_identity.py tests/test_apply_identity.py::test_well_known_relay_change_is_drift
#[test]
fn well_known_relay_change_is_drift() {
    let live = "{\"relay\": \"wss://old\", \"identities\": {}}";
    let rendered = "{\"relay\": \"wss://new\", \"identities\": {}}";
    assert!(diff_well_known(live, rendered).contains("~ relay"));
}

// ported: apply_identity.py tests/test_apply_identity.py::test_identical_documents_are_in_sync
#[test]
fn identical_documents_are_in_sync() {
    let document = "{\"relay\": \"wss://x\", \"community_id\": \"c\", \"identities\": {\"alpha\": {\"key\": \"k\"}}}";
    assert_eq!(diff_well_known(document, document), "");
}

// ported: apply_identity.py tests/test_apply_identity.py::test_dns_values_are_compared_not_bytes
#[test]
fn dns_values_are_compared_not_bytes() {
    let mut live = BTreeMap::new();
    live.insert("alpha".to_owned(), "a".to_owned());
    let mut rendered = BTreeMap::new();
    rendered.insert("alpha".to_owned(), "a".to_owned());
    assert_eq!(diff_dns(&live, &rendered), "");
    rendered.insert("alpha".to_owned(), "b".to_owned());
    assert!(diff_dns(&live, &rendered).contains("~ alpha"));
}

// ported: apply_identity.py tests/test_apply_identity.py::test_rendered_dns_round_trips_through_the_live_shape
#[test]
fn rendered_dns_round_trips_through_the_live_shape() {
    let rendered = rendered();
    let snapshot = published_dns();
    // A live read returns exactly what the renderer would publish.
    assert_eq!(diff_dns(&snapshot, &snapshot), "");
    assert_eq!(
        snapshot.get("__srv__").map(String::as_str),
        Some("0 5 443 relay.example.test.")
    );
    let expected = format!(
        "v=v1; relay=relay.example.test; community={}; key={}",
        common::COMMUNITY,
        common::PUBLIC_ALPHA_B64
    );
    assert_eq!(
        snapshot.get("alpha").map(String::as_str),
        Some(expected.as_str())
    );
    assert_eq!(snapshot.len(), 3);
    // The round trip is exactly the zone: nothing in it was missed by the parse.
    assert_eq!(
        snapshot.len(),
        rendered
            .zone
            .lines()
            .filter(|line| !line.starts_with(';') && !line.is_empty())
            .count()
    );
}

// ported: apply_identity.py tests/test_apply_identity.py::test_a_matching_document_exits_zero
#[test]
fn a_matching_document_is_in_sync() {
    let render = rendered();
    let live = IdentityLive {
        well_known: Attempt::Read(render.well_known.clone()),
        dns: Attempt::Read(published_dns()),
    };
    let report = identity_drift(
        &render,
        &common::profile(),
        &common::identity_deployment(),
        &live,
    );
    assert_eq!(report.verdict(), Verdict::InSync);
}

// ported: apply_identity.py tests/test_apply_identity.py::test_a_changed_key_exits_two
#[test]
fn a_changed_key_is_drift_and_is_named() {
    let render = rendered();
    let changed = render
        .well_known
        .replace(common::PUBLIC_BETA, &"0".repeat(64));
    let live = IdentityLive {
        well_known: Attempt::Read(changed),
        dns: Attempt::Skipped,
    };
    let report = identity_drift(
        &render,
        &common::profile(),
        &common::identity_deployment(),
        &live,
    );
    assert_eq!(report.verdict(), Verdict::Drift);
    assert!(report.text().contains("~ identity beta changed"));
}

// The gotcha, not the reference: TXT chunks are unquoted individually and joined with nothing
// between them, so the value that comes back is the value that was published.
#[test]
fn live_chunks_are_joined_without_a_separator() {
    let chunks = vec![
        "\"v=v1; relay=re\"".to_owned(),
        "\"lay.example.test\"".to_owned(),
    ];
    assert_eq!(
        join_chunks(&chunks).expect("joined"),
        "v=v1; relay=relay.example.test"
    );

    let render = rendered();
    let mut published = published_dns();
    let split = published.get("alpha").map(|value| value.len() / 2);
    if let Some(split) = split
        && let Some(value) = published.get("alpha").cloned()
    {
        let (left, right) = value.split_at(split);
        let chunks = vec![format!("{left:?}"), format!("{right:?}")];
        published.insert("alpha".to_owned(), join_chunks(&chunks).expect("joined"));
    }
    let live = IdentityLive {
        well_known: Attempt::Skipped,
        dns: Attempt::Read(published),
    };
    assert_eq!(
        identity_drift(
            &render,
            &common::profile(),
            &common::identity_deployment(),
            &live
        )
        .verdict(),
        Verdict::InSync
    );
}

// The gotcha, not the reference: a name is recovered by removing the suffix and the zone, so a dotted
// owner would not be read as the label before the first dot.
#[test]
fn an_owner_is_read_by_stripping_the_known_suffix() {
    let zone = "_identity._tcp.example.test. 300 IN SRV 0 5 443 relay.example.test.\nsite.www._identity.example.test. 300 IN TXT \"v=v1\"\n";
    let snapshot = rendered_dns_snapshot(zone, &common::profile(), &common::identity_deployment())
        .expect("a snapshot");
    assert_eq!(snapshot.get("site.www").map(String::as_str), Some("v=v1"));
}

#[test]
fn an_unreadable_surface_is_drift_not_silence() {
    let render = rendered();
    let live = IdentityLive {
        well_known: Attempt::Unreadable("404".to_owned()),
        dns: Attempt::Unreadable("timeout".to_owned()),
    };
    let report = identity_drift(
        &render,
        &common::profile(),
        &common::identity_deployment(),
        &live,
    );
    assert_eq!(report.verdict(), Verdict::Drift);
    assert!(report.text().contains("unreadable: 404"));
    assert!(report.text().contains("unreadable: timeout"));
}

#[test]
fn a_document_that_is_not_json_is_reported_rather_than_compared() {
    let difference = diff_well_known("<html>maintenance</html>", "{}");
    assert!(difference.starts_with("published document is not JSON"));
}

#[test]
fn the_sources_name_the_answer() {
    assert_eq!(Source::Dns.as_str(), "dns");
    assert_eq!(Source::WellKnown.as_str(), "well-known");
    assert_eq!(Source::Cache.as_str(), "cache");
}
