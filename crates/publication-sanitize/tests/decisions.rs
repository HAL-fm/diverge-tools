//! The decisions this crate makes, and the determinism that carries them.
//!
//! These are not the reference's checks. They are the properties the story asks for and the reference
//! did not guarantee: a refusal order that is sorted rather than first-encountered, a stand-in that is a
//! pure function of the token it replaces, a verifier that reads only the output and the rules, and an
//! allow-list that excludes instead of filtering.

mod support;

use std::collections::BTreeSet;

use publication_sanitize::{
    AllowList, Forbidden, Pattern, Publication, Published, Refusal, Rule, RuleSet, Staged, Tree,
    TreePath, TreeSource, WithheldReason, rewrite, stage, verify,
};

use support::{rules_of, tree_of, vectors};

/// A rule set whose every stand-in still leaves its own pattern behind: the builder substitutes, the
/// verifier refuses. Several kinds of leftover, so the order of the findings can be exercised.
fn leaky_rules() -> RuleSet {
    let rules = vec![
        Rule::new("hostname", "word:secret-alpha", "text:secret-alpha-two").expect("a rule"),
        Rule::new("address", "address:10.30.40", "text:10.30.40.1").expect("a rule"),
        Rule::new("identity", "word:ops-handle", "text:ops-handle-two").expect("a rule"),
        Rule::new(
            "domain",
            "subdomain:example.internal",
            "template:\\1.www.example.internal",
        )
        .expect("a rule"),
    ];
    let forbidden = vec![
        Forbidden::new("hostname", "word:secret-alpha", "host survived").expect("a pattern"),
        Forbidden::new("address", "address:10.30.40", "address survived").expect("a pattern"),
        Forbidden::new("identity", "word:ops-handle", "handle survived").expect("a pattern"),
        Forbidden::new("domain", "subdomain:example.internal", "apex survived").expect("a pattern"),
    ];
    RuleSet::new(rules, forbidden).expect("a valid rule set")
}

/// The private tree the order tests permute. Any insertion order of these pairs must give one answer.
fn leaky_files() -> [(&'static str, &'static str); 4] {
    [
        ("b.md", "secret-alpha at 10.30.40.7\n"),
        ("a.md", "ops-handle\nchat.example.internal\n"),
        ("d.md", "ops-handle\nsecret-alpha\n"),
        ("c.md", "10.30.40.9 and ops-handle and secret-alpha\n"),
    ]
}

fn build(order: &[usize]) -> Tree {
    let files = leaky_files();
    let mut tree = Tree::new();
    for index in order {
        let (path, body) = files[*index];
        tree.insert_file(path, body).expect("a fixture path");
    }
    tree
}

fn keys(findings: &[publication_sanitize::Finding]) -> Vec<(String, usize, String, String)> {
    findings
        .iter()
        .map(|finding| {
            (
                finding.path.to_string(),
                finding.line,
                finding.kind.clone(),
                finding.matched.clone(),
            )
        })
        .collect()
}

#[test]
fn several_leftovers_are_reported_in_one_stated_order_however_the_tree_arrives() {
    let rules = leaky_rules();
    let findings = verify(&build(&[0, 1, 2, 3]), &rules).expect("the rules can verify");
    assert!(findings.len() >= 6, "{}", findings.len());

    // The stated order: path, then line, then kind, then the matched text.
    let stated = keys(&findings);
    let mut sorted = stated.clone();
    sorted.sort();
    assert_eq!(stated, sorted, "findings are not in the stated order");

    // Permuting the tree must not move a single finding, not even by one place.
    for order in [[3, 2, 1, 0], [2, 0, 3, 1], [1, 3, 0, 2]] {
        let permuted = verify(&build(&order), &rules).expect("the rules can verify");
        assert_eq!(
            keys(&permuted),
            stated,
            "order {order:?} moved the findings"
        );
    }

    // Permuting the forbidden list must not move them either: the answer comes from the output, not
    // from the list of things being looked for.
    let mut reversed_forbidden = rules.forbidden().to_vec();
    reversed_forbidden.reverse();
    let reversed =
        RuleSet::new(rules.rules().to_vec(), reversed_forbidden).expect("a valid rule set");
    let permuted = verify(&build(&[0, 1, 2, 3]), &reversed).expect("the rules can verify");
    assert_eq!(keys(&permuted), stated);
}

#[test]
fn the_refusal_is_the_first_finding_in_the_stated_order_not_the_first_rule_to_fire() {
    let rules = leaky_rules();
    let findings = verify(&build(&[0, 1, 2, 3]), &rules).expect("the rules can verify");

    // `d.md` line 1 is the handle and line 2 is the hostname, but the hostname rule is declared first.
    // A rule-major answer would report line 2 first; the stated order reports line 1.
    let in_d: Vec<(&str, usize)> = findings
        .iter()
        .filter(|finding| finding.path.as_str() == "d.md")
        .map(|finding| (finding.kind.as_str(), finding.line))
        .collect();
    assert_eq!(in_d, vec![("identity", 1), ("hostname", 2)]);

    // And on one line, the kinds are ordered rather than declared: address, hostname, identity.
    let in_c: Vec<&str> = findings
        .iter()
        .filter(|finding| finding.path.as_str() == "c.md")
        .map(|finding| finding.kind.as_str())
        .collect();
    assert_eq!(in_c, vec!["address", "hostname", "identity"]);
}

#[test]
fn a_stand_in_does_not_depend_on_what_came_before_it() {
    let rules = rules_of(&vectors());
    let forward = Tree::from_files([
        ("one.md", "10.30.40.7 then 10.30.40.9\n"),
        ("two.md", "10.30.40.9 then 10.30.40.7\n"),
    ])
    .expect("a fixture tree");
    let backward = Tree::from_files([
        ("two.md", "10.30.40.9 then 10.30.40.7\n"),
        ("one.md", "10.30.40.7 then 10.30.40.9\n"),
    ])
    .expect("a fixture tree");

    let (left, _) = rewrite(&forward, &rules).expect("the rules apply");
    let (right, _) = rewrite(&backward, &rules).expect("the rules apply");
    assert_eq!(left, right);

    // The seventh octet is 192.0.2.7 whether it was seen first, second, or in two files at once, and
    // the ninth is 192.0.2.9 in both: the mapping is a function of the token, not of a counter.
    let one = left.get(&support::path("one.md")).expect("one.md");
    let two = left.get(&support::path("two.md")).expect("two.md");
    assert_eq!(one, "192.0.2.7 then 192.0.2.9\n");
    assert_eq!(two, "192.0.2.9 then 192.0.2.7\n");
}

#[test]
fn the_verifier_reads_the_tree_and_the_rules_and_nothing_else() {
    let rules = leaky_rules();
    // A tree that was never staged, never rewritten and never reported on: the verifier's signature
    // gives it nothing else to consult, and it still finds what is there.
    let hand_written = Tree::from_files([("hand.md", "ops-handle\n")]).expect("a tree");
    let findings = verify(&hand_written, &rules).expect("the rules can verify");
    assert_eq!(findings.len(), 1);

    // A run where the builder reported work and the verifier disagreed: the report is not evidence.
    let publication = Publication::new(AllowList::new().include("hand.md").expect("a path"), rules)
        .expect("a valid publication");
    let published = publication.run(&hand_written).expect("the tree stages");
    assert!(published.report().rewrite.substitutions > 0);
    let Published::Withheld { findings, .. } = &published else {
        panic!("the builder's own count must not settle this");
    };
    assert_eq!(findings.len(), 1);
    assert_eq!(published.exit_code(), 1);
}

#[test]
fn the_allow_list_excludes_rather_than_filters() {
    let private = Tree::from_files([
        ("docs/a.md", "a\n"),
        ("docs/b.md", "b\n"),
        ("docs/private/c.md", "c\n"),
        ("notes.md", "n\n"),
        ("tools/rules.json", "r\n"),
    ])
    .expect("a fixture tree");
    let allow = AllowList::new()
        .include("docs")
        .expect("a path")
        .exclude("docs/private")
        .expect("a path");

    let staged: Staged = stage(&private, &allow).expect("the tree stages");
    let shipped: Vec<&str> = staged.tree().paths().map(|path| path.as_str()).collect();
    assert_eq!(shipped, vec!["docs/a.md", "docs/b.md"]);

    // Everything else is on the record with the reason it stayed, rather than silently absent.
    let withheld: Vec<(&str, WithheldReason)> = staged
        .withheld()
        .iter()
        .map(|entry| (entry.path.as_str(), entry.reason))
        .collect();
    assert_eq!(
        withheld,
        vec![
            ("docs/private/c.md", WithheldReason::Excluded),
            ("notes.md", WithheldReason::NotListed),
            ("tools/rules.json", WithheldReason::NotListed),
        ]
    );
    // A private file nothing names is never read: the tree that ships is built from the output set,
    // so there is no window in which the file is copied and then removed.
    assert!(!staged.tree().covers(&support::path("notes.md")));
}

#[test]
fn an_allow_list_entry_names_a_file_or_a_directory_on_whole_segments() {
    let directory = TreePath::parse("docs/adr").expect("a path");
    assert!(
        TreePath::parse("docs/adr")
            .expect("a path")
            .is_within(&directory)
    );
    assert!(
        TreePath::parse("docs/adr/001.md")
            .expect("a path")
            .is_within(&directory)
    );
    assert!(
        !TreePath::parse("docs/adrx.md")
            .expect("a path")
            .is_within(&directory)
    );
    assert!(
        !TreePath::parse("docs")
            .expect("a path")
            .is_within(&directory)
    );
}

#[test]
fn a_rule_covers_the_patterns_it_generalises() {
    let covers = |broad: &str, narrow: &str| {
        Pattern::parse(broad)
            .expect("a pattern")
            .covers(&Pattern::parse(narrow).expect("a pattern"))
    };
    // A word covers only itself.
    assert!(covers("word:secret-alpha", "word:secret-alpha"));
    assert!(!covers("word:secret-alpha", "word:secret-beta"));
    // An address prefix covers the longer prefixes under it, and nothing above it.
    assert!(covers("address:10", "address:10.30"));
    assert!(covers("address:10.30", "address:10.30.40"));
    assert!(!covers("address:10.30", "address:10"));
    assert!(!covers("address:10.30", "address:10.60"));
    // A prefix covers a longer prefix built on it, provided the next byte is still inside a word.
    assert!(covers("prefixed:fixturecred-", "prefixed:fixturecred-"));
    assert!(covers("prefixed:fixturecred-", "prefixed:fixturecred-a-"));
    assert!(!covers("prefixed:fixturecred-", "prefixed:other-"));
    // An apex covers only itself, and kinds do not cover each other.
    assert!(covers(
        "subdomain:example.internal",
        "subdomain:example.internal"
    ));
    assert!(!covers(
        "subdomain:example.internal",
        "subdomain:other.internal"
    ));
    assert!(!covers(
        "word:example.internal",
        "subdomain:example.internal"
    ));
}

#[test]
fn a_wider_forbidden_pattern_than_any_rule_rewrites_is_refused() {
    // The rewrite fixes one address range; the verifier hunts a wider one. The rule set is refused
    // rather than accepted with a pattern the rewrite will never reach.
    let rules = vec![Rule::new("address", "address:10.30.40", "text:192.0.2.1").expect("a rule")];
    let forbidden = vec![Forbidden::new("address", "address:10", "too wide").expect("a pattern")];
    let refused = RuleSet::new(rules, forbidden).expect_err("nothing covers address:10");
    assert_eq!(refused.code(), "forbidden_without_stand_in");
    assert!(
        matches!(refused, Refusal::ForbiddenWithoutStandIn { ref pattern, .. }
        if pattern == "address:10")
    );
}

#[test]
fn a_rewrite_changes_text_and_never_the_shape_of_the_tree() {
    let rules = rules_of(&vectors());
    let before = tree_of(&vectors()["files"]);
    let (after, _) = rewrite(&before, &rules).expect("the rules apply");
    let before_paths: BTreeSet<&str> = before.paths().map(TreePath::as_str).collect();
    let after_paths: BTreeSet<&str> = after.paths().map(TreePath::as_str).collect();
    assert_eq!(before_paths, after_paths);
}

#[test]
fn a_tree_read_through_the_source_seam_publishes_identically() {
    struct FromElsewhere(Tree);

    impl TreeSource for FromElsewhere {
        fn load(&self) -> Result<Tree, Refusal> {
            Ok(self.0.clone())
        }
    }

    let vectors = vectors();
    let publication = support::publication_of(&vectors);
    let tree = tree_of(&vectors["files"]);
    let direct = publication.run(&tree).expect("the tree stages");
    let through = publication
        .run_from(&FromElsewhere(tree))
        .expect("the tree stages");
    assert_eq!(direct, through);
}

#[test]
fn the_first_refusal_does_not_depend_on_the_order_the_allow_list_was_written() {
    let private = Tree::from_files([("a.md", "a\n")]).expect("a fixture tree");
    let forward = AllowList::new()
        .include("a.md")
        .expect("a path")
        .include("m1.md")
        .expect("a path")
        .include("m2.md")
        .expect("a path");
    let backward = AllowList::new()
        .include("m2.md")
        .expect("a path")
        .include("m1.md")
        .expect("a path")
        .include("a.md")
        .expect("a path");
    let left = stage(&private, &forward).expect_err("two entries name nothing");
    let right = stage(&private, &backward).expect_err("two entries name nothing");
    assert_eq!(left, right);
    assert!(matches!(left, Refusal::MissingInput { ref path } if path == "m1.md"));
}

// --------------------------------------------------------------------------- #
// The name is published text too
// --------------------------------------------------------------------------- #

/// A rule set that would rewrite the token inside a body, so a clean result cannot be explained by
/// the pattern never firing at all.
fn hostname_rules() -> RuleSet {
    RuleSet::new(
        vec![Rule::new("hostname", "word:secret-alpha", "text:public-node").expect("a rule")],
        vec![Forbidden::new("hostname", "word:secret-alpha", "host survived").expect("a pattern")],
    )
    .expect("a valid rule set")
}

/// One file, built directly: these cases turn on the path, and a fixture map would hide it.
fn tree_with(path: &str, body: &str) -> Tree {
    let mut tree = Tree::new();
    tree.insert_file(path, body).expect("a fixture path");
    tree
}

/// A forbidden token in an included file's name must not ship.
///
/// The body is clean and the token is only in the name, so a verifier that reads bodies alone reports
/// a clean tree and ships a file named after the thing the rules exist to hide.
#[test]
fn an_included_name_carrying_a_forbidden_token_is_withheld() {
    let private = tree_with("secret-alpha-notes.md", "nothing forbidden in here\n");
    let publication = Publication::new(
        AllowList::new()
            .include("secret-alpha-notes.md")
            .expect("a path"),
        hostname_rules(),
    )
    .expect("a publication");
    let published = publication.run(&private).expect("the tree stages");

    assert!(
        !published.is_clean(),
        "a forbidden token in a published name must not ship"
    );
    let Published::Withheld { findings, .. } = &published else {
        panic!("expected a withheld tree");
    };
    let hit = findings
        .iter()
        .find(|finding| finding.path.as_str() == "secret-alpha-notes.md" && finding.line == 0)
        .expect("a finding on the name itself, at line zero");
    assert_eq!(hit.matched, "secret-alpha");
}

/// A forbidden token introduced by a replacement target must not ship either.
///
/// Nothing in the private tree is named after the token: the allow-list renames a clean file to a
/// public path that carries it, so the leak is created by the publication itself.
#[test]
fn a_replacement_target_carrying_a_forbidden_token_is_withheld() {
    let mut private = tree_with("notes.md", "nothing forbidden in here\n");
    private
        .insert_file("other.md", "also clean\n")
        .expect("a fixture path");
    let publication = Publication::new(
        AllowList::new()
            .include("notes.md")
            .expect("a path")
            // The private name is clean; the public name this run gives it is not.
            .replace("secret-alpha.md", "other.md")
            .expect("a path"),
        hostname_rules(),
    )
    .expect("a publication");
    let published = publication.run(&private).expect("the tree stages");

    assert!(
        !published.is_clean(),
        "a name introduced by a replacement must not ship"
    );
    let Published::Withheld { findings, .. } = &published else {
        panic!("expected a withheld tree");
    };
    assert!(
        findings
            .iter()
            .any(|finding| finding.path.as_str() == "secret-alpha.md" && finding.line == 0),
        "the finding names the published path: {findings:?}"
    );
}

/// The control: a clean name and a clean body still ship, so the two checks above are not a wall.
#[test]
fn a_clean_name_still_ships() {
    let private = tree_with("notes.md", "nothing forbidden in here\n");
    let publication = Publication::new(
        AllowList::new().include("notes.md").expect("a path"),
        hostname_rules(),
    )
    .expect("a publication");
    let published = publication.run(&private).expect("the tree stages");
    assert!(
        published.is_clean(),
        "nothing is forbidden here: {:?}",
        published
    );
}
