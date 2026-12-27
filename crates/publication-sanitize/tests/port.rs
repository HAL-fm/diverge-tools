//! The reference's own checks, one test per numbered section of its suite.
//!
//! The reference ran these against one throwaway tree and its own rule set. The fixture here is this
//! crate's inert one (see `tests/support`), so the values differ while the behaviour is the same one
//! the reference asserted. Each test names the section it ports and keeps the reference's own check
//! wording in a comment, so a reviewer can pair them up line by line.

mod support;

use publication_sanitize::{Published, Tree, WithheldReason, rewrite, verify};

use support::{allow_of, publication_of, rules_of, tree_of, vectors};

fn published() -> Published {
    let vectors = vectors();
    publication_of(&vectors)
        .run(&tree_of(&vectors["files"]))
        .expect("the fixture tree stages")
}

fn body(tree: &Tree, path: &str) -> String {
    tree.get(&support::path(path))
        .unwrap_or_else(|| panic!("{path} did not ship"))
        .to_owned()
}

#[test]
fn the_named_substitutions_happen() {
    // ported: tests/test_sanitize_public.py::main "1. The house pattern is planted, and the named
    // substitutions happen:"
    let vectors = vectors();
    let published = published();
    assert!(published.is_clean());

    // "sanitize exits 0 on a clean tree"
    assert_eq!(published.exit_code(), 0);

    let fleet = body(published.tree(), "docs/fleet.md");
    // "hostname replaced"
    assert!(!fleet.contains("secret-alpha"));
    assert!(fleet.contains("primary-node"));
    // "address mapped into the documentation range, host octet preserved"
    assert!(fleet.contains("192.0.2.7"), "{fleet}");
    assert!(fleet.contains("198.51.100.9"), "{fleet}");
    // "subdomained domain replaced"
    assert!(fleet.contains("chat.fixture.example"), "{fleet}");
    // "handle replaced": the replacement README carries no handle at all, and the file that does
    // carry one got the stand-in.
    let readme = body(published.tree(), "README.md");
    assert!(!readme.contains("ops-handle"), "{readme}");
    let adr = body(published.tree(), "docs/adr/002-adr.md");
    assert!(adr.contains("handle-standin"), "{adr}");

    // The fixture's own ground truth: the reference's recorded output, which these assertions are
    // reading the same values out of.
    let recorded = support::case(&vectors, "clean_publish");
    assert_eq!(
        Some(fleet.as_str()),
        recorded["files"]["docs/fleet.md"].as_str()
    );
}

#[test]
fn mapping_is_stable() {
    // ported: tests/test_sanitize_public.py::main "2. Mapping is stable - the same address always
    // becomes the same address:"
    let vectors = vectors();
    let rules = rules_of(&vectors);
    let tree = Tree::from_files([(
        "a.md",
        "10.30.40.7 and 10.30.40.7 and 10.30.40.9 and 10.30.40.7\n",
    )])
    .expect("a fixture tree");
    let (out, summary) = rewrite(&tree, &rules).expect("the rules apply");
    let text = body(&out, "a.md");

    // "repeat of one address is identical"
    assert_eq!(text.matches("192.0.2.7").count(), 3, "{text}");
    // "different host keeps its octet"
    assert!(text.contains("192.0.2.9"), "{text}");
    assert_eq!(summary.substitutions, 4);
    // No counter and no memory: what the seventh octet became does not depend on the third.
    assert!(!text.contains("192.0.2.8"), "{text}");
}

#[test]
fn idempotence() {
    // ported: tests/test_sanitize_public.py::main "3. Idempotence - sanitizing the output again is a
    // no-op:"
    let vectors = vectors();
    let rules = rules_of(&vectors);
    let published = published();
    let (again, summary) = rewrite(published.tree(), &rules).expect("the rules apply");
    // "second pass changes nothing"
    assert_eq!(summary.substitutions, 0);
    assert_eq!(&again, published.tree());
}

#[test]
fn excluded_files_never_reach_the_output() {
    // ported: tests/test_sanitize_public.py::main "4. Excluded files never reach the output:"
    let vectors = vectors();
    let staged = publication_sanitize::stage(&tree_of(&vectors["files"]), &allow_of(&vectors))
        .expect("the fixture tree stages");

    // "the rule set is excluded": a file that would leak its own patterns does not ship.
    assert!(!staged.tree().covers(&support::path("tools/rules.json")));
    // "the publishing tool itself is excluded"
    assert!(!staged.tree().covers(&support::path("tools/publish.py")));

    // And the reason is on the record rather than implied.
    let reasons: Vec<(&str, WithheldReason)> = staged
        .withheld()
        .iter()
        .map(|entry| (entry.path.as_str(), entry.reason))
        .collect();
    assert!(reasons.contains(&("tools/rules.json", WithheldReason::Excluded)));
    assert!(reasons.contains(&("tools/publish.py", WithheldReason::Excluded)));
    // A directory exclusion takes the directory's contents with it.
    assert!(!staged.tree().covers(&support::path("docs/adr/private")));
    assert!(
        reasons
            .iter()
            .any(|(path, reason)| *path == "docs/adr/private/003-draft.md"
                && *reason == WithheldReason::Excluded)
    );
}

#[test]
fn a_planted_leak_is_caught_by_the_verifier() {
    // ported: tests/test_sanitize_public.py::main "5. A planted leak is caught by the verifier:"
    let vectors = vectors();
    let rules = rules_of(&vectors);
    let leaked = Tree::from_files([("doc.md", "the box at 10.30.40.9 and secret-alpha\n")])
        .expect("a fixture tree");
    let findings = verify(&leaked, &rules).expect("the fixture rule set verifies");
    let kinds: Vec<&str> = findings
        .iter()
        .map(|finding| finding.kind.as_str())
        .collect();

    // "a private address is detected"
    assert!(kinds.contains(&"address"), "{kinds:?}");
    // "the hostname is detected"
    assert!(kinds.contains(&"hostname"), "{kinds:?}");
    // "findings name the file"
    assert!(
        findings
            .iter()
            .all(|finding| finding.path.as_str() == "doc.md")
    );
}

#[test]
fn a_surviving_forbidden_pattern_makes_the_run_fail_closed() {
    // ported: tests/test_sanitize_public.py::main "6. A surviving forbidden pattern makes the run
    // fail closed:"
    // A stand-in that contains the word it replaces: the rule fires, the substitution is counted, and
    // the pattern is still there afterwards.
    let rules = publication_sanitize::RuleSet::new(
        vec![
            publication_sanitize::Rule::new(
                "hostname",
                "word:secret-alpha",
                "text:secret-alpha-two",
            )
            .expect("a rule"),
        ],
        vec![
            publication_sanitize::Forbidden::new("hostname", "word:secret-alpha", "survived")
                .expect("a forbidden pattern"),
        ],
    )
    .expect("a valid rule set");
    let plane = Tree::from_files([("doc.md", "secret-alpha\n")]).expect("a fixture tree");
    let (out, summary) = rewrite(&plane, &rules).expect("the rules apply");
    assert_eq!(summary.substitutions, 1);
    assert!(body(&out, "doc.md").contains("secret-alpha"));
    let findings = verify(&out, &rules).expect("the rules can verify");
    assert_eq!(findings.len(), 1);
    assert_eq!(findings[0].matched, "secret-alpha");
}

#[test]
fn the_report_says_what_would_change_before_it_changes() {
    // ported: tests/test_sanitize_public.py::main "7. The report says what would change before it
    // changes:"
    let published = published();
    let report = published.report();
    // "the report has a substitution count"
    assert!(report.rewrite.substitutions > 0);
    // "the report lists rules by kind"
    assert!(
        report
            .rewrite
            .by_rule
            .keys()
            .any(|key| key.starts_with("hostname:")),
        "{:?}",
        report.rewrite.by_rule
    );
    // "the report marks the tree publishable"
    assert!(published.is_clean());
    assert!(report.summary().starts_with("sanitized "));
}
