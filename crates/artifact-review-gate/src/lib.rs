//! `artifact-review-gate` — does the artifact exist, and does the verdict actually say something?
//!
//! A story reaches review only after a body has landed an artifact: a commit, a push, a pull request, a
//! receipt. Review is therefore about the artifact, not the story text — does the pull request exist,
//! does it contain commits ahead of base, does it stay in scope, does it read like the change the story
//! asked for. This crate answers the first three questions without asking anybody, and then refuses to
//! guess at the fourth.
//!
//! # Two halves, and the order between them matters
//!
//! [`Gate::screen`] runs the **deterministic refusals** before any model is consulted, because a change
//! set that cannot be reviewed is not worth paying a judge to look at, and because "the model approved
//! it" is not an answer to "this branch has no commits on it". Each refusal is a typed [`Refusal`], so a
//! caller can count them, route them, and tell an operator what to fix — none of them is a silent drop
//! and none of them is an approve.
//!
//! [`parse_verdict`] and [`parse_judgement`] are the **verdict contract**: a judgement that is missing,
//! empty, malformed, ambiguous or unreasoned never moves work forward. The reference implementation had
//! three different fallbacks across two modules (redirect on unparseable text, "(no reasons given)", and
//! *approve* when no judge was configured at all); this crate has one rule, and it is [`VerdictOutcome::Skip`].
//!
//! # The seams
//!
//! Nothing here opens a socket. [`ChangeSetSource`] supplies the pull request, its files, its commits and
//! the first bytes of a blob; [`Judge`] supplies the review text; [`VerdictApplier`] takes a decision the
//! crate has already validated and does whatever the deployment does with it — a lease is reopened, a
//! pull request is merged, a receipt is written. A deployment wires the applier to whatever owns its
//! state machine, which is why this crate depends on none.
//!
//! # Deviations from the reference, all fail-closed
//!
//! * **No judge configured is not an approval.** The reference returned `approve` when it had no
//!   judgement key, on the grounds that the deterministic gates had passed. That turns a missing
//!   configuration into a merge; here it is [`SkipReason::Unavailable`].
//! * **An unparseable judgement is a skip, not a redirect.** The reference redirected, which spends a
//!   worker's turn on a verdict that does not exist. The refusal is visible either way; the difference is
//!   whether a body is sent to do work nobody asked for.
//! * **A verdict with no reason is refused.** The reference filled in `(no reasons given)` so the turn
//!   could proceed with nothing attached.
//! * **Two verdicts in one text are ambiguous.** The reference took the first word boundary match, so
//!   `"do not approve — redirect"` read as an approval. Both keywords now decline the whole text.
//! * **The packet is bounded.** The reference capped only what it put in the prompt; the packet's total
//!   size is capped here, so a change set cannot become an unbounded egress by adding files.
//!
//! # Not ported
//!
//! The network calls, the ledger comment, the prompt text, the merge/review API, and the sweep's queue
//! query. Those are the deployment: this crate takes the session as a value ([`SessionView`]) and returns
//! what should happen to it.
//!
//! # Example
//!
//! ```
//! use artifact_review_gate::{
//!     ArtifactRef, ChangeSetSource, ChangedFile, Gate, Outcome, Pull, PullState, Refusal,
//!     SkipReason, SourceError, VerdictOutcome, parse_verdict,
//! };
//!
//! /// A change set the gate can read without a network.
//! struct Fixture {
//!     commits: Vec<String>,
//! }
//!
//! impl ChangeSetSource for Fixture {
//!     fn pull(&self, _: &ArtifactRef) -> Result<Option<Pull>, SourceError> {
//!         Ok(Some(Pull {
//!             state: PullState::Open,
//!             head_sha: "0f1e2d".to_owned(),
//!         }))
//!     }
//!
//!     fn files(&self, _: &ArtifactRef) -> Result<Vec<ChangedFile>, SourceError> {
//!         Ok(vec![ChangedFile::with_patch(
//!             "records/px-1.json",
//!             "+ a line of the change",
//!         )])
//!     }
//!
//!     fn commits(&self, _: &ArtifactRef) -> Result<Vec<String>, SourceError> {
//!         Ok(self.commits.clone())
//!     }
//!
//!     fn blob_head(&self, _: &ArtifactRef, _: &str) -> Result<Option<Vec<u8>>, SourceError> {
//!         Ok(None)
//!     }
//! }
//!
//! let reference = ArtifactRef::parse("owner/repo#7").expect("a reference");
//!
//! // A provisioned branch is a place to put work, not evidence of it.
//! let empty = Fixture { commits: Vec::new() };
//! match Gate::new(&empty).screen(&reference).expect("a source that answers") {
//!     Outcome::Refused(refusal) => assert_eq!(refusal.code(), "no_commits_ahead"),
//!     other => panic!("expected a refusal: {other:?}"),
//! }
//!
//! // With a commit and a readable diff, the change set is reviewable.
//! let landed = Fixture {
//!     commits: vec!["c1".to_owned()],
//! };
//! match Gate::new(&landed)
//!     .screen(&reference)
//!     .expect("a source that answers")
//! {
//!     Outcome::Review(packet) => {
//!         assert_eq!(packet.files, 1);
//!         assert_eq!(packet.commits, 1);
//!     }
//!     other => panic!("expected a packet: {other:?}"),
//! }
//!
//! // The verdict contract: a negated keyword is not an approval, and two keywords decline.
//! assert!(matches!(
//!     parse_verdict("cannot approve: the diff is empty"),
//!     VerdictOutcome::Skip(SkipReason::Negated)
//! ));
//! assert!(matches!(
//!     parse_verdict("approve"),
//!     VerdictOutcome::Skip(SkipReason::NoReason)
//! ));
//! let _ = Refusal::NoArtifact.code();
//! ```

use std::fmt;
use std::sync::LazyLock;

use regex::Regex;
use serde_json::Value as Json;

/// The most changed files a review will look at by default.
pub const DEFAULT_MAX_FILES: usize = 40;

/// The most characters of diff the packet will carry by default.
pub const DEFAULT_MAX_PACKET_CHARS: usize = 12_000;

/// How many bytes of a blob the binary sniff reads by default.
pub const DEFAULT_SNIFF_BYTES: usize = 8_192;

/// The most characters a judgement's reason is kept to.
pub const MAX_REASON_CHARS: usize = 2_000;

/// The session state that means "this story is waiting for review".
pub const REVIEW_STATE: &str = "handed-off";

/// One pull request, named.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ArtifactRef {
    /// The account or group that owns the repository.
    pub owner: String,
    /// The repository.
    pub repo: String,
    /// The pull request number.
    pub number: u64,
}

static PULL_URL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"/([^/]+)/([^/]+)/pulls/(\d+)").expect("the pull-request pattern compiles")
});

impl ArtifactRef {
    /// Read a reference out of a pull-request URL, or out of `owner/repo#number`.
    ///
    /// The reference implementation matched `/owner/repo/pulls/N` anywhere in a string, which is how a
    /// session's `external_ref` is spelled. `owner/repo#N` is accepted as well because it is what a human
    /// types.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        if let Some(captures) = PULL_URL.captures(text) {
            let number = captures.get(3)?.as_str().parse().ok()?;
            return Some(Self {
                owner: captures.get(1)?.as_str().to_owned(),
                repo: captures.get(2)?.as_str().to_owned(),
                number,
            });
        }
        let (path, number) = text.rsplit_once('#')?;
        let (owner, repo) = path.rsplit_once('/')?;
        if owner.is_empty() || repo.is_empty() {
            return None;
        }
        Some(Self {
            owner: owner.to_owned(),
            repo: repo.to_owned(),
            number: number.parse().ok()?,
        })
    }

    /// The reference, spelled the way it is stored again.
    #[must_use]
    pub fn as_string(&self) -> String {
        format!("{}/{}#{}", self.owner, self.repo, self.number)
    }
}

impl fmt::Display for ArtifactRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.as_string())
    }
}

/// Where a pull request is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PullState {
    /// Open for review.
    Open,
    /// Closed without merging.
    Closed,
    /// Already merged: the work landed, and there is nothing left to review.
    Merged,
}

impl PullState {
    /// The wire form.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::Closed => "closed",
            Self::Merged => "merged",
        }
    }

    /// Parse the wire form. An unknown word is `None`, never `Open`: a forge that invents a state has
    /// not told us the change is reviewable.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        [Self::Open, Self::Closed, Self::Merged]
            .into_iter()
            .find(|state| state.as_str() == text.trim().to_ascii_lowercase())
    }
}

/// The pull request, as the source describes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pull {
    /// Where it is.
    pub state: PullState,
    /// The commit the head points at, which is what a blob is read from.
    pub head_sha: String,
}

/// One changed file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChangedFile {
    /// The path, relative to the repository root.
    pub filename: String,
    /// The patch, when the forge inlined one. Absent for a binary and for a file it considers too large.
    pub patch: Option<String>,
    /// Lines added.
    pub additions: u32,
    /// Lines removed.
    pub deletions: u32,
}

impl ChangedFile {
    /// A text file with a patch.
    #[must_use]
    pub fn with_patch(filename: &str, patch: &str) -> Self {
        Self {
            filename: filename.to_owned(),
            patch: Some(patch.to_owned()),
            additions: 1,
            deletions: 0,
        }
    }

    /// A file the forge sent no patch for.
    #[must_use]
    pub fn without_patch(filename: &str, additions: u32, deletions: u32) -> Self {
        Self {
            filename: filename.to_owned(),
            patch: None,
            additions,
            deletions,
        }
    }

    /// Whether this file claims to have changed at all.
    #[must_use]
    pub fn changed(&self) -> bool {
        self.additions > 0 || self.deletions > 0
    }

    /// Whether this file was deleted.
    ///
    /// A deletion has no blob at head to read, and asking a source for one is how a deletion became a
    /// "could not read the file" refusal. There is no content to review, which is not the same as content
    /// nobody can see.
    #[must_use]
    pub fn deleted(&self) -> bool {
        self.patch.is_none() && self.additions == 0 && self.deletions > 0
    }
}

/// Why a source could not answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceError {
    /// What happened, in one line.
    pub detail: String,
}

impl SourceError {
    /// A source failure.
    #[must_use]
    pub fn new(detail: impl Into<String>) -> Self {
        Self {
            detail: detail.into(),
        }
    }
}

impl fmt::Display for SourceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "source: {}", self.detail)
    }
}

impl std::error::Error for SourceError {}

/// Where a change set comes from.
///
/// Four calls rather than one, because the reference made four and because a deployment usually has
/// them: metadata, the file list, the commits ahead, and the first bytes of a blob at head. A source
/// that cannot answer one of them reports it, and the gate refuses rather than reviewing half a change.
pub trait ChangeSetSource: Send + Sync {
    /// The pull request's metadata, or `None` when it does not exist.
    ///
    /// # Errors
    /// Any failure to reach or read the source.
    fn pull(&self, reference: &ArtifactRef) -> Result<Option<Pull>, SourceError>;

    /// The changed files.
    ///
    /// # Errors
    /// Any failure to reach or read the source.
    fn files(&self, reference: &ArtifactRef) -> Result<Vec<ChangedFile>, SourceError>;

    /// The commits ahead of base.
    ///
    /// # Errors
    /// Any failure to reach or read the source.
    fn commits(&self, reference: &ArtifactRef) -> Result<Vec<String>, SourceError>;

    /// The first bytes of a file at head, for the binary sniff. `None` when the source cannot read it —
    /// which is not the same as "not binary", and the gate says so rather than assuming either.
    ///
    /// # Errors
    /// Any failure to reach or read the source.
    fn blob_head(
        &self,
        reference: &ArtifactRef,
        path: &str,
    ) -> Result<Option<Vec<u8>>, SourceError>;
}

/// Why a change set was refused before anyone looked at it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// No artifact at all: no pull request on the session, or one that cannot be parsed.
    NoArtifact,
    /// A file the change set changed, whose contents the source could not read. Nobody can review text
    /// they cannot see, so it is refused for the same reason a binary is.
    BlobUnreadable {
        /// Which file.
        path: String,
    },
    /// The pull request is not open.
    NotOpen {
        /// Where it is.
        state: String,
    },
    /// The branch has no commits ahead of base: a provisioned branch is a place to put work, not
    /// evidence of it.
    NoCommitsAhead,
    /// Runtime artifacts are in the diff.
    RuntimeArtifact {
        /// Up to three of them, for the message.
        files: Vec<String>,
    },
    /// Binary files are in the diff: there is no patch to read and no diff to judge.
    Binary {
        /// Up to three of them.
        files: Vec<String>,
    },
    /// Credential-shaped files are in the diff.
    CredentialShaped {
        /// Up to three of them.
        files: Vec<String>,
    },
    /// The change set is wider than the gate will review.
    ScopeTooWide {
        /// How many files it has.
        files: usize,
        /// The limit.
        limit: usize,
    },
}

impl Refusal {
    /// A stable code, for counting and alerting.
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::NoArtifact => "no_artifact",
            Self::BlobUnreadable { .. } => "blob_unreadable",
            Self::NotOpen { .. } => "artifact_not_open",
            Self::NoCommitsAhead => "no_commits_ahead",
            Self::RuntimeArtifact { .. } => "runtime_artifact",
            Self::Binary { .. } => "binary_file",
            Self::CredentialShaped { .. } => "credential_shaped_file",
            Self::ScopeTooWide { .. } => "scope_too_wide",
        }
    }

    /// What to tell the worker.
    #[must_use]
    pub fn detail(&self) -> String {
        match self {
            Self::NoArtifact => "no pull request on the session".to_owned(),
            Self::BlobUnreadable { path } => format!("could not read '{path}' at head"),
            Self::NotOpen { state } => format!("artifact is {state}, not open"),
            Self::NoCommitsAhead => "branch has no commits ahead of base".to_owned(),
            Self::RuntimeArtifact { files } => {
                format!("runtime artifacts in diff: {}", list(files))
            }
            Self::Binary { files } => format!(
                "binaries in diff: {} — a text store is not an artifact store; commit a pointer instead",
                list(files)
            ),
            Self::CredentialShaped { files } => {
                format!("credential-shaped files in diff: {}", list(files))
            }
            Self::ScopeTooWide { files, limit } => {
                format!("scope too wide: {files} files, limit {limit}")
            }
        }
    }
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code(), self.detail())
    }
}

fn list(files: &[String]) -> String {
    files
        .iter()
        .take(3)
        .cloned()
        .collect::<Vec<String>>()
        .join(", ")
}

/// What the deterministic screen decided.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// The artifact is already merged: the work landed, and there is nothing to review or to spend.
    AlreadyMerged {
        /// The artifact.
        reference: ArtifactRef,
        /// Why it is being closed, for the record.
        reason: String,
    },
    /// Refused before any judgement was sought.
    Refused(Refusal),
    /// Reviewable: this is what a judge may read.
    Review(Packet),
}

/// The reviewable change set.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Packet {
    /// The artifact.
    pub reference: ArtifactRef,
    /// The commit the packet was built at.
    pub head_sha: String,
    /// How many files.
    pub files: usize,
    /// How many commits ahead of base.
    pub commits: usize,
    /// The diff text, bounded by the gate's limit.
    pub text: String,
}

/// What the gate will and will not accept.
#[derive(Debug, Clone)]
pub struct Limits {
    /// The most changed files to review.
    pub max_files: usize,
    /// The most characters of diff the packet carries.
    pub max_packet_chars: usize,
    /// How many bytes of a blob the binary sniff reads.
    pub sniff_bytes: usize,
    /// Paths that are runtime state rather than source.
    pub runtime_artifacts: Vec<Regex>,
    /// Extensions that are binary whatever their content.
    pub binary_extensions: Regex,
    /// Filenames that are credentials by convention.
    pub credential_shaped: Regex,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_files: DEFAULT_MAX_FILES,
            max_packet_chars: DEFAULT_MAX_PACKET_CHARS,
            sniff_bytes: DEFAULT_SNIFF_BYTES,
            runtime_artifacts: vec![
                Regex::new(r"(^|/)(CONTEXT\.md)$").expect("the default runtime pattern compiles"),
                Regex::new(r"(^|/)(\.agent-run-.*\.log)$")
                    .expect("the default runtime pattern compiles"),
                Regex::new(r"(^|/)(\.forgejo)$").expect("the default runtime pattern compiles"),
            ],
            // Case-insensitive, as the reference's `re.I` was: `LOGO.PNG` is a PNG.
            binary_extensions: Regex::new(
                r"(?i)\.(pyc|pyo|so|dylib|dll|o|a|bin|zip|gz|tgz|xz|bz2|7z|png|jpe?g|gif|webp|ico|pdf|woff2?|ttf|otf|mp4|mov|wav|mp3|pt|pth|safetensors|onnx|gguf|npz?|pkl|db|sqlite3?)$",
            )
            .expect("the default binary pattern compiles"),
            // `(?i)` and `\.env(\..*)?` as well: `.env.local` is the file people actually commit, and
            // `.ENV` / `SERVER.PEM` / `server.KEY` are the same file on a case-insensitive filesystem.
            credential_shaped: Regex::new(
                r"(?i)(^|/)(\.env(\..*)?|id_rsa|id_ed25519|.*\.pem|.*\.key|secrets?\.ya?ml)$",
            )
            .expect("the default credential pattern compiles"),
        }
    }
}

/// The deterministic screen.
pub struct Gate<'a> {
    source: &'a dyn ChangeSetSource,
    limits: Limits,
}

impl<'a> Gate<'a> {
    /// Wire the gate to a source.
    #[must_use]
    pub fn new(source: &'a dyn ChangeSetSource) -> Self {
        Self {
            source,
            limits: Limits::default(),
        }
    }

    /// Use different limits.
    #[must_use]
    pub fn with_limits(mut self, limits: Limits) -> Self {
        self.limits = limits;
        self
    }

    /// The limits in force.
    #[must_use]
    pub fn limits(&self) -> &Limits {
        &self.limits
    }

    /// Screen one change set. No judgement is sought.
    ///
    /// # Errors
    /// A source failure — the gate does not turn "the forge did not answer" into a verdict.
    pub fn screen(&self, reference: &ArtifactRef) -> Result<Outcome, SourceError> {
        let Some(pull) = self.source.pull(reference)? else {
            return Ok(Outcome::Refused(Refusal::NoArtifact));
        };
        if pull.state == PullState::Merged {
            return Ok(Outcome::AlreadyMerged {
                reference: reference.clone(),
                reason: "artifact already merged".to_owned(),
            });
        }
        if pull.state != PullState::Open {
            return Ok(Outcome::Refused(Refusal::NotOpen {
                state: pull.state.as_str().to_owned(),
            }));
        }

        let files = self.source.files(reference)?;
        let commits = self.source.commits(reference)?;

        if commits.is_empty() {
            return Ok(Outcome::Refused(Refusal::NoCommitsAhead));
        }

        let runtime: Vec<String> = files
            .iter()
            .filter(|file| {
                self.limits
                    .runtime_artifacts
                    .iter()
                    .any(|pattern| pattern.is_match(&file.filename))
            })
            .map(|file| file.filename.clone())
            .collect();
        if !runtime.is_empty() {
            return Ok(Outcome::Refused(Refusal::RuntimeArtifact {
                files: runtime,
            }));
        }

        let mut binary: Vec<String> = files
            .iter()
            .filter(|file| self.limits.binary_extensions.is_match(&file.filename))
            .map(|file| file.filename.clone())
            .collect();
        // An absent patch is not a binary signal: the forge omits it for a large text file too, and a
        // fifty-line document would be refused as one. Sniff the blob at head instead.
        for file in &files {
            if file.patch.is_some()
                || !file.changed()
                || file.deleted()
                || binary.contains(&file.filename)
            {
                continue;
            }
            match self.source.blob_head(reference, &file.filename)? {
                Some(head) => {
                    if head
                        .iter()
                        .take(self.limits.sniff_bytes)
                        .any(|byte| *byte == 0)
                    {
                        binary.push(file.filename.clone());
                    }
                }
                // A source that cannot read a blob has not told us it is text. It is refused for the same
                // reason a binary is: nobody can review a file they cannot read.
                None => {
                    return Ok(Outcome::Refused(Refusal::BlobUnreadable {
                        path: file.filename.clone(),
                    }));
                }
            }
        }
        if !binary.is_empty() {
            return Ok(Outcome::Refused(Refusal::Binary { files: binary }));
        }

        let credentials: Vec<String> = files
            .iter()
            .filter(|file| self.limits.credential_shaped.is_match(&file.filename))
            .map(|file| file.filename.clone())
            .collect();
        if !credentials.is_empty() {
            return Ok(Outcome::Refused(Refusal::CredentialShaped {
                files: credentials,
            }));
        }

        if files.len() > self.limits.max_files {
            return Ok(Outcome::Refused(Refusal::ScopeTooWide {
                files: files.len(),
                limit: self.limits.max_files,
            }));
        }

        let mut text = String::new();
        for file in &files {
            if text.chars().count() >= self.limits.max_packet_chars {
                break;
            }
            let body = match &file.patch {
                Some(patch) => patch.clone(),
                None if file.deleted() => "(deleted)".to_owned(),
                None => match self.source.blob_head(reference, &file.filename)? {
                    Some(head) => String::from_utf8_lossy(&head).into_owned(),
                    None => {
                        return Ok(Outcome::Refused(Refusal::BlobUnreadable {
                            path: file.filename.clone(),
                        }));
                    }
                },
            };
            text.push_str(&format!("--- {}\n{body}\n", file.filename));
        }

        Ok(Outcome::Review(Packet {
            reference: reference.clone(),
            head_sha: pull.head_sha,
            files: files.len(),
            commits: commits.len(),
            text: truncate_chars(&text, self.limits.max_packet_chars),
        }))
    }
}

fn truncate_chars(text: &str, limit: usize) -> String {
    if text.chars().count() <= limit {
        return text.to_owned();
    }
    text.chars().take(limit).collect()
}

/// Which way a verdict points.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    /// Advance the work.
    Approve,
    /// Send it back.
    Redirect,
}

impl Verdict {
    /// The wire form.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Approve => "approve",
            Self::Redirect => "redirect",
        }
    }

    /// Parse the wire form, case-insensitively.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        let text = text.trim().to_ascii_lowercase();
        [Self::Approve, Self::Redirect]
            .into_iter()
            .find(|verdict| verdict.as_str() == text)
    }
}

/// A verdict that may be acted on, with the reason it gives.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Judgement {
    /// Which way it points.
    pub verdict: Verdict,
    /// Why. Never empty: a verdict without a reason is refused before it gets here.
    pub reason: String,
}

/// Why no verdict was applied.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SkipReason {
    /// The text held neither keyword.
    Missing,
    /// A verdict keyword that the clause in front of it negates: "do not approve" is not an approval.
    Negated,
    /// The text held both keywords: ambiguity is not an approval, and taking the first one would make it
    /// one.
    Ambiguous,
    /// A verdict was named that the contract does not know.
    Unrecognised {
        /// What it said.
        value: String,
    },
    /// A verdict with nothing behind it.
    NoReason,
    /// The judge could not answer.
    Unavailable {
        /// What went wrong.
        detail: String,
    },
    /// The session was not waiting for review.
    NotInReview {
        /// Where it is instead.
        state: String,
    },
}

impl SkipReason {
    /// A stable code, for counting.
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::Missing => "no_verdict",
            Self::Negated => "negated_verdict",
            Self::Ambiguous => "ambiguous_verdict",
            Self::Unrecognised { .. } => "unrecognised_verdict",
            Self::NoReason => "no_reason",
            Self::Unavailable { .. } => "reviewer_unavailable",
            Self::NotInReview { .. } => "not_in_review",
        }
    }
}

impl fmt::Display for SkipReason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Missing => f.write_str("no verdict in the review text"),
            Self::Negated => f.write_str("the verdict is negated by the clause before it"),
            Self::Ambiguous => f.write_str("both verdicts appear in the review text"),
            Self::Unrecognised { value } => {
                write!(f, "unrecognised verdict '{value}'")
            }
            Self::NoReason => f.write_str("a verdict with no reason"),
            Self::Unavailable { detail } => write!(f, "reviewer unavailable: {detail}"),
            Self::NotInReview { state } => write!(f, "session is {state}, not {REVIEW_STATE}"),
        }
    }
}

/// What the text was worth.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VerdictOutcome {
    /// Act on this.
    Apply(Judgement),
    /// Do not act: nothing moves forward, and nothing moves backward either.
    Skip(SkipReason),
}

static VERDICT_WORDS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\b(APPROVE|REDIRECT)\b").expect("the verdict pattern compiles")
});

/// Words in front of a verdict that turn it into its own opposite.
///
/// A keyword match is a word, not a sentence: `"do not approve this"` contains `approve` and means the
/// reverse. The reference read the keyword and took the rest as the reason, so a reviewer writing "cannot
/// approve" produced an approval whose reason was "this".
static NEGATION: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        // The typographic apostrophe is written as an escape, not as itself: in source it is
        // indistinguishable from the ASCII one at a glance, which is exactly the ambiguity a pattern that
        // decides *whether a merge happens* cannot afford.
        r"(?i)\b(not|cannot|can't|can\u{2019}t|don't|don\u{2019}t|won't|won\u{2019}t|never|shouldn't|shouldn\u{2019}t|unable\s+to|no)\b",
    )
    .expect("the negation pattern compiles")
});

/// Whether the clause in front of a keyword negates it.
///
/// The clause, not the sentence: `"not only is this correct, approve"` means approve, and a window that
/// crossed the comma would skip it. The price of the narrower window is a miss on `"it is not the case that
/// you should approve"`, which is convoluted enough that a reviewer can be asked to say it plainly.
fn negated(text: &str, keyword_start: usize) -> bool {
    let start = text[..keyword_start]
        .rfind([',', ';', ':', '.', '!', '?', '\n'])
        .map_or(0, |index| index + 1);
    NEGATION.is_match(&text[start..keyword_start])
}

/// Read a verdict out of free text: exactly one keyword, and something after it.
///
/// This is the reference's [`parse_verdict`](self) contract with one change: two keywords make the text
/// ambiguous instead of resolving to whichever came first. `"do not approve — redirect"` used to read as
/// an approval.
#[must_use]
pub fn parse_verdict(text: &str) -> VerdictOutcome {
    let mut found: Vec<(Verdict, usize, usize)> = Vec::new();
    for captures in VERDICT_WORDS.captures_iter(text) {
        let Some(whole) = captures.get(0) else {
            continue;
        };
        let Some(word) = Verdict::parse(whole.as_str()) else {
            continue;
        };
        found.push((word, whole.start(), whole.end()));
    }
    let mut kinds: Vec<Verdict> = found.iter().map(|(verdict, _, _)| *verdict).collect();
    kinds.sort_unstable_by_key(|verdict| verdict.as_str());
    kinds.dedup();
    match kinds.len() {
        0 => VerdictOutcome::Skip(SkipReason::Missing),
        1 => {
            // The first occurrence the clause does not negate, or nothing: a text that only ever says
            // "cannot approve" has not approved anything.
            let chosen = found
                .iter()
                .find(|(_, start, _)| !negated(text, *start))
                .map(|(verdict, _, end)| (*verdict, *end));
            match chosen {
                Some((verdict, end)) => match reason_after(text, end) {
                    Some(reason) => VerdictOutcome::Apply(Judgement { verdict, reason }),
                    None => VerdictOutcome::Skip(SkipReason::NoReason),
                },
                None => VerdictOutcome::Skip(SkipReason::Negated),
            }
        }
        _ => VerdictOutcome::Skip(SkipReason::Ambiguous),
    }
}

/// Read a judgement out of a judge's answer: a JSON object if there is one, the word contract otherwise.
///
/// The JSON path reads only the `verdict` field, so a reason that contains the word "approve" cannot flip
/// a redirect. The text path is [`parse_verdict`].
#[must_use]
pub fn parse_judgement(text: &str) -> VerdictOutcome {
    if let Json::Object(object) = json_object(text) {
        if let Some(field) = object.get("verdict") {
            let named = match field {
                Json::String(value) => value.clone(),
                other => other.to_string(),
            };
            let Some(verdict) = Verdict::parse(&named) else {
                return VerdictOutcome::Skip(SkipReason::Unrecognised { value: named });
            };
            let reason = object
                .get("reason")
                .and_then(Json::as_str)
                .map(str::trim)
                .filter(|reason| !reason.is_empty())
                .map(|reason| truncate_chars(reason, MAX_REASON_CHARS));
            return match reason {
                Some(reason) => VerdictOutcome::Apply(Judgement { verdict, reason }),
                None => VerdictOutcome::Skip(SkipReason::NoReason),
            };
        }
        // An object with no verdict is a judgement nobody made.
        return VerdictOutcome::Skip(SkipReason::Missing);
    }
    parse_verdict(text)
}

fn json_object(text: &str) -> Json {
    if let Ok(value) = serde_json::from_str::<Json>(text.trim()) {
        return value;
    }
    // The reference looked for the first brace-delimited run in a prose answer, which is how a model that
    // wraps its JSON in a sentence still gets read.
    match (text.find('{'), text.rfind('}')) {
        (Some(start), Some(end)) if end > start => {
            serde_json::from_str(&text[start..=end]).unwrap_or(Json::Null)
        }
        _ => Json::Null,
    }
}

fn reason_after(text: &str, end: usize) -> Option<String> {
    let rest = text
        .get(end..)?
        .trim_start_matches([':', '—', '-', '–', ' ']);
    let reason = truncate_chars(rest.trim(), MAX_REASON_CHARS);
    (!reason.is_empty()).then_some(reason)
}

/// Why a judge could not answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JudgeError {
    /// What went wrong.
    pub detail: String,
}

impl JudgeError {
    /// A judge failure.
    #[must_use]
    pub fn new(detail: impl Into<String>) -> Self {
        Self {
            detail: detail.into(),
        }
    }
}

impl fmt::Display for JudgeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "judge: {}", self.detail)
    }
}

impl std::error::Error for JudgeError {}

/// The judgement, as a seam.
pub trait Judge: Send + Sync {
    /// Read the packet and say what you think, in whatever text the deployment's model produces. The
    /// crate does not care about the format: [`parse_judgement`] handles both a JSON answer and prose.
    ///
    /// # Errors
    /// Any failure to obtain an answer. An error never becomes an approval.
    fn judge(&self, packet: &Packet) -> Result<String, JudgeError>;
}

/// What the deployment did with a judgement it was handed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Applied {
    /// The artifact was merged by this call.
    Merged,
    /// The artifact had already been merged; the session was closed to match.
    AlreadyMerged,
    /// The work was sent back for another turn.
    Redirected {
        /// Which turn the work is now on, when the state machine says.
        turn: Option<u32>,
    },
    /// The state machine escalated it instead of sending it back.
    Escalated {
        /// Where it went.
        to: String,
    },
    /// The applier declined to act, and said why.
    Withheld {
        /// Why.
        detail: String,
    },
}

/// Why an applier could not act.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApplyError {
    /// What went wrong.
    pub detail: String,
}

impl ApplyError {
    /// An applier failure.
    #[must_use]
    pub fn new(detail: impl Into<String>) -> Self {
        Self {
            detail: detail.into(),
        }
    }
}

impl fmt::Display for ApplyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "applier: {}", self.detail)
    }
}

impl std::error::Error for ApplyError {}

/// Where a validated verdict goes.
///
/// The crate validates; the deployment acts. An applier wired to a lease store would merge the artifact
/// and close the session, or reopen it with the reason as guidance — the crate neither knows nor needs to.
pub trait VerdictApplier: Send + Sync {
    /// Act on a judgement.
    ///
    /// # Errors
    /// Any failure to act. A failure is not a verdict, and nothing in this crate retries it.
    fn apply(&self, reference: &ArtifactRef, judgement: &Judgement) -> Result<Applied, ApplyError>;
}

/// The session, as the gate needs to see it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionView {
    /// The story the session belongs to.
    pub story_id: String,
    /// Where the session is.
    pub state: String,
    /// The artifact the body landed, when it landed one.
    pub external_ref: Option<String>,
}

impl SessionView {
    /// A session waiting for review of `external_ref`.
    #[must_use]
    pub fn in_review(story_id: &str, external_ref: &str) -> Self {
        Self {
            story_id: story_id.to_owned(),
            state: REVIEW_STATE.to_owned(),
            external_ref: Some(external_ref.to_owned()),
        }
    }
}

/// What happened to one session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reviewed {
    /// Nothing was done, and nothing should be.
    Skipped {
        /// The story.
        story: String,
        /// Why.
        why: SkipReason,
    },
    /// The change set was refused before a judgement was sought.
    Refused {
        /// The story.
        story: String,
        /// Why.
        refusal: Refusal,
    },
    /// The artifact had already landed; the session should be closed to match.
    AlreadyMerged {
        /// The story.
        story: String,
        /// Why.
        reason: String,
    },
    /// A judgement was validated and applied.
    Applied {
        /// The story.
        story: String,
        /// The verdict.
        verdict: Verdict,
        /// What the deployment did with it.
        applied: Applied,
    },
}

/// Why a review run could not complete.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// The source failed. This is not a verdict, and the session is left alone.
    Source(SourceError),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Source(error) => write!(f, "{error}"),
        }
    }
}

impl std::error::Error for Error {}

impl From<SourceError> for Error {
    fn from(error: SourceError) -> Self {
        Self::Source(error)
    }
}

/// Review one session: screen, judge, validate, apply — or stop at the first reason not to.
///
/// # Errors
/// A source failure. A judge failure is a [`SkipReason::Unavailable`], and an applier failure is
/// [`Applied::Withheld`]: neither is an error the caller must handle, because neither may move work.
pub fn review_one(
    gate: &Gate<'_>,
    judge: &dyn Judge,
    applier: &dyn VerdictApplier,
    session: &SessionView,
) -> Result<Reviewed, Error> {
    if session.state != REVIEW_STATE {
        return Ok(Reviewed::Skipped {
            story: session.story_id.clone(),
            why: SkipReason::NotInReview {
                state: session.state.clone(),
            },
        });
    }
    let Some(reference) = session.external_ref.as_deref().and_then(ArtifactRef::parse) else {
        return Ok(Reviewed::Refused {
            story: session.story_id.clone(),
            refusal: Refusal::NoArtifact,
        });
    };

    let packet = match gate.screen(&reference)? {
        Outcome::Refused(refusal) => {
            return Ok(Reviewed::Refused {
                story: session.story_id.clone(),
                refusal,
            });
        }
        Outcome::AlreadyMerged { reason, .. } => {
            return Ok(Reviewed::AlreadyMerged {
                story: session.story_id.clone(),
                reason,
            });
        }
        Outcome::Review(packet) => packet,
    };

    let text = match judge.judge(&packet) {
        Ok(text) => text,
        Err(error) => {
            return Ok(Reviewed::Skipped {
                story: session.story_id.clone(),
                why: SkipReason::Unavailable {
                    detail: error.detail,
                },
            });
        }
    };

    match parse_judgement(&text) {
        VerdictOutcome::Skip(why) => Ok(Reviewed::Skipped {
            story: session.story_id.clone(),
            why,
        }),
        VerdictOutcome::Apply(judgement) => {
            let applied = applier
                .apply(&reference, &judgement)
                .unwrap_or_else(|error| Applied::Withheld {
                    detail: error.detail,
                });
            Ok(Reviewed::Applied {
                story: session.story_id.clone(),
                verdict: judgement.verdict,
                applied,
            })
        }
    }
}
