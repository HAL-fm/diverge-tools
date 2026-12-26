//! The screen, the verdict contract, and the run that joins them.
//!
//! Ported from the reference's `review.py` (`review_story`, `sweep`) and `review_gate.py`
//! (`parse_verdict`); `// ported:` notes name the branch each test stands in for. Fixtures are inert:
//! no estate names, no real hosts, and no credential-shaped *values* — only credential-shaped filenames,
//! which are what the gate judges.

use std::sync::Mutex;

use artifact_review_gate::{
    Applied, Applied as Outcome, ArtifactRef, ChangeSetSource, ChangedFile, Gate, Judge,
    JudgeError, Judgement, Limits, Outcome as ScreenOutcome, Packet, Pull, PullState, Refusal,
    Reviewed, SessionView, SkipReason, SourceError, Verdict, VerdictApplier, VerdictOutcome,
    parse_judgement, parse_verdict, review_one,
};

const PR: &str = "https://forge.example/owner/repo/pulls/49";

fn reference() -> ArtifactRef {
    ArtifactRef::parse(PR).expect("a pull reference")
}

// --- a source that answers from memory --------------------------------------

#[derive(Default)]
struct StubSource {
    pull: Option<Pull>,
    files: Vec<ChangedFile>,
    commits: Vec<String>,
    blobs: Vec<(String, Option<Vec<u8>>)>,
    fail_blobs: bool,
}

impl StubSource {
    fn open(files: Vec<ChangedFile>) -> Self {
        Self {
            pull: Some(Pull {
                state: PullState::Open,
                head_sha: "head0000".to_owned(),
            }),
            files,
            commits: vec!["commit0001".to_owned()],
            blobs: Vec::new(),
            fail_blobs: false,
        }
    }

    fn with_blob(mut self, path: &str, bytes: &[u8]) -> Self {
        self.blobs.push((path.to_owned(), Some(bytes.to_vec())));
        self
    }

    fn with_unreadable_blob(mut self, path: &str) -> Self {
        self.blobs.push((path.to_owned(), None));
        self
    }

    fn without_commits(mut self) -> Self {
        self.commits.clear();
        self
    }

    fn with_state(mut self, state: PullState) -> Self {
        if let Some(pull) = self.pull.as_mut() {
            pull.state = state;
        }
        self
    }
}

impl ChangeSetSource for StubSource {
    fn pull(&self, _reference: &ArtifactRef) -> Result<Option<Pull>, SourceError> {
        if self.fail_blobs {
            return Err(SourceError::new("the forge did not answer"));
        }
        Ok(self.pull.clone())
    }

    fn files(&self, _reference: &ArtifactRef) -> Result<Vec<ChangedFile>, SourceError> {
        Ok(self.files.clone())
    }

    fn commits(&self, _reference: &ArtifactRef) -> Result<Vec<String>, SourceError> {
        Ok(self.commits.clone())
    }

    fn blob_head(
        &self,
        _reference: &ArtifactRef,
        path: &str,
    ) -> Result<Option<Vec<u8>>, SourceError> {
        Ok(self
            .blobs
            .iter()
            .find(|(name, _)| name == path)
            .and_then(|(_, head)| head.clone()))
    }
}

fn screen(source: &StubSource) -> ScreenOutcome {
    Gate::new(source).screen(&reference()).expect("a screen")
}

fn refusal(source: &StubSource) -> Refusal {
    match screen(source) {
        ScreenOutcome::Refused(refusal) => refusal,
        other => panic!("expected a refusal, got {other:?}"),
    }
}

// --- 1. the artifact exists --------------------------------------------------

// ported: review.py::review_story "no pull request on the session"
#[test]
fn no_artifact_is_refused() {
    let source = StubSource::default();
    assert_eq!(refusal(&source), Refusal::NoArtifact);
    assert_eq!(Refusal::NoArtifact.code(), "no_artifact");
}

#[test]
fn a_reference_is_read_out_of_a_url_or_a_short_form() {
    let long = ArtifactRef::parse(PR).expect("a url");
    assert_eq!(long.owner, "owner");
    assert_eq!(long.repo, "repo");
    assert_eq!(long.number, 49);
    let short = ArtifactRef::parse("owner/repo#49").expect("a short form");
    assert_eq!(short, long);
    assert_eq!(ArtifactRef::parse("no number here"), None);
    assert_eq!(ArtifactRef::parse("owner/repo#notanumber"), None);
}

// ported: review.py::review_story "artifact already merged"
#[test]
fn a_merged_artifact_is_closed_rather_than_reviewed() {
    let source = StubSource::open(vec![ChangedFile::with_patch("src/lib.rs", "+ one")])
        .with_state(PullState::Merged);
    match screen(&source) {
        ScreenOutcome::AlreadyMerged { reason, .. } => {
            assert_eq!(reason, "artifact already merged");
        }
        other => panic!("expected already-merged, got {other:?}"),
    }
}

// ported: review.py::review_story "pull request #N is <state>, not open"
#[test]
fn a_closed_artifact_is_refused() {
    let source = StubSource::open(vec![ChangedFile::with_patch("src/lib.rs", "+ one")])
        .with_state(PullState::Closed);
    assert_eq!(
        refusal(&source),
        Refusal::NotOpen {
            state: "closed".to_owned()
        }
    );
    assert_eq!(refusal(&source).code(), "artifact_not_open");
}

// ported: review.py::review_story "branch has no commits ahead of base"
#[test]
fn a_branch_with_no_commits_ahead_is_refused() {
    // A provisioned branch is a place to put work, not evidence of it.
    let source =
        StubSource::open(vec![ChangedFile::with_patch("src/lib.rs", "+ one")]).without_commits();
    assert_eq!(refusal(&source), Refusal::NoCommitsAhead);
}

// --- 2. the deterministic refusals ------------------------------------------

// ported: review.py::review_story "runtime artifacts in diff"
#[test]
fn runtime_artifacts_are_refused() {
    for path in [
        "CONTEXT.md",
        "nested/deeper/CONTEXT.md",
        ".agent-run-1794901025-sm-347-6cb26e.log",
        ".forgejo",
    ] {
        let source = StubSource::open(vec![
            ChangedFile::with_patch("src/lib.rs", "+ one"),
            ChangedFile::with_patch(path, "+ two"),
        ]);
        match refusal(&source) {
            Refusal::RuntimeArtifact { files } => {
                assert_eq!(files, vec![path.to_owned()], "{path}")
            }
            other => panic!("{path} was not refused as runtime state: {other:?}"),
        }
    }
    // A file that merely mentions the word is source.
    let source = StubSource::open(vec![ChangedFile::with_patch("docs/CONTEXT.md.txt", "+ x")]);
    assert!(matches!(screen(&source), ScreenOutcome::Review(_)));
}

// ported: review.py::review_story "binaries in diff"
#[test]
fn binary_extensions_are_refused() {
    for path in [
        "assets/logo.png",
        "weights/model.safetensors",
        "build/module.so",
    ] {
        let source = StubSource::open(vec![ChangedFile::with_patch(
            path,
            "no patch worth reading",
        )]);
        match refusal(&source) {
            Refusal::Binary { files } => assert_eq!(files, vec![path.to_owned()]),
            other => panic!("{path} was not refused as binary: {other:?}"),
        }
    }
}

// ported: review.py::review_story — "sniff the blob at head instead"
#[test]
fn binary_extensions_ignore_case() {
    // The reference compiled its list with `re.I`; a port that dropped it reviews `LOGO.PNG` as text.
    for path in [
        "assets/LOGO.PNG",
        "bundle/a.ZIP",
        "docs/m.Pdf",
        "build/module.SO",
    ] {
        let source = StubSource::open(vec![ChangedFile::with_patch(
            path,
            "no patch worth reading",
        )]);
        match refusal(&source) {
            Refusal::Binary { files } => assert_eq!(files, vec![path.to_owned()], "{path}"),
            other => panic!("{path} was not refused as binary: {other:?}"),
        }
    }
}

#[test]
fn a_blob_with_a_nul_byte_is_refused_as_binary() {
    // No patch, a real change, and a NUL in the head: this is the case the extension list cannot see.
    let mut bytes = b"\x7fELF".to_vec();
    bytes.push(0);
    bytes.extend_from_slice(b"rest of the object file");
    let source = StubSource::open(vec![ChangedFile::without_patch("tool/output", 12, 0)])
        .with_blob("tool/output", &bytes);
    match refusal(&source) {
        Refusal::Binary { files } => assert_eq!(files, vec!["tool/output".to_owned()]),
        other => panic!("expected a binary refusal, got {other:?}"),
    }
}

// ported: review.py::review_story — "a 55-line assessment would be refused as one"
#[test]
fn a_large_text_file_with_no_patch_is_still_reviewable() {
    // The forge omits the patch for a large text file too. Refusing every absent patch refused real work.
    let source = StubSource::open(vec![ChangedFile::without_patch(
        "docs/assessment.md",
        55,
        0,
    )])
    .with_blob(
        "docs/assessment.md",
        b"# Assessment\n\nAll text, no NUL bytes, just a long document.\n",
    );
    match screen(&source) {
        ScreenOutcome::Review(packet) => {
            assert_eq!(packet.files, 1);
            assert!(
                packet.text.contains("just a long document"),
                "the blob is what the judge reads: {}",
                packet.text
            );
        }
        other => panic!("expected a reviewable packet, got {other:?}"),
    }
}

#[test]
fn a_deleted_file_is_reviewed_rather_than_refused() {
    // A deletion has no blob at head. Asking a source for one made a deletion look like unreadable content,
    // and refused the whole change set over a file that is not there any more.
    let source = StubSource::open(vec![
        ChangedFile::without_patch("src/removed.rs", 0, 40),
        ChangedFile::with_patch("src/kept.rs", "+ one"),
    ]);
    match screen(&source) {
        ScreenOutcome::Review(packet) => {
            assert_eq!(packet.files, 2);
            assert!(packet.text.contains("(deleted)"), "{}", packet.text);
            assert!(packet.text.contains("src/kept.rs"), "{}", packet.text);
        }
        other => panic!("expected a reviewable packet, got {other:?}"),
    }
}

#[test]
fn an_addition_with_no_patch_is_still_sniffed() {
    // The deleted-file exemption must not cover a file that was *added*: that one does have a head.
    let mut bytes = b"text".to_vec();
    bytes.push(0);
    let source = StubSource::open(vec![ChangedFile::without_patch("src/new.rs", 10, 0)])
        .with_blob("src/new.rs", &bytes);
    assert!(matches!(refusal(&source), Refusal::Binary { .. }));
}

#[test]
fn a_blob_that_cannot_be_read_is_refused_rather_than_guessed_at() {
    let source = StubSource::open(vec![ChangedFile::without_patch("src/generated.rs", 40, 2)])
        .with_unreadable_blob("src/generated.rs");
    match refusal(&source) {
        Refusal::BlobUnreadable { path } => assert_eq!(path, "src/generated.rs"),
        other => panic!("expected a blob refusal, got {other:?}"),
    }
}

// ported: review.py::review_story "credential-shaped files in diff"
#[test]
fn credential_shaped_filenames_are_refused() {
    for path in [
        ".env",
        "deploy/.env",
        "keys/id_rsa",
        "keys/id_ed25519",
        "certs/server.pem",
        "certs/server.key",
        "config/secrets.yaml",
        "config/secret.yml",
        ".env.local",
        ".env.production",
        ".ENV",
        "certs/SERVER.PEM",
        "certs/server.KEY",
    ] {
        let source = StubSource::open(vec![ChangedFile::with_patch(path, "+ nothing useful")]);
        match refusal(&source) {
            Refusal::CredentialShaped { files } => {
                assert_eq!(files, vec![path.to_owned()], "{path}")
            }
            other => panic!("{path} was not refused as credential-shaped: {other:?}"),
        }
    }
    // A file whose *name* is not credential-shaped is source, whatever it contains.
    let source = StubSource::open(vec![ChangedFile::with_patch(
        "src/config.rs",
        "+ key: &str",
    )]);
    assert!(matches!(screen(&source), ScreenOutcome::Review(_)));
}

// ported: review.py::review_story "scope too wide"
#[test]
fn a_change_set_wider_than_the_limit_is_refused() {
    let files: Vec<ChangedFile> = (0..41)
        .map(|index| ChangedFile::with_patch(&format!("src/file{index}.rs"), "+ one"))
        .collect();
    let source = StubSource::open(files);
    match refusal(&source) {
        Refusal::ScopeTooWide { files, limit } => {
            assert_eq!(files, 41);
            assert_eq!(limit, 40);
        }
        other => panic!("expected a scope refusal, got {other:?}"),
    }

    // Exactly at the limit is reviewable.
    let files: Vec<ChangedFile> = (0..40)
        .map(|index| ChangedFile::with_patch(&format!("src/file{index}.rs"), "+ one"))
        .collect();
    assert!(matches!(
        screen(&StubSource::open(files)),
        ScreenOutcome::Review(_)
    ));
}

// ported: review.py::review_story — the order the branches are checked in
#[test]
fn the_refusals_are_checked_in_the_references_order() {
    let source = StubSource::open(vec![
        ChangedFile::with_patch("CONTEXT.md", "+ runtime state"),
        ChangedFile::with_patch("assets/logo.png", "binary"),
    ])
    .without_commits();
    assert_eq!(
        refusal(&source),
        Refusal::NoCommitsAhead,
        "an empty branch is answered before the diff is judged"
    );
}

#[test]
fn the_packet_is_bounded_and_carries_the_diff() {
    let source = StubSource::open(vec![
        ChangedFile::with_patch("src/lib.rs", "+ pub fn one() {}"),
        ChangedFile::with_patch("tests/lib.rs", "+ #[test] fn one() {}"),
    ]);
    let gate = Gate::new(&source).with_limits(Limits {
        max_packet_chars: 60,
        ..Limits::default()
    });
    match gate.screen(&reference()).expect("a screen") {
        ScreenOutcome::Review(packet) => {
            assert_eq!(packet.files, 2);
            assert_eq!(packet.commits, 1);
            assert_eq!(packet.head_sha, "head0000");
            assert!(packet.text.chars().count() <= 60, "{}", packet.text.len());
            assert!(packet.text.starts_with("--- src/lib.rs"), "{}", packet.text);
        }
        other => panic!("expected a packet, got {other:?}"),
    }
}

// --- 3. the verdict contract -------------------------------------------------

// ported: review_gate.py::parse_verdict
#[test]
fn a_verdict_inside_prose_is_read_with_its_reason() {
    match parse_verdict("APPROVE — the change matches the story") {
        VerdictOutcome::Apply(judgement) => {
            assert_eq!(judgement.verdict, Verdict::Approve);
            assert_eq!(judgement.reason, "the change matches the story");
        }
        other => panic!("expected an approval, got {other:?}"),
    }
    match parse_verdict("REDIRECT: the tests do not run") {
        VerdictOutcome::Apply(judgement) => {
            assert_eq!(judgement.verdict, Verdict::Redirect);
            assert_eq!(judgement.reason, "the tests do not run");
        }
        other => panic!("expected a redirect, got {other:?}"),
    }
    // Case does not matter, and a lower-case verdict in a sentence is still a verdict.
    assert!(matches!(
        parse_verdict("we approve this"),
        VerdictOutcome::Apply(Judgement {
            verdict: Verdict::Approve,
            ..
        })
    ));
}

// ported: review_gate.py::parse_verdict "fail-safe: never auto-approve"
#[test]
fn text_without_a_verdict_never_moves_work() {
    for text in [
        "",
        "   ",
        "looks fine to me",
        "I could not read the diff",
        "the diff is empty",
    ] {
        match parse_verdict(text) {
            VerdictOutcome::Skip(SkipReason::Missing) => {}
            other => panic!("'{text}' produced {other:?}"),
        }
    }
}

#[test]
fn two_verdicts_in_one_text_are_ambiguous() {
    // The reference took the first keyword, so this read as an approval.
    for text in [
        "do not approve — redirect",
        "approve or redirect, your call",
        "REDIRECT: the earlier approve was wrong",
    ] {
        match parse_verdict(text) {
            VerdictOutcome::Skip(SkipReason::Ambiguous) => {}
            other => panic!("'{text}' produced {other:?}"),
        }
    }
}

#[test]
fn a_negated_verdict_is_not_a_verdict() {
    // The keyword is a word, not a sentence. `"do not approve this"` contains `approve` and means the
    // reverse, and the reference read it as an approval whose reason was the word after it.
    for text in [
        "do not approve this",
        "I cannot approve this change; the tests fail",
        "can't approve — the diff is empty",
        "don't approve this yet",
        "won't approve until the tests run",
        "never approve a change with no commits",
        "shouldn't approve this",
        "unable to approve: the diff did not load",
    ] {
        match parse_verdict(text) {
            VerdictOutcome::Skip(SkipReason::Negated) => {}
            other => panic!("'{text}' produced {other:?}"),
        }
    }
    // The same rule on the other side: "do not redirect" is not a redirect.
    match parse_verdict("do not redirect this, it is fine") {
        VerdictOutcome::Skip(SkipReason::Negated) => {}
        other => panic!("a negated redirect produced {other:?}"),
    }
}

#[test]
fn a_typographic_apostrophe_negates_as_well() {
    // Models emit U+2019 as often as the ASCII apostrophe. The pattern spells both, and the source writes the
    // typographic one as an escape so the two are not indistinguishable on the page.
    let apostrophe = '\u{2019}';
    for template in [
        "I can{a}t approve this change",
        "don{a}t approve this",
        "won{a}t approve it",
        "shouldn{a}t approve this",
    ] {
        let text = template.replace("{a}", &apostrophe.to_string());
        match parse_verdict(&text) {
            VerdictOutcome::Skip(SkipReason::Negated) => {}
            other => panic!("'{text}' produced {other:?}"),
        }
    }
}

#[test]
fn a_negation_in_another_clause_does_not_reach_the_verdict() {
    // "not only is this correct" is an affirmation, and a window that crossed the comma would skip it.
    match parse_verdict("not only is this correct, approve — it matches the story") {
        VerdictOutcome::Apply(judgement) => assert_eq!(judgement.verdict, Verdict::Approve),
        other => panic!("expected an approval, got {other:?}"),
    }
    match parse_verdict("the tests pass. APPROVE: fine to merge") {
        VerdictOutcome::Apply(judgement) => assert_eq!(judgement.verdict, Verdict::Approve),
        other => panic!("expected an approval, got {other:?}"),
    }
    // A negation further back in the same sentence still counts.
    match parse_verdict("this is not ready and I approve nothing about it") {
        VerdictOutcome::Skip(SkipReason::Negated) => {}
        other => panic!("expected a negated verdict, got {other:?}"),
    }
}

#[test]
fn a_verdict_with_no_reason_is_refused() {
    for text in ["APPROVE", "REDIRECT", "approve   "] {
        match parse_verdict(text) {
            VerdictOutcome::Skip(SkipReason::NoReason) => {}
            other => panic!("'{text}' produced {other:?}"),
        }
    }
}

#[test]
fn a_json_judgement_reads_its_verdict_field_only() {
    match parse_judgement(r#"{"verdict":"approve","reason":"matches the story"}"#) {
        VerdictOutcome::Apply(judgement) => {
            assert_eq!(judgement.verdict, Verdict::Approve);
            assert_eq!(judgement.reason, "matches the story");
        }
        other => panic!("expected an approval, got {other:?}"),
    }
    // A reason that contains the other keyword cannot flip the verdict: only the field is read.
    match parse_judgement(
        r#"{"verdict":"redirect","reason":"do not approve until the tests pass"}"#,
    ) {
        VerdictOutcome::Apply(judgement) => {
            assert_eq!(judgement.verdict, Verdict::Redirect);
            assert_eq!(judgement.reason, "do not approve until the tests pass");
        }
        other => panic!("expected a redirect, got {other:?}"),
    }
    // A model that wraps its JSON in a sentence is still read.
    match parse_judgement("Sure. {\"verdict\": \"redirect\", \"reason\": \"scope\"}") {
        VerdictOutcome::Apply(judgement) => assert_eq!(judgement.verdict, Verdict::Redirect),
        other => panic!("expected a redirect, got {other:?}"),
    }
}

#[test]
fn a_json_judgement_that_says_nothing_is_not_a_verdict() {
    for (text, expected) in [
        (
            r#"{"verdict":"maybe","reason":"unsure"}"#,
            "unrecognised_verdict",
        ),
        (r#"{"verdict":"redirect"}"#, "no_reason"),
        (r#"{"verdict":"redirect","reason":"   "}"#, "no_reason"),
        (r#"{"reason":"no verdict at all"}"#, "no_verdict"),
    ] {
        let outcome = parse_judgement(text);
        match &outcome {
            VerdictOutcome::Skip(why) => assert_eq!(why.code(), expected, "{text}"),
            other => panic!("{text} produced {other:?}"),
        }
    }
}

#[test]
fn a_long_reason_is_bounded() {
    let text = format!("APPROVE {}", "x".repeat(5_000));
    match parse_verdict(&text) {
        VerdictOutcome::Apply(judgement) => {
            assert_eq!(
                judgement.reason.chars().count(),
                artifact_review_gate::MAX_REASON_CHARS
            );
        }
        other => panic!("expected an approval, got {other:?}"),
    }
}

// --- 4. the run --------------------------------------------------------------

struct StubJudge {
    answer: Result<String, JudgeError>,
    seen: Mutex<Vec<Packet>>,
}

impl StubJudge {
    fn answering(text: &str) -> Self {
        Self {
            answer: Ok(text.to_owned()),
            seen: Mutex::new(Vec::new()),
        }
    }

    fn failing(detail: &str) -> Self {
        Self {
            answer: Err(JudgeError::new(detail)),
            seen: Mutex::new(Vec::new()),
        }
    }

    fn calls(&self) -> usize {
        self.seen.lock().expect("judge").len()
    }
}

impl Judge for StubJudge {
    fn judge(&self, packet: &Packet) -> Result<String, JudgeError> {
        self.seen.lock().expect("judge").push(packet.clone());
        self.answer.clone()
    }
}

#[derive(Default)]
struct StubApplier {
    fail: bool,
    calls: Mutex<Vec<Judgement>>,
}

impl VerdictApplier for StubApplier {
    fn apply(
        &self,
        _reference: &ArtifactRef,
        judgement: &Judgement,
    ) -> Result<Applied, artifact_review_gate::ApplyError> {
        self.calls.lock().expect("applier").push(judgement.clone());
        if self.fail {
            return Err(artifact_review_gate::ApplyError::new(
                "the merge was refused",
            ));
        }
        Ok(match judgement.verdict {
            Verdict::Approve => Outcome::Merged,
            Verdict::Redirect => Outcome::Redirected { turn: Some(2) },
        })
    }
}

impl StubApplier {
    fn calls(&self) -> usize {
        self.calls.lock().expect("applier").len()
    }
}

fn reviewable() -> StubSource {
    StubSource::open(vec![ChangedFile::with_patch(
        "src/lib.rs",
        "+ pub fn one() {}",
    )])
}

// ported: review.py::sweep "session {state}" skip
#[test]
fn a_session_that_is_not_waiting_for_review_is_skipped() {
    let source = reviewable();
    let judge = StubJudge::answering("APPROVE — fine");
    let applier = StubApplier::default();
    let session = SessionView {
        story_id: "story-a".to_owned(),
        state: "running".to_owned(),
        external_ref: Some(PR.to_owned()),
    };
    let reviewed = review_one(&Gate::new(&source), &judge, &applier, &session).expect("a run");
    match reviewed {
        Reviewed::Skipped { why, .. } => {
            assert_eq!(why.code(), "not_in_review");
            assert!(why.to_string().contains("running"), "{why}");
        }
        other => panic!("expected a skip, got {other:?}"),
    }
    assert_eq!(judge.calls(), 0, "the judge was never asked");
    assert_eq!(applier.calls(), 0);
}

#[test]
fn a_session_with_no_artifact_is_refused_before_the_judge() {
    let source = reviewable();
    let judge = StubJudge::answering("APPROVE — fine");
    let applier = StubApplier::default();
    let session = SessionView {
        story_id: "story-a".to_owned(),
        state: artifact_review_gate::REVIEW_STATE.to_owned(),
        external_ref: None,
    };
    match review_one(&Gate::new(&source), &judge, &applier, &session).expect("a run") {
        Reviewed::Refused { refusal, .. } => assert_eq!(refusal, Refusal::NoArtifact),
        other => panic!("expected a refusal, got {other:?}"),
    }
    assert_eq!(judge.calls(), 0);
}

// ported: review.py::sweep "no verdict from reviewer"
#[test]
fn a_judge_that_cannot_answer_spends_nothing() {
    let source = reviewable();
    let judge = StubJudge::failing("the model did not respond");
    let applier = StubApplier::default();
    let session = SessionView::in_review("story-a", PR);
    match review_one(&Gate::new(&source), &judge, &applier, &session).expect("a run") {
        Reviewed::Skipped { why, .. } => {
            assert_eq!(why.code(), "reviewer_unavailable");
            assert!(why.to_string().contains("did not respond"), "{why}");
        }
        other => panic!("expected a skip, got {other:?}"),
    }
    assert_eq!(applier.calls(), 0, "nothing was applied");
}

#[test]
fn an_unparseable_judgement_spends_nothing_either() {
    let source = reviewable();
    let judge = StubJudge::answering("I read the diff and it is fine, probably.");
    let applier = StubApplier::default();
    let session = SessionView::in_review("story-a", PR);
    match review_one(&Gate::new(&source), &judge, &applier, &session).expect("a run") {
        Reviewed::Skipped { why, .. } => assert_eq!(why.code(), "no_verdict"),
        other => panic!("expected a skip, got {other:?}"),
    }
    assert_eq!(judge.calls(), 1, "the judge was asked once");
    assert_eq!(applier.calls(), 0, "and nothing was applied");
}

#[test]
fn a_validated_verdict_reaches_the_applier() {
    let source = reviewable();
    let judge = StubJudge::answering("APPROVE — the change matches the story");
    let applier = StubApplier::default();
    let session = SessionView::in_review("story-a", PR);
    match review_one(&Gate::new(&source), &judge, &applier, &session).expect("a run") {
        Reviewed::Applied {
            verdict, applied, ..
        } => {
            assert_eq!(verdict, Verdict::Approve);
            assert_eq!(applied, Outcome::Merged);
        }
        other => panic!("expected an applied verdict, got {other:?}"),
    }
    let calls = applier.calls.lock().expect("applier");
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].reason, "the change matches the story");
}

#[test]
fn an_applier_that_cannot_act_is_recorded_as_withheld() {
    let source = reviewable();
    let judge = StubJudge::answering("APPROVE — fine");
    let applier = StubApplier {
        fail: true,
        ..StubApplier::default()
    };
    let session = SessionView::in_review("story-a", PR);
    match review_one(&Gate::new(&source), &judge, &applier, &session).expect("a run") {
        Reviewed::Applied { applied, .. } => match applied {
            Outcome::Withheld { detail } => assert!(detail.contains("refused"), "{detail}"),
            other => panic!("expected a withheld outcome, got {other:?}"),
        },
        other => panic!("expected an applied verdict, got {other:?}"),
    }
}

#[test]
fn a_refused_change_set_never_reaches_the_judge() {
    let source = StubSource::open(vec![ChangedFile::with_patch(".env", "+ nothing useful")]);
    let judge = StubJudge::answering("APPROVE — fine");
    let applier = StubApplier::default();
    let session = SessionView::in_review("story-a", PR);
    match review_one(&Gate::new(&source), &judge, &applier, &session).expect("a run") {
        Reviewed::Refused { refusal, .. } => {
            assert_eq!(refusal.code(), "credential_shaped_file");
        }
        other => panic!("expected a refusal, got {other:?}"),
    }
    assert_eq!(
        judge.calls(),
        0,
        "the deterministic gate refused before any model was paid"
    );
}

#[test]
fn a_source_failure_is_an_error_not_a_verdict() {
    let mut source = reviewable();
    source.fail_blobs = true;
    let judge = StubJudge::answering("APPROVE — fine");
    let applier = StubApplier::default();
    let session = SessionView::in_review("story-a", PR);
    let error = review_one(&Gate::new(&source), &judge, &applier, &session)
        .expect_err("a source failure is an error");
    assert!(error.to_string().contains("did not answer"), "{error}");
    assert_eq!(judge.calls(), 0);
    assert_eq!(applier.calls(), 0);
}
