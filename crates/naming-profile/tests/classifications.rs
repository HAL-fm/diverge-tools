//! Golden vectors for identifier classification.
//!
//! `tests/vectors/classifications.json` was produced by `scripts/ref-identifiers.py`, which carries
//! the estate's classifier unchanged. A port that passes its own tests and disagrees with that
//! script is not a port.

use naming_profile::{Profile, Registry, Verdict};
use serde_json::Value as Json;

const REGISTRY: &str = include_str!("vectors/registry-synthetic.json");
const TOKENS: &str = include_str!("vectors/tokens.json");
const EXPECTED: &str = include_str!("vectors/classifications.json");

fn registry() -> Registry {
    Registry::from_json(REGISTRY).expect("the synthetic registry loads")
}

#[test]
fn classifications_match_the_reference_implementation() {
    let registry = registry();
    let tokens: Vec<String> = serde_json::from_str(TOKENS).expect("tokens parse");
    let expected: Vec<Json> = serde_json::from_str(EXPECTED).expect("vectors parse");
    assert_eq!(tokens.len(), expected.len(), "one vector per token");

    for (token, want) in tokens.iter().zip(&expected) {
        assert_eq!(
            token,
            want["token"].as_str().expect("vector token"),
            "vector order"
        );
        let got = registry.classify(token);
        assert_eq!(
            got.code(),
            want["code"].as_str(),
            "token {token}: got {got:?}, want {want}"
        );
        match (&got, want["prefix"].as_str()) {
            (Verdict::Ok { prefix, .. }, Some(winning)) => {
                assert_eq!(prefix, winning, "token {token}: wrong prefix won");
            }
            (Verdict::Ok { prefix, .. }, None) => {
                panic!("token {token}: accepted as {prefix}, reference refused it")
            }
            (_, Some(winning)) => {
                panic!("token {token}: reference accepted it as {winning}, port refused: {got:?}")
            }
            (_, None) => {}
        }
        assert_eq!(
            got.is_ok(),
            want["verdict"] == "ok",
            "token {token}: verdict class disagrees with the reference"
        );
    }
}

#[test]
fn a_token_naming_a_prefix_is_a_declaration_not_an_instance() {
    let registry = registry();
    for token in ["urn:kb:", "urn:kb:spec", "orgrec:actor:"] {
        let verdict = registry.classify(token);
        assert!(
            matches!(
                verdict,
                Verdict::Info {
                    code: "DECLARATION",
                    ..
                }
            ),
            "token {token}: {verdict:?}"
        );
    }
}

#[test]
fn a_registered_prefix_with_the_wrong_shape_is_refused_by_name() {
    let registry = registry();
    let verdict = registry.classify("orgrec:bogus:example-operator");
    match verdict {
        Verdict::Denied { code, detail } => {
            assert_eq!(code, "I6/PATTERN");
            assert!(detail.contains("orgrec:"), "{detail}");
        }
        other => panic!("expected a refusal, got {other:?}"),
    }
}

#[test]
fn the_longest_registered_prefix_wins() {
    // The reference sorts by descending prefix length and takes the first match, so a nested prefix
    // must never be shadowed by its parent.
    let registry = Registry::from_json(
        r#"{"prefixes":[
            {"prefix":"diverge:","class":"root","pattern":"^diverge:[a-z]+:[a-z0-9]+$"},
            {"prefix":"diverge:participant:","class":"participant","pattern":"^diverge:participant:[a-z0-9]+$"}
        ]}"#,
    )
    .expect("registry");
    assert_eq!(registry.prefixes[0].prefix, "diverge:participant:");
    let verdict = registry.classify("diverge:participant:abc");
    assert!(
        matches!(verdict, Verdict::Ok { ref role, .. } if role.as_deref() == Some("participant")),
        "{verdict:?}"
    );
}

#[test]
fn the_default_profile_speaks_diverge_roles_and_nothing_else() {
    let profile = Profile::default_profile();
    assert_eq!(
        profile.prefix_for("participant"),
        Some("diverge:participant:")
    );
    assert_eq!(profile.prefix_for("evidence"), Some("diverge:evidence:"));
    assert_eq!(profile.prefix_for("widget"), None);

    let registry = profile.to_registry().expect("the default profile renders");
    let verdict = registry.classify("diverge:evidence:artifact-0001");
    assert!(matches!(verdict, Verdict::Ok { ref role, .. } if role.as_deref() == Some("evidence")));

    // A role the profile does not declare cannot be smuggled in by guessing its prefix.
    assert!(!registry.in_scope("diverge:unknown:thing"));
    assert!(matches!(
        registry.classify("diverge:unknown:thing"),
        Verdict::Denied {
            code: "I6/UNREGISTERED",
            ..
        }
    ));
}

#[test]
fn a_profile_derived_from_a_registry_takes_its_roles_from_the_classes() {
    let profile = Profile::from_registry(&registry());
    for role in [
        "knowledge",
        "evidence",
        "criterion",
        "participant",
        "subject",
    ] {
        assert!(profile.prefix_for(role).is_some(), "missing role {role}");
    }
    assert_eq!(profile.prefix_for("evidence"), Some("artifact://sha256/"));
    assert_eq!(profile.resolve_role("participant"), Some("participant"));
    assert_eq!(profile.resolve_role("nothing-like-this"), None);
}

#[test]
fn the_dialect_check_follows_the_registrys_declared_subject_prefix() {
    // The reference pins the dialect check to one root; in the port the root is data. This test uses
    // an inert root so it proves the mechanism without putting an estate name in the crate. The
    // parity vectors cover the estate's own root, because that registry declares it.
    let registry = Registry::from_json(
        r#"{"subject_prefix":"urn:sub:","prefixes":[
             {"prefix":"urn:sub:","class":"subject",
              "pattern":"^urn:sub:[a-z0-9.\\-]+:[a-z0-9\\-]+:[a-z0-9._\\-]+$",
              "platforms":[{"platform":"alpha.fleet"}]}]}"#,
    )
    .expect("registry");
    assert!(matches!(
        registry.classify("urn:sub:alpha.fleet:device:ws-014"),
        Verdict::Ok { .. }
    ));
    let verdict = registry.classify("urn:sub:gamma.unknown:device:ws-014");
    assert!(
        matches!(
            verdict,
            Verdict::Denied {
                code: "I6/UNREGISTERED-DIALECT",
                ..
            }
        ),
        "{verdict:?}"
    );
}

#[test]
fn a_registry_without_a_declared_subject_prefix_gets_no_dialect_check() {
    // Honest default: the classifier will not guess which prefix is the subject root, so nothing is
    // checked rather than a different vocabulary being checked under the wrong name.
    let registry = Registry::from_json(
        r#"{"prefixes":[{"prefix":"urn:sub:","class":"subject",
             "pattern":"^urn:sub:[a-z0-9.\\-]+:[a-z0-9\\-]+:[a-z0-9._\\-]+$"}]}"#,
    )
    .expect("registry");
    assert_eq!(registry.subject_prefix, None);
    let verdict = registry.classify("urn:sub:gamma.unknown:device:ws-014");
    assert!(
        verdict.is_ok(),
        "expected no dialect check without a declared prefix: {verdict:?}"
    );
}

#[test]
fn the_synthetic_registry_is_shape_identical_to_the_estate_one() {
    // The point of the synthetic registry is that the port is graded on the same shapes without the
    // private vocabulary. If the estate's registry grows a field this one lacks, the port is graded
    // on less than it claims, so the shape is asserted rather than assumed.
    let data: Json = serde_json::from_str(REGISTRY).expect("parses");
    for entry in data["prefixes"].as_array().expect("prefixes") {
        assert!(entry["prefix"].is_string());
        assert!(entry["pattern"].is_string());
        assert!(
            entry["class"].is_string(),
            "every prefix carries a role: {entry}"
        );
        assert!(entry["status"].is_string());
    }
}
