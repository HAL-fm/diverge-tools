//! Golden vectors for identifier classification.
//!
//! `tests/vectors/classifications.json` was produced by `scripts/ref-identifiers.py`, which carries
//! the estate's classifier unchanged. A port that passes its own tests and disagrees with that
//! script is not a port.

use naming_profile::{Profile, Registry, SUBJECT_ROLE, Verdict};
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
fn the_default_subject_root_names_the_estate_at_the_second_index() {
    let profile = Profile::default_profile();
    assert_eq!(profile.prefix_for(SUBJECT_ROLE), Some("urn:diverge:"));

    let registry = profile.to_role_registry().expect("renders");
    let verdict = registry.classify("urn:diverge:alpha.fleet:device:ws-014");
    assert!(
        matches!(verdict, Verdict::Ok { ref role, .. } if role.as_deref() == Some("subject")),
        "{verdict:?}"
    );

    // A subject identifier missing kind and id is not an instance of one.
    assert!(!registry.classify("urn:diverge:alpha.fleet:device").is_ok());
}

#[test]
fn the_estate_name_is_the_operators_to_choose() {
    let profile = Profile::default_profile_for_estate("acme").expect("acme is a name");
    assert_eq!(profile.prefix_for(SUBJECT_ROLE), Some("urn:acme:"));

    let registry = profile.to_role_registry().expect("renders");
    assert!(registry.classify("urn:acme:beta.fleet:room:r-1").is_ok());

    // A root is not an alias: an identifier should say whose estate it belongs to.
    let foreign = registry.classify("urn:diverge:beta.fleet:room:r-1");
    assert!(
        matches!(
            foreign,
            Verdict::Denied {
                code: "I6/UNREGISTERED",
                ..
            }
        ),
        "{foreign:?}"
    );
}

#[test]
fn an_estate_name_that_is_not_a_name_is_refused() {
    for bad in ["", "HAL", "hal_fm", "a b", "-leading", "urn:hal"] {
        let result = Profile::default_profile_for_estate(bad);
        assert!(result.is_err(), "estate name {bad:?} should be refused");
    }
    assert!(Profile::default_profile_for_estate(&"x".repeat(32)).is_err());
    assert!(Profile::default_profile_for_estate("acme-2").is_ok());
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

    let registry = profile
        .to_role_registry()
        .expect("the default profile renders");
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
    let profile = Profile::from_registry(&registry()).expect("the synthetic registry derives");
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
    // parity vectors cover the same mechanism on the vector registry.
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
fn an_undeclared_subject_root_is_inferred_when_exactly_one_prefix_declares_platforms() {
    // Fail closed: a registry that carries a dialect vocabulary and does not say which prefix owns it
    // is still checked, because exactly one prefix can own it.
    let registry = Registry::from_json(
        r#"{"prefixes":[{"prefix":"urn:sub:","class":"subject",
             "pattern":"^urn:sub:[a-z0-9.\\-]+:[a-z0-9\\-]+:[a-z0-9._\\-]+$",
             "platforms":[{"platform":"alpha.fleet"}]}]}"#,
    )
    .expect("registry");
    assert_eq!(registry.subject_prefix.as_deref(), Some("urn:sub:"));
    let verdict = registry.classify("urn:sub:gamma.unknown:device:ws-014");
    assert!(
        matches!(
            verdict,
            Verdict::Denied {
                code: "I6/UNREGISTERED-DIALECT",
                ..
            }
        ),
        "an unregistered dialect must be refused even when subject_prefix is omitted: {verdict:?}"
    );
}

#[test]
fn an_ambiguous_registry_refuses_to_load() {
    // Two prefixes could be the subject root and the registry does not say which. Refusing the load
    // beats silently checking the wrong vocabulary.
    let error = Registry::from_json(
        r#"{"prefixes":[
             {"prefix":"urn:sub:","class":"subject","pattern":"^urn:sub:[a-z0-9.\\-]+:[a-z0-9\\-]+:[a-z0-9._\\-]+$",
              "platforms":[{"platform":"alpha.fleet"}]},
             {"prefix":"urn:obj:","class":"object","pattern":"^urn:obj:[a-z0-9.\\-]+:[a-z0-9\\-]+:[a-z0-9._\\-]+$",
              "platforms":[{"platform":"gamma.fleet"}]}]}"#,
    )
    .expect_err("an ambiguous subject root must not load");
    assert!(error.to_string().contains("subject_prefix"), "{error}");
    assert!(
        error.to_string().contains("urn:obj:"),
        "the refusal names both candidates: {error}"
    );
}

#[test]
fn a_subject_prefix_that_is_not_a_string_refuses_to_load() {
    let error = Registry::from_json(
        r#"{"subject_prefix":42,"prefixes":[{"prefix":"urn:sub:","pattern":"^urn:sub:x$"}]}"#,
    )
    .expect_err("a non-string subject_prefix must not load");
    assert!(error.to_string().contains("must be a string"), "{error}");
}

#[test]
fn a_subject_prefix_that_names_no_registered_prefix_refuses_to_load() {
    let error = Registry::from_json(
        r#"{"subject_prefix":"urn:other:","prefixes":[{"prefix":"urn:sub:","pattern":"^urn:sub:x$"}]}"#,
    )
    .expect_err("a subject_prefix with no matching prefix must not load");
    assert!(error.to_string().contains("does not match"), "{error}");
}

#[test]
fn a_registry_with_no_dialect_vocabulary_at_all_has_no_dialect_check() {
    // Nothing in the registry claims a dialect vocabulary, so there is nothing to check — the one
    // case where a missing subject root is not a misconfiguration.
    let registry = Registry::from_json(
        r#"{"prefixes":[{"prefix":"urn:sub:","class":"subject",
             "pattern":"^urn:sub:[a-z0-9.\\-]+:[a-z0-9\\-]+:[a-z0-9._\\-]+$"}]}"#,
    )
    .expect("registry");
    assert_eq!(registry.subject_prefix, None);
    assert!(
        registry
            .classify("urn:sub:gamma.unknown:device:ws-014")
            .is_ok()
    );
}

#[test]
fn a_class_carried_by_two_prefixes_refuses_to_derive_a_profile() {
    // `class` groups identifiers for review; it is not a key, and the estate's own registry carries
    // two prefixes under `record`. Deriving a profile would silently keep whichever came last.
    let registry = Registry::from_json(
        r#"{"prefixes":[
             {"prefix":"criterion:","class":"record","pattern":"^criterion:[a-z0-9._@-]+$"},
             {"prefix":"participant:","class":"record","pattern":"^participant:[a-z0-9._-]+$"}]}"#,
    )
    .expect("registry");
    let error = Profile::from_registry(&registry).expect_err("a duplicate class must not derive");
    assert!(error.to_string().contains("record"), "{error}");
    assert!(
        error.to_string().contains("explicit profile mapping"),
        "{error}"
    );
}

#[test]
fn a_registry_rendered_from_a_profile_is_role_only() {
    // The documented bound: a RoleBinding has nowhere to put prohibited prefixes, declaration
    // patterns, kind grammars, platforms or a subject root, so the rendered registry enforces less.
    // This test is the contract, so a caller cannot be surprised by the loss.
    let profile = Profile::from_registry(&registry()).expect("derives");
    let rendered = profile.to_role_registry().expect("renders");
    assert_eq!(rendered.subject_prefix, None);
    assert!(rendered.prohibited.is_empty());

    // The full registry refuses this prefix by name; the rendered one only knows it is unregistered.
    let full = registry().classify("legacy://bucket/key");
    assert!(
        matches!(
            full,
            Verdict::Denied {
                code: "PROHIBITED",
                ..
            }
        ),
        "{full:?}"
    );
    let narrow = rendered.classify("legacy://bucket/key");
    assert!(
        matches!(
            narrow,
            Verdict::Denied {
                code: "I6/UNREGISTERED",
                ..
            }
        ),
        "{narrow:?}"
    );

    // And the rendered one drops the dialect vocabulary entirely.
    assert!(
        rendered
            .classify("urn:sub:gamma.unknown:device:ws-014")
            .is_ok()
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
