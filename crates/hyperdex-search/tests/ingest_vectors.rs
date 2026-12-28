//! The extraction vectors, measured against the reference before the port was written.
//!
//! The clip boundaries, the slug rules, the urn table, the folder table, the frontmatter shapes and
//! the title fallbacks were all measured by running the reference's own functions. The urn prefix
//! and the folder table are the profile's here (`support::profile` supplies the reference's folder
//! names), so the vectors name the data they were measured against.

mod support;

use hyperdex_search::{
    DEFAULT_CLIP_LIMIT, Document, Frontmatter, IngestSkip, clip, dependency_key, domain_for,
    ingest_document, opening_paragraph, slug_for, split_frontmatter,
};
use support::profile;

/// The fixture the clip vectors were measured on: thirty sentences of twenty-eight characters.
fn sentences() -> String {
    "Sentence number one is here. ".repeat(30)
}

// --- clip (ingest L106) ---------------------------------------------------------

#[test]
fn clip_cuts_at_the_limit_and_keeps_a_sentence_end() {
    let text = sentences();
    assert_eq!(text.chars().count(), 870);
    let clipped = clip(&text, 700);
    assert_eq!(clipped.chars().count(), 695);
    assert!(clipped.ends_with('.'), "{clipped}");
}

/// The other fixture the clip vector was handed over as: an 880-character text built from the
/// sentence `Sentence one is here.`, clipped at 700, measured at 681 characters ending at a
/// sentence. Two fixtures are pinned because the boundary is the behaviour, and a hand-typed
/// string that differs by a few characters moves the answer.
#[test]
fn clip_on_the_longer_fixture_lands_at_681() {
    let text = "Sentence one is here. ".repeat(40);
    assert_eq!(text.chars().count(), 880);
    let clipped = clip(&text, 700);
    assert_eq!(clipped.chars().count(), 681);
    assert!(clipped.ends_with('.'), "{clipped}");
}

#[test]
fn clip_appends_one_ellipsis_when_no_sentence_end_is_far_enough() {
    let text = sentences();
    let clipped = clip(&text, 100);
    assert_eq!(clipped.chars().count(), 101);
    assert!(clipped.ends_with('\u{2026}'));
    let short = clip(&text, 30);
    assert_eq!(short.chars().count(), 31);
    assert!(short.ends_with('\u{2026}'));
}

#[test]
fn clip_of_a_text_with_no_sentence_end_is_the_cut_and_an_ellipsis() {
    let clipped = clip(&"x".repeat(500), 100);
    assert_eq!(clipped.chars().count(), 101);
    assert!(clipped.ends_with('\u{2026}'));
}

#[test]
fn clip_counts_characters_the_way_python_counts_code_points() {
    let clipped = clip(&"\u{e9}".repeat(800), 700);
    assert_eq!(clipped.chars().count(), 701);
    assert_eq!(
        clipped.len(),
        700 * 2 + 3,
        "700 two-byte characters and one three-byte ellipsis"
    );
}

#[test]
fn clip_leaves_a_text_at_or_under_the_limit_alone() {
    let text = sentences();
    assert_eq!(clip(&text, text.chars().count()), text);
    assert_eq!(clip("short", DEFAULT_CLIP_LIMIT), "short");
}

// --- slug (ingest L114) ---------------------------------------------------------

#[test]
fn a_story_slug_drops_its_leading_story_in_the_story_domain_only() {
    assert_eq!(slug_for("Story-SM-002.md", "story"), "sm-002");
    assert_eq!(slug_for("story-sm-002.md", "spec"), "story-sm-002");
}

#[test]
fn a_slug_is_lower_case_and_hyphenated() {
    assert_eq!(slug_for("My Doc!.md", "spec"), "my-doc");
    assert_eq!(slug_for("--a--.md", "spec"), "a");
    assert_eq!(slug_for("README.md", "spec"), "readme");
    assert_eq!(slug_for("a.tar.gz", "spec"), "a.tar");
}

// --- dependency_key (ingest L121, L35, L38) -------------------------------------

#[test]
fn a_full_urn_names_the_key_its_kind_maps_to() {
    let profile = profile();
    assert_eq!(
        dependency_key("urn:diverge:task:sm-1", &profile).as_deref(),
        Some("entry::story::sm-1")
    );
    assert_eq!(
        dependency_key("urn:diverge:epic:e-1", &profile).as_deref(),
        Some("entry::story::e-1")
    );
    assert_eq!(
        dependency_key("urn:diverge:spec:x", &profile).as_deref(),
        Some("entry::spec::x")
    );
    assert_eq!(
        dependency_key("urn:diverge:research:r", &profile).as_deref(),
        Some("entry::research::r")
    );
    assert_eq!(
        dependency_key("urn:diverge:doc:d", &profile).as_deref(),
        Some("entry::doc::d")
    );
}

#[test]
fn an_unknown_kind_another_prefix_an_empty_rest_and_a_bare_word_name_no_key() {
    let profile = profile();
    for urn in [
        "urn:diverge:note:x",
        "urn:elsewhere:task:x",
        "",
        "urn:diverge:spec:",
        "spec",
        "urn:diverge:Spec:x",
    ] {
        assert_eq!(dependency_key(urn, &profile), None, "{urn}");
    }
}

#[test]
fn surrounding_whitespace_is_trimmed_and_the_rest_is_kept() {
    let profile = profile();
    assert_eq!(
        dependency_key("  urn:diverge:spec:x  ", &profile).as_deref(),
        Some("entry::spec::x")
    );
    assert_eq!(
        dependency_key("urn:diverge:spec:a:b/c", &profile).as_deref(),
        Some("entry::spec::a:b/c"),
        "the rest is everything after the kind"
    );
}

// --- domain_for (ingest L130) ---------------------------------------------------

#[test]
fn the_first_folder_in_the_table_wins() {
    let profile = profile();
    assert_eq!(domain_for("01-doctrine/a.md", &profile), Some("doctrine"));
    assert_eq!(
        domain_for("a/00-orientation/b.md", &profile),
        Some("orientation")
    );
    assert_eq!(
        domain_for("08-decisions/x/y.md", &profile),
        Some("decision")
    );
    assert_eq!(
        domain_for("02-system-model/09-roadmap/f.md", &profile),
        Some("system"),
        "path order decides, not table order"
    );
    assert_eq!(domain_for("zzz/q.md", &profile), None);
    assert_eq!(domain_for("q.md", &profile), None);
}

// --- split_frontmatter (ingest L60) ---------------------------------------------

#[test]
fn a_block_is_split_from_its_body() {
    let (meta, body) = split_frontmatter("---\ntitle: T\nurn: u\n---\nBody");
    assert_eq!(meta.text("title"), Some("T"));
    assert_eq!(meta.text("urn"), Some("u"));
    assert_eq!(body, "Body");
}

#[test]
fn no_block_leaves_the_text_whole() {
    let (meta, body) = split_frontmatter("no block");
    assert!(meta.is_empty());
    assert_eq!(body, "no block");
}

#[test]
fn a_leading_space_or_newline_before_the_opening_rule_is_not_a_block() {
    for text in [" ---\ntitle: T\n---\nBody", "\n---\ntitle: T\n---\nBody"] {
        let (meta, body) = split_frontmatter(text);
        assert!(meta.is_empty(), "{text}");
        assert_eq!(body, text);
    }
}

#[test]
fn a_crlf_block_parses() {
    let (meta, body) = split_frontmatter("---\r\ntitle: T\r\n---\r\nBody");
    assert_eq!(meta.text("title"), Some("T"));
    assert_eq!(body, "Body");
}

#[test]
fn a_key_with_no_value_takes_the_items_under_it() {
    let text =
        "---\ntitle: T\ndependencies:\n- urn:diverge:task:sm-1\n- urn:diverge:spec:x\n---\nBody";
    let (meta, body) = split_frontmatter(text);
    assert_eq!(
        meta.list("dependencies"),
        &[
            "urn:diverge:task:sm-1".to_string(),
            "urn:diverge:spec:x".to_string()
        ]
    );
    assert_eq!(body, "Body");
}

#[test]
fn a_field_the_caller_parsed_itself_can_be_handed_in() {
    let meta = Frontmatter::from_fields(std::collections::BTreeMap::new());
    assert!(meta.is_empty());
    assert_eq!(meta.text("title"), None);
    assert!(meta.list("dependencies").is_empty());
}

// --- the ingest itself (ingest L166) --------------------------------------------

#[test]
fn one_document_becomes_one_entry() {
    let text = "---\ntitle: Lease\ndependencies:\n- urn:diverge:task:sm-1\nurn: urn:diverge:spec:lease\ntype: spec\nstatus: accepted\n---\nA lease bounds one story in time, so two workers cannot take it.\n";
    let document = Document::new("01-doctrine/lease.md", text)
        .with_repo("repo-a")
        .with_commit("abc123");
    let ingested = ingest_document(&document, &profile()).expect("the document has prose");
    assert_eq!(ingested.key, "entry::doctrine::lease");
    assert_eq!(ingested.entry.question, "Lease");
    assert!(
        ingested
            .entry
            .answer
            .starts_with("A lease bounds one story")
    );
    assert_eq!(ingested.entry.links, vec!["entry::story::sm-1".to_string()]);
    assert_eq!(
        ingested.entry.see,
        vec!["repo-a@abc123:01-doctrine/lease.md".to_string()]
    );
    assert_eq!(
        ingested.entry.provenance.get("urn").map(String::as_str),
        Some("urn:diverge:spec:lease")
    );
    assert_eq!(
        ingested.entry.provenance.get("commit").map(String::as_str),
        Some("abc123")
    );
}

#[test]
fn the_title_falls_back_to_a_heading_then_to_the_file_name() {
    let heading = "# A clear heading\n\nA paragraph long enough to be quoted as the answer.\n";
    let ingested = ingest_document(&Document::new("specs/notes.md", heading), &profile())
        .expect("the document has prose");
    assert_eq!(ingested.entry.question, "A clear heading");

    let plain = "A paragraph long enough to be quoted as the answer, with no heading.\n";
    let ingested =
        ingest_document(&Document::new("specs/my-note.md", plain), &profile()).expect("prose");
    assert_eq!(ingested.entry.question, "my note");
    assert_eq!(
        ingested.key, "entry::spec::my-note",
        "the folder names the domain"
    );
}

#[test]
fn a_document_with_no_prose_is_skipped() {
    let badge = "# Project\n\n[![Go](https://img/x.svg)](https://go.dev)\n";
    assert_eq!(
        ingest_document(&Document::new("docs/x.md", badge), &profile()),
        Err(IngestSkip::NoProse)
    );
    let short = format!("{}\n", "ab ".repeat(4));
    assert_eq!(
        ingest_document(&Document::new("docs/x.md", &short), &profile()),
        Err(IngestSkip::NoProse)
    );
}

#[test]
fn a_domain_the_caller_supplies_is_used_when_no_folder_names_one() {
    let text = "A paragraph long enough to be quoted as the answer.\n";
    let document = Document::new("misc/x.md", text).with_domain("research");
    let ingested = ingest_document(&document, &profile()).expect("the document has prose");
    assert_eq!(ingested.key, "entry::research::x");
}

#[test]
fn a_slug_override_replaces_the_path_s_slug() {
    let text = "A paragraph long enough to be quoted as the answer.\n";
    let document = Document::new("README.md", text)
        .with_domain("repo")
        .with_slug("a-repository");
    let ingested = ingest_document(&document, &profile()).expect("the document has prose");
    assert_eq!(ingested.key, "entry::repo::a-repository");
}

#[test]
fn a_document_whose_fallback_is_not_prose_has_no_paragraph() {
    // Both of these survived the reference's fallback without its prose test (measured).
    assert_eq!(opening_paragraph("[badge](https://x/y.png)\n"), "");
    assert_eq!(opening_paragraph("A twenty-four char line!!!\n"), "");
    assert_eq!(opening_paragraph("# T\n\nA short line.\n"), "");
}
