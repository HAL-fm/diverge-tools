//! The structural promises: no dependency, no ambient authority, ASCII only.
//!
//! These are not behaviour tests. They are the rules the workspace contract (CONTRIBUTING.md sections 2
//! and 5) and the story's standing rules state, held as tests so that a later change that breaks one of
//! them fails here rather than in review.
//!
//! Estate vocabulary is not checked here: `scripts/naming-check.sh` is the gate's check for it, and a
//! second list of forbidden names in a test would be a copy that drifts. What is checked here is the
//! shape that keeps the vocabulary out in the first place -- no dependency that could carry a name in,
//! and no seam that could read one out of the environment.

use std::fs;
use std::path::{Path, PathBuf};

/// Every source file in the crate, tests included, except this one.
///
/// This file is exempt from its own rules because it reads the crate's own sources, which is exactly what
/// the ambient-authority rule forbids the crate from doing and permits a test to do.
fn sources() -> Vec<PathBuf> {
    fn walk(dir: &Path, found: &mut Vec<PathBuf>) {
        let Ok(entries) = fs::read_dir(dir) else {
            return;
        };
        let mut paths: Vec<PathBuf> = entries
            .filter_map(|entry| entry.ok())
            .map(|e| e.path())
            .collect();
        paths.sort();
        for path in paths {
            if path.is_dir() {
                walk(&path, found);
            } else if path.extension().is_some_and(|extension| extension == "rs")
                && path.file_name().is_some_and(|name| name != "guards.rs")
            {
                found.push(path);
            }
        }
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut found = Vec::new();
    walk(&root.join("src"), &mut found);
    walk(&root.join("tests"), &mut found);
    assert!(found.len() > 5, "the walk found the crate's own sources");
    found
}

// The story's rule: no runtime dependency, so the manifest declares none. A dev-dependency would be
// allowed, and this crate needs none of those either.
#[test]
fn the_crate_has_no_dependencies() {
    let manifest = fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml"))
        .expect("the crate has a manifest");
    for section in [
        "[dependencies]",
        "[dev-dependencies]",
        "[build-dependencies]",
    ] {
        assert!(
            !manifest.contains(section),
            "the manifest declares {section}, and this crate plans with arithmetic only"
        );
    }
    assert!(manifest.contains("edition.workspace = true"));
    assert!(manifest.contains("license.workspace = true"));
}

// The story's rule and CONTRIBUTING.md section 5: no environment, no process, no socket, no filesystem,
// no clock and no randomness in the crate. Everything arrives as an argument or through a trait.
#[test]
fn the_sources_hold_no_ambient_authority() {
    let forbidden = [
        "std::env",
        "std::process",
        "std::net",
        "std::fs",
        "std::time",
        "std::thread",
        "rand::",
        "SystemTime",
        "Instant",
    ];
    for path in sources() {
        let text = fs::read_to_string(&path).expect("a source file is readable");
        for token in forbidden {
            assert!(
                !text.contains(token),
                "{} mentions {token}: this crate plans and never acts",
                path.display()
            );
        }
    }
}

// The story's rule: ASCII only, in code and in comments. A curly quote or an em dash in a doc comment
// is a leak the naming check does not catch.
#[test]
fn every_source_file_is_ascii() {
    for path in sources() {
        let bytes = fs::read(&path).expect("a source file is readable");
        assert!(
            bytes.iter().all(u8::is_ascii),
            "{} holds a non-ASCII byte",
            path.display()
        );
    }
}

/// Every default template parses.
///
/// `LandingStyle::new` builds its templates without checking them, which is sound only while the
/// strings it names are well formed. This is the check that keeps that true, and it is here rather
/// than on the constructor so that a malformed default is a failing test instead of a panic on a path
/// every caller takes.
#[test]
fn every_default_template_is_well_formed() {
    use landing_evidence::{LandingStyle, Template};

    let style = LandingStyle::new();
    let all = [
        ("commit message", &style.commit_message),
        ("pull request title", &style.pull_request_title),
        ("pull request body", &style.pull_request_body),
        ("receipt marker", &style.receipt_marker),
        ("receipt body", &style.receipt_body),
        ("checkpoint message", &style.checkpoint_message),
    ];
    for (label, template) in all {
        Template::new(template.source())
            .unwrap_or_else(|error| panic!("the default {label} template is malformed: {error}"));
    }
}
