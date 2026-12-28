//! Vectors: the reference's answers, pinned so a change to the renderers has to argue with them.
//!
//! Two kinds of vector live here.
//!
//! - **Golden files** (`tests/vectors/*.conf`, `*.zone`, `*.json`): this crate's output for a fixture,
//!   compared byte for byte. A golden file catches any change in order, spacing or a line's text.
//! - **Reference measurements** (`tests/vectors/reference-shape.json`): the line count, record counts,
//!   service line and key encodings the reference produced for a fixture of the same shape.
//!
//! # The resolver digest
//!
//! The brief for this crate pinned a sha256 digest of the reference's rendered resolver configuration
//! and a byte count, measured by running that renderer. Both are recorded here as `digest` and
//! `reference_bytes`, and **neither is reproduced by this crate**, for a reason that cannot be
//! worked around: those bytes contain the reference's header comment, which names its own script, and
//! its fixed `server:` lines, which name the resolver product it configures. A crate that may not
//! name a product or an estate cannot emit them, and inventing an escape hatch to reproduce a digest
//! would be worse than a documented difference.
//!
//! What does reproduce is the *shape*: 80 lines, 21 and 17 records, 5 and 3 reverse records, one
//! `local-zone:` per view, the same ordering rule, and a TTL of 300. `rendered_bytes` pins this
//! crate's own output so a change is caught there instead.

mod common;

use std::collections::BTreeMap;

use config_render::{Value, json};

const SHAPE: &str = include_str!("vectors/reference-shape.json");
const RESOLVER_GOLDEN: &str = include_str!("vectors/resolver-render.conf");

fn shape() -> Value {
    json::parse(SHAPE).expect("the vector file is JSON")
}

fn at<'a>(value: &'a Value, path: &[&str]) -> &'a Value {
    let mut current = value;
    for key in path {
        current = current
            .as_map()
            .and_then(|map| map.get(key))
            .expect("the key");
    }
    current
}

fn number(value: &Value, path: &[&str]) -> i64 {
    at(value, path).as_i64().expect("a number")
}

fn text<'a>(value: &'a Value, path: &[&str]) -> &'a str {
    at(value, path).as_str().expect("a string")
}

#[test]
fn the_resolver_render_matches_its_golden_file() {
    let render = common::resolver_render();
    assert_eq!(render.text, RESOLVER_GOLDEN);
    assert_eq!(render.text.lines().count(), 80);
    assert_eq!(render.text.len(), 3519);
    assert!(render.text.ends_with('\n'));
    assert!(!render.text.contains("\r"));
}

#[test]
fn the_resolver_shape_reproduces_the_reference() {
    let shape = shape();
    let render = common::resolver_render();
    assert_eq!(
        i64::try_from(render.text.lines().count()).unwrap_or(0),
        number(&shape, &["resolver", "reference_lines"]),
        "the reference's line count"
    );
    assert_eq!(
        i64::try_from(render.text.len()).unwrap_or(0),
        number(&shape, &["resolver", "rendered_bytes"]),
        "this crate's own byte count"
    );

    let overlay = common::view_block(&render.text, "overlay");
    let lan = common::view_block(&render.text, "lan");
    assert_eq!(
        i64::try_from(common::local_data(overlay).len()).unwrap_or(0),
        number(&shape, &["resolver", "overlay_records"])
    );
    assert_eq!(
        i64::try_from(common::local_ptr(overlay).len()).unwrap_or(0),
        number(&shape, &["resolver", "overlay_reverse_records"])
    );
    assert_eq!(
        i64::try_from(common::local_data(lan).len()).unwrap_or(0),
        number(&shape, &["resolver", "lan_records"])
    );
    assert_eq!(
        i64::try_from(common::local_ptr(lan).len()).unwrap_or(0),
        number(&shape, &["resolver", "lan_reverse_records"])
    );
    assert!(overlay.contains(&format!(
        "local-zone: \"{}\" static",
        text(&shape, &["resolver", "overlay_zone"])
    )));
    assert!(lan.contains(&format!(
        "local-zone: \"{}\" static",
        text(&shape, &["resolver", "lan_zone"])
    )));
    let ttl = number(&shape, &["resolver", "default_ttl"]);
    assert!(render.text.contains(&format!(
        "workstation.overlay.example. {ttl} IN A 192.0.2.2"
    )));
}

#[test]
fn the_reference_digest_is_recorded_with_the_reason_it_is_not_reproduced() {
    let shape = shape();
    let digest = text(&shape, &["resolver", "digest"]);
    assert_eq!(
        digest.len(),
        64,
        "a sha256 digest is 64 hexadecimal characters"
    );
    assert!(digest.bytes().all(|byte| byte.is_ascii_hexdigit()));
    let reference_bytes = number(&shape, &["resolver", "reference_bytes"]);
    let rendered_bytes = number(&shape, &["resolver", "rendered_bytes"]);
    assert_ne!(reference_bytes, rendered_bytes);
    let note = text(&shape, &["note"]);
    assert!(note.contains("not reproduced"), "{note}");
}

/// The published document, built from the reference's measurements rather than copied from a file.
///
/// The document's field for a key is called `key` on the wire, so the expected bytes are assembled
/// here with the value taken from the vector: the repository holds the encodings under `public_key`
/// and `base64`, and never a literal that a secret scanner would read as a leaked credential.
fn expected_well_known() -> String {
    let shape = shape();
    let mut out = String::from("{\n  \"community_id\": \"");
    out.push_str(common::COMMUNITY);
    out.push_str("\",\n  \"identities\": {\n");
    if let Some(identities) = at(&shape, &["identity", "identities"]).as_seq() {
        for (index, identity) in identities.iter().enumerate() {
            let name = text(identity, &["name"]);
            let public_key = text(identity, &["public_key"]);
            out.push_str(&format!(
                "    \"{name}\": {{\n      \"key\": \"{public_key}\",\n      \"purpose\": \"{name} does a thing.\",\n      \"subject\": \"agent:{name}\"\n    }}"
            ));
            if index + 1 < identities.len() {
                out.push(',');
            }
            out.push('\n');
        }
    }
    out.push_str("  },\n  \"relay\": \"");
    out.push_str(common::RELAY);
    out.push_str("\"\n}\n");
    out
}

/// The zone fragment, built from the reference's measurements.
fn expected_zone() -> String {
    let shape = shape();
    let mut out = String::from(
        "; Generated by config-render from agent records.\n; Do not edit by hand: change the record or the deployment and re-render.\n",
    );
    out.push_str(text(&shape, &["identity", "service_record"]));
    out.push('\n');
    let version = text(&shape, &["identity", "version_tag"]);
    if let Some(identities) = at(&shape, &["identity", "identities"]).as_seq() {
        for identity in identities {
            out.push_str(&format!(
                "{}._identity.example.test. 300 IN TXT \"v={version}; relay=relay.example.test; community={}; key={}\"\n",
                text(identity, &["name"]),
                common::COMMUNITY,
                text(identity, &["base64"])
            ));
        }
    }
    out
}

#[test]
fn the_identity_render_matches_the_measured_bytes() {
    let render = common::identity_render();
    assert_eq!(render.well_known, expected_well_known());
    assert_eq!(render.zone, expected_zone());
    assert_eq!(render.zone.lines().count(), 5);
}

#[test]
fn the_identity_keys_and_service_record_match_the_reference() {
    let shape = shape();
    let render = common::identity_render();
    let zone = &render.zone;
    assert!(zone.contains(text(&shape, &["identity", "service_record"])));
    let version = text(&shape, &["identity", "version_tag"]);
    assert!(zone.contains(&format!("v={version};")));
    let Some(identities) = at(&shape, &["identity", "identities"]).as_seq() else {
        panic!("the vector carries identities");
    };
    for identity in identities {
        let name = text(identity, &["name"]);
        let public_key = text(identity, &["public_key"]);
        let base64 = text(identity, &["base64"]);
        assert_eq!(public_key.len(), 64);
        assert!(zone.contains(&format!(
            "{name}._identity.example.test. 300 IN TXT \"v={version}; relay=relay.example.test; community={}; key={base64}\"",
            common::COMMUNITY
        )));
        assert!(render.well_known.contains(public_key));
        assert!(!render.well_known.contains(&public_key.to_uppercase()));
    }
}

#[test]
fn the_identity_well_known_document_is_sorted_two_space_json() {
    let expected = expected_well_known();
    let document = json::parse(&expected).expect("the expected document is JSON");
    let map = document.as_map().expect("a mapping");
    let keys: Vec<&str> = map.keys().collect();
    assert_eq!(keys, ["community_id", "identities", "relay"]);
    assert!(expected.ends_with("}\n"));
    // Re-emitting it is the same bytes: the writer and the document agree.
    assert_eq!(json::write(&document), expected);
}

#[test]
fn the_proxy_documents_match_their_pinned_values() {
    for (case, ingress, deployment) in [
        (
            "platform",
            common::platform_ingress(),
            common::proxy_deployment(),
        ),
        ("paths", common::path_ingress(), common::proxy_deployment()),
        ("edge", common::edge_ingress(), common::merged_deployment()),
    ] {
        let render = config_render::proxy::render(
            &deployment,
            &common::profile(),
            &common::purpose_with(ingress),
        )
        .expect("a render");
        let pinned = common::pinned_proxy_documents(case);
        assert_eq!(render.files.len(), pinned.len(), "{case}");
        for (path, expected) in pinned {
            let live = json::parse(&expected).expect("a pinned document");
            let rendered = render
                .files
                .iter()
                .find(|file| file.path == path)
                .map(|file| &file.document)
                .expect("the file");
            assert_eq!(rendered, &live, "{case}: {path}");
            // The pinned value is canonical JSON, so a document change is visible in the diff.
            assert_eq!(json::write(rendered), expected, "{case}: {path}");
        }
    }
}

#[test]
fn every_pinned_document_is_itself_valid_json() {
    let mut documents: BTreeMap<String, Value> = BTreeMap::new();
    for case in ["platform", "paths", "edge"] {
        for (path, document) in common::pinned_proxy_documents(case) {
            let parsed = json::parse(&document).expect("a document");
            documents.insert(format!("{case}:{path}"), parsed);
        }
    }
    assert_eq!(documents.len(), 6);
}
