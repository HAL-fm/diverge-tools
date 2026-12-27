//! The port against the reference's own answers.
//!
//! `tests/vectors/reference.json` is the reference sanitizer run over an inert fixture tree, recorded
//! case by case: what it published, what it counted, what it refused, and how it printed the refusal.
//! The fixture is invented for this crate: the tree paths, the rule patterns, the stand-ins and the
//! addresses are all inert, and the note at the top of the file says so, because the one thing this
//! crate must never do is carry a value out of the rule set it was written to enforce.
//!
//! Each test below names the case it grades and asserts the **reference's** answer before the port's,
//! so a regenerated vector that moves is a test failure rather than a quietly updated expectation.
//!
//! Regenerate by running the reference sanitizer over the fixture in `files`, `allow_list` and `rules`;
//! each rule's `regex` is what the reference was told, and `pattern`/`stand_in` is the same rule in
//! this crate's typed spec.

mod support;

use std::collections::BTreeSet;

use publication_sanitize::{
    AllowList, Publication, Published, Refusal, Rule, RuleSet, rewrite, stage, verify,
};

use support::{
    allow_of, case, expected_by_rule, forbidden_of, number, path, publication_of, rewrites_of,
    rules_of, strings, text, tree_of, vectors,
};

#[test]
fn the_port_publishes_the_bytes_the_reference_published() {
    let vectors = vectors();
    let recorded = case(&vectors, "clean_publish");
    let published = publication_of(&vectors)
        .run(&tree_of(&vectors["files"]))
        .expect("the fixture tree stages");
    let Published::Clean { .. } = published else {
        panic!("the reference published this tree clean; the port withheld it");
    };
    assert_eq!(
        published.exit_code(),
        u8::try_from(recorded["exit"].as_u64().expect("an exit")).expect("a small exit")
    );

    let tree = published.tree();
    let shipped: Vec<String> = tree
        .paths()
        .map(|entry| entry.as_str().to_owned())
        .collect();
    assert_eq!(shipped, strings(&recorded["shipped"]));

    for (entry, body) in recorded["files"].as_object().expect("a file map") {
        assert_eq!(
            tree.get(&path(entry)),
            Some(body.as_str().expect("a body")),
            "the port's {entry} is not the reference's"
        );
    }

    let report = published.report();
    assert_eq!(
        report.stage.files,
        number(&recorded["report"]["stage_files"])
    );
    assert_eq!(
        report.rewrite.substitutions,
        number(&recorded["report"]["substitutions"])
    );
    assert_eq!(
        report.rewrite.files_changed,
        number(&recorded["report"]["files_changed"])
    );
    assert_eq!(
        report.rewrite.by_rule,
        expected_by_rule(&vectors, &recorded["report"]["by_rule"])
    );

    let touched: Vec<(String, usize)> = report
        .rewrite
        .touched
        .iter()
        .map(|entry| (entry.path.as_str().to_owned(), entry.substitutions))
        .collect();
    let expected_touched: Vec<(String, usize)> = recorded["report"]["touched"]
        .as_array()
        .expect("a touched list")
        .iter()
        .map(|entry| (text(&entry["file"]), number(&entry["substitutions"])))
        .collect();
    assert_eq!(touched, expected_touched);

    // The reference's one-line account of the pass, word for word.
    assert_eq!(report.summary(), text(&recorded["stdout"][0]));
    let first_line = published.render().lines().next().map(str::to_owned);
    assert_eq!(first_line, Some(text(&recorded["stdout"][0])));
}

#[test]
fn a_second_pass_over_the_output_changes_nothing() {
    // ported: tests/test_sanitize_public.py::main "3. Idempotence - sanitizing the output again is a no-op"
    let vectors = vectors();
    let recorded = case(&vectors, "idempotent_second_pass");
    let publication = publication_of(&vectors);
    let published = publication
        .run(&tree_of(&vectors["files"]))
        .expect("the fixture tree stages");

    // The reference's second run was `--manifest ""`: no staging, only the rewrite. That is exactly
    // `rewrite` over the tree the first run produced.
    let (again, summary) = rewrite(published.tree(), publication.rules()).expect("the rules apply");
    assert_eq!(summary.summary(), text(&recorded["stdout"][0]));
    assert_eq!(summary.substitutions, 0);
    assert_eq!(summary.files_changed, 0);
    assert_eq!(&again, published.tree());
    for (entry, body) in recorded["files"].as_object().expect("a file map") {
        assert_eq!(
            again.get(&path(entry)),
            Some(body.as_str().expect("a body")),
            "{entry}"
        );
    }
    assert!(
        verify(&again, publication.rules())
            .expect("the rules can verify")
            .is_empty()
    );
}

#[test]
fn a_planted_leak_is_caught_by_the_verifier_not_by_the_builder() {
    // ported: tests/test_sanitize_public.py::main "5. A planted leak is caught by the verifier"
    let vectors = vectors();
    let recorded = case(&vectors, "planted_leak_findings");
    let rules = rules_of(&vectors);
    // A tree built by hand: it never went through the builder, and the verifier still finds the leak.
    let findings =
        verify(&tree_of(&recorded["tree"]), &rules).expect("the fixture rule set verifies");

    let found: BTreeSet<(String, String, usize, String)> = findings
        .iter()
        .map(|finding| {
            (
                finding.kind.clone(),
                finding.path.to_string(),
                finding.line,
                finding.matched.clone(),
            )
        })
        .collect();
    let expected: BTreeSet<(String, String, usize, String)> = recorded["findings"]
        .as_array()
        .expect("a finding list")
        .iter()
        .map(|entry| {
            (
                text(&entry["kind"]),
                text(&entry["file"]),
                number(&entry["line"]),
                text(&entry["matched"]),
            )
        })
        .collect();
    assert_eq!(found, expected);
    assert!(
        findings
            .iter()
            .any(|finding| finding.path.as_str() == "doc.md")
    );

    // The stated order is this crate's own: path, then line, then kind, then the matched text.
    let keys: Vec<(String, usize, String, String)> = findings
        .iter()
        .map(|finding| {
            (
                finding.path.to_string(),
                finding.line,
                finding.kind.clone(),
                finding.matched.clone(),
            )
        })
        .collect();
    let mut ordered = keys.clone();
    ordered.sort();
    assert_eq!(keys, ordered, "findings are not in the stated order");
}

#[test]
fn a_rule_set_that_hunts_what_nothing_rewrites_is_refused() {
    let vectors = vectors();
    let recorded = case(&vectors, "no_rules_withheld");
    // The reference accepted a rule set with no rewrite rules at all, ran it, and withheld the tree
    // with fifteen findings.
    assert_eq!(recorded["exit"].as_u64(), Some(1));
    let header = text(&recorded["stderr"][0]);
    assert!(
        header.starts_with("REFUSING TO PUBLISH: 15 "),
        "the reference's recorded refusal moved: {header}"
    );

    // This crate refuses the rule set before it ever sees a tree: a forbidden pattern that no rewrite
    // rule covers has no stand-in, so publishing could never make it unreachable.
    let refused = RuleSet::new(Vec::new(), forbidden_of(&vectors["rules"]))
        .expect_err("a rule set with nothing that rewrites must be refused");
    assert_eq!(refused.code(), "forbidden_without_stand_in");
    assert!(
        matches!(refused, Refusal::ForbiddenWithoutStandIn { ref pattern, .. }
            if pattern == "address:10.30.40"),
        "{refused}"
    );
}

#[test]
fn a_missing_include_cannot_run() {
    let vectors = vectors();
    let recorded = case(&vectors, "missing_include_cannot_run");
    assert_eq!(recorded["exit"].as_u64(), Some(2));
    assert_eq!(
        text(&recorded["stderr"][0]),
        "manifest names paths that do not exist: docs/absent.md"
    );

    let allow = allow_of(&vectors)
        .include("docs/absent.md")
        .expect("a fixture path");
    let refused = stage(&tree_of(&vectors["files"]), &allow).expect_err("the entry names nothing");
    assert_eq!(refused.code(), "missing_input");
    assert!(matches!(refused, Refusal::MissingInput { ref path } if path == "docs/absent.md"));
}

#[test]
fn an_empty_allow_list_is_refused_rather_than_published_as_nothing() {
    let vectors = vectors();
    let recorded = case(&vectors, "empty_allow_list");
    // The reference exited 0 and shipped one file, the replacement, because `replace` does not consult
    // `include`. A publication that names nothing is not a sanitised tree, and this crate says so.
    assert_eq!(recorded["exit"].as_u64(), Some(0));
    assert_eq!(strings(&recorded["shipped"]), vec!["README.md".to_owned()]);

    let refused = stage(&tree_of(&vectors["files"]), &AllowList::new())
        .expect_err("an empty allow-list is not a publication");
    assert_eq!(refused.code(), "empty_allow_list");
}

#[test]
fn a_stand_in_that_reintroduces_its_own_token_is_withheld() {
    // ported: tests/test_sanitize_public.py::main "6. A surviving forbidden pattern makes the run fail closed"
    let vectors = vectors();
    let recorded = case(&vectors, "stand_in_reintroduces_leak");

    // The same rules, with one stand-in rewritten so that it still contains the word it replaces.
    let rewrites: Vec<Rule> = vectors["rules"]["rewrites"]
        .as_array()
        .expect("a rewrite list")
        .iter()
        .map(|entry| {
            let kind = entry["kind"].as_str().expect("a kind");
            let pattern = entry["pattern"].as_str().expect("a pattern");
            let stand_in = if pattern == "word:secret-alpha" {
                "text:secret-alpha-2"
            } else {
                entry["stand_in"].as_str().expect("a stand-in")
            };
            Rule::new(kind, pattern, stand_in).expect("a fixture rule")
        })
        .collect();
    let rules = RuleSet::new(rewrites, forbidden_of(&vectors["rules"])).expect("a valid rule set");
    let publication = Publication::new(allow_of(&vectors), rules).expect("a valid publication");
    let published = publication
        .run(&tree_of(&vectors["files"]))
        .expect("the fixture tree stages");

    // The builder did its work: fifteen substitutions. The verifier still refuses the result, which is
    // the whole reason it exists.
    assert!(!published.is_clean());
    assert!(published.report().rewrite.substitutions > 0);
    assert_eq!(published.exit_code(), 1);

    let rendered: Vec<String> = published.render().lines().map(str::to_owned).collect();
    assert_eq!(rendered[0], text(&recorded["stdout"][0]));
    assert_eq!(rendered[1..].to_vec(), strings(&recorded["stderr"]));
}

#[test]
fn an_unsupported_rules_version_is_refused() {
    let vectors = vectors();
    let recorded = case(&vectors, "unsupported_rules_version");
    assert_eq!(recorded["exit"].as_u64(), Some(2));

    let refused = RuleSet::versioned(
        2,
        rewrites_of(&vectors["rules"]),
        forbidden_of(&vectors["rules"]),
    )
    .expect_err("version 2 is not implemented");
    assert_eq!(refused.code(), "unsupported_version");
    assert!(matches!(
        refused,
        Refusal::UnsupportedVersion {
            document: "rule set",
            version: 2
        }
    ));
}

#[test]
fn two_producers_on_one_output_path_are_refused() {
    let vectors = vectors();
    let recorded = case(&vectors, "duplicate_target");
    // The reference exited 0 and published whichever copy ran last, silently: the fleet document was
    // replaced by an architecture note, and the run said it was fine.
    assert_eq!(recorded["exit"].as_u64(), Some(0));
    assert_eq!(text(&recorded["fleet_md"]), "runs on 192.0.2.7\n");

    let allow = allow_of(&vectors)
        .replace("docs/fleet.md", "docs/adr/001-adr.md")
        .expect("a fixture path");
    let refused = stage(&tree_of(&vectors["files"]), &allow).expect_err("one path, two producers");
    assert_eq!(refused.code(), "duplicate_target");
    assert!(matches!(refused, Refusal::DuplicateTarget { ref path } if path == "docs/fleet.md"));
}

#[test]
fn every_recorded_case_is_graded_by_a_test_above() {
    let vectors = vectors();
    let recorded: BTreeSet<String> = vectors["cases"]
        .as_array()
        .expect("a case list")
        .iter()
        .map(|entry| text(&entry["case"]))
        .collect();
    let graded: BTreeSet<String> = [
        "clean_publish",
        "idempotent_second_pass",
        "planted_leak_findings",
        "no_rules_withheld",
        "missing_include_cannot_run",
        "empty_allow_list",
        "stand_in_reintroduces_leak",
        "unsupported_rules_version",
        "duplicate_target",
    ]
    .iter()
    .map(|name| (*name).to_owned())
    .collect();
    assert_eq!(
        recorded, graded,
        "a recorded case nobody grades is a vector nobody checked"
    );
}
