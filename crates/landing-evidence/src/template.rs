//! The words a landing writes, as data.
//!
//! Five texts are produced by this crate: a commit message, a pull request title, a pull request body,
//! the receipt marker that makes a receipt recognisable on a re-run, and the receipt body. Each is a
//! [`Template`] with named slots, and each has a default that carries nothing estate-specific: the
//! story identifier arrives from the caller, the branch and the identity arrive from observations, and
//! the run-scoped vocabulary is the caller's to spell.
//!
//! A template is validated once, at construction: every slot it names must be one this crate fills, so
//! a template is never rendered with a slot silently empty for a reason nobody can see. Slots are
//! `{name}`; a `{` that never closes and a `}` that closes nothing are both refused, so there is no
//! escaping to get wrong.
//!
//! # The slots
//!
//! | slot | what fills it |
//! |---|---|
//! | `{story}` | the story identifier |
//! | `{subject}` | the story's subject, or the story identifier when the ledger had none |
//! | `{slug}` | the branch with the first `prefix/` removed, which is what a title wants |
//! | `{identity}` | the working identity the run was given |
//! | `{branch}` | the branch the worktree is on |
//! | `{commits}` | how many commits are ahead of base |
//! | `{pull_request}` | ` \| pull request <address>`, or nothing when the plan holds no address |
//!
//! `{pull_request}` carries its own separator so that a template does not have to render a dangling
//! label, and it is empty when the plan is going to open the pull request itself: a plan cannot know
//! an address it has not been told. That shortfall is named in the plan as a deviation rather than
//! papered over with a placeholder.

use std::fmt;

use crate::{Refusal, plan::truncate_chars};

/// Every slot a template may name.
pub const SLOTS: &[&str] = &[
    "story",
    "subject",
    "slug",
    "identity",
    "branch",
    "commits",
    "pull_request",
];

/// A text with named slots, filled once and never re-parsed.
///
/// Compared by its source text, so two styles built from the same words are the same style.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Template {
    source: String,
}

impl Template {
    /// Read a template, refusing one this crate could not fill unambiguously.
    ///
    /// # Errors
    ///
    /// [`Refusal::MalformedTemplate`] for a byte that is not printable ASCII, a `{` that never closes,
    /// a `}` that closes nothing, or a slot name that is empty or not lowercase; [`Refusal::UnknownSlot`]
    /// for a name that is not in [`SLOTS`].
    pub fn new(source: impl Into<String>) -> Result<Self, Refusal> {
        let source = source.into();
        let malformed = |problem: &'static str| Refusal::MalformedTemplate {
            found: source.clone(),
            problem,
        };

        if !source
            .bytes()
            .all(|byte| byte == b'\n' || byte == b'\t' || (0x20..=0x7e).contains(&byte))
        {
            return Err(malformed(
                "it holds a control character or a non-ASCII byte; this crate writes ASCII only",
            ));
        }

        let mut rest = source.as_str();
        while let Some(open) = rest.find('{') {
            let before = &rest[..open];
            if before.contains('}') {
                return Err(malformed("a '}' closes no slot"));
            }
            let after = &rest[open + 1..];
            let Some(close) = after.find('}') else {
                return Err(malformed("a '{' is never closed"));
            };
            let name = &after[..close];
            if name.is_empty() {
                return Err(malformed("a slot has no name"));
            }
            if !name
                .bytes()
                .all(|byte| byte.is_ascii_lowercase() || byte == b'_')
            {
                return Err(malformed("a slot name is not lowercase ASCII or '_'"));
            }
            if !SLOTS.contains(&name) {
                return Err(Refusal::UnknownSlot {
                    found: name.to_owned(),
                    known: SLOTS,
                });
            }
            rest = &after[close + 1..];
        }
        if rest.contains('}') {
            return Err(malformed("a '}' closes no slot"));
        }

        Ok(Self { source })
    }

    /// The template's own text, with its slots as they are spelled.
    #[must_use]
    pub fn source(&self) -> &str {
        &self.source
    }

    /// A template built from a string this crate ships.
    ///
    /// Unchecked on purpose, and private to this module: the only caller is [`LandingStyle::new`],
    /// whose arguments are constants of this file and are parsed by the
    /// `every_default_template_is_well_formed` test. Nothing a caller supplies reaches here, so this
    /// cannot be used to smuggle in an unvalidated template.
    fn literal(source: &'static str) -> Self {
        Self {
            source: source.to_owned(),
        }
    }

    /// Whether this template names a slot.
    ///
    /// A plan asks this before claiming that its receipt names the pull request address: a template
    /// that never mentions `{pull_request}` cannot be short of one.
    #[must_use]
    pub fn uses(&self, slot: &str) -> bool {
        self.source.contains(&format!("{{{slot}}}"))
    }

    /// Fill the template. A slot with no value in `values` renders as nothing.
    #[must_use]
    pub fn render(&self, values: &[(&str, &str)]) -> String {
        let mut out = String::with_capacity(self.source.len() + 32);
        let mut rest = self.source.as_str();
        while let Some(open) = rest.find('{') {
            out.push_str(&rest[..open]);
            let after = &rest[open + 1..];
            let Some(close) = after.find('}') else {
                // Unreachable: `new` refuses an unclosed slot. Copying the remainder is the only
                // total answer, and it is what the source text says.
                rest = &rest[open..];
                break;
            };
            let name = &after[..close];
            if let Some((_, value)) = values.iter().find(|(key, _)| *key == name) {
                out.push_str(value);
            }
            rest = &after[close + 1..];
        }
        out.push_str(rest);
        out
    }
}

impl fmt::Display for Template {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.source)
    }
}

/// The branch a pull request title names: everything after the first `/`.
///
/// A branch is provisioned as `prefix/story-slug`, and the prefix is the same for every story in the
/// repository, so a title carrying it says nothing a reader does not already know.
#[must_use]
pub fn slug_of(branch: &str) -> &str {
    match branch.split_once('/') {
        Some((_, after)) => after,
        None => branch,
    }
}

/// The five texts a landing writes, as data.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LandingStyle {
    /// The commit message. Default `{story}: {subject}`, truncated to
    /// [`COMMIT_SUBJECT_MAX_CHARS`](crate::COMMIT_SUBJECT_MAX_CHARS) characters.
    pub commit_message: Template,
    /// The pull request title. Default `{story}: {slug}`, truncated to
    /// [`TITLE_MAX_CHARS`](crate::TITLE_MAX_CHARS) characters.
    pub pull_request_title: Template,
    /// The pull request body. Default: `Opened by the working identity {identity} for {story}.`, with
    /// the identity in backticks.
    pub pull_request_body: Template,
    /// The marker that makes a receipt recognisable on a re-run. Default `[{identity}] branch {branch}`,
    /// which is the marker the reference looks for before it posts a second receipt.
    pub receipt_marker: Template,
    /// The receipt body. Default `[{identity}] branch {branch} | commits {commits}{pull_request}` and
    /// a second paragraph saying the run landed itself.
    pub receipt_body: Template,
    /// The checkpoint commit message. Default `{story}: checkpoint (turn ended early)`, truncated to
    /// [`COMMIT_SUBJECT_MAX_CHARS`](crate::COMMIT_SUBJECT_MAX_CHARS) characters.
    pub checkpoint_message: Template,
}

impl LandingStyle {
    /// Build a style from the documented defaults.
    ///
    /// No template is checked here, because a caller cannot influence these strings: they are
    /// constants of this file, and `every_default_template_is_well_formed` parses each one, so a
    /// malformed default fails the suite rather than a caller's run. A constructor that parsed its
    /// own literals could only report a defect of this crate by panicking or by refusing, and
    /// neither belongs on a path every caller takes.
    #[must_use]
    pub fn new() -> Self {
        Self {
            commit_message: Template::literal("{story}: {subject}"),
            pull_request_title: Template::literal("{story}: {slug}"),
            pull_request_body: Template::literal(
                "Opened by the working identity `{identity}` for {story}.",
            ),
            receipt_marker: Template::literal("[{identity}] branch {branch}"),
            receipt_body: Template::literal(
                "[{identity}] branch {branch} | commits {commits}{pull_request}\n\n\
                 landed by the working identity itself; no orchestrator attribution.",
            ),
            checkpoint_message: Template::literal("{story}: checkpoint (turn ended early)"),
        }
    }

    /// The commit message for one story.
    #[must_use]
    pub fn commit_message(&self, story: &str, subject: &str) -> String {
        let rendered = self
            .commit_message
            .render(&[("story", story), ("subject", subject)]);
        truncate_chars(&rendered, crate::COMMIT_SUBJECT_MAX_CHARS)
    }

    /// The pull request title for one branch.
    #[must_use]
    pub fn pull_request_title(&self, story: &str, branch: &str) -> String {
        let rendered = self.pull_request_title.render(&[
            ("story", story),
            ("branch", branch),
            ("slug", slug_of(branch)),
        ]);
        truncate_chars(&rendered, crate::TITLE_MAX_CHARS)
    }

    /// The pull request body for one story and identity.
    #[must_use]
    pub fn pull_request_body(&self, identity: &str, story: &str) -> String {
        self.pull_request_body
            .render(&[("identity", identity), ("story", story)])
    }

    /// The checkpoint commit message for one story.
    #[must_use]
    pub fn checkpoint_message(&self, story: &str) -> String {
        let rendered = self.checkpoint_message.render(&[("story", story)]);
        truncate_chars(&rendered, crate::COMMIT_SUBJECT_MAX_CHARS)
    }

    /// The receipt marker for one identity on one branch.
    #[must_use]
    pub fn receipt_marker(&self, identity: &str, branch: &str) -> String {
        self.receipt_marker
            .render(&[("identity", identity), ("branch", branch)])
    }

    /// The receipt body for one landing.
    ///
    /// `pull_request` is the address the plan holds, and `None` when the plan opens the pull request
    /// itself: the clause renders as nothing rather than as an address nobody knows.
    #[must_use]
    pub fn receipt_body(
        &self,
        identity: &str,
        branch: &str,
        story: &str,
        commits: u32,
        pull_request: Option<&str>,
    ) -> String {
        let commits = commits.to_string();
        let clause = match pull_request {
            Some(address) => format!(" | pull request {address}"),
            None => String::new(),
        };
        self.receipt_body.render(&[
            ("identity", identity),
            ("branch", branch),
            ("story", story),
            ("commits", commits.as_str()),
            ("pull_request", clause.as_str()),
        ])
    }
}

impl Default for LandingStyle {
    fn default() -> Self {
        Self::new()
    }
}

/// The two branch names a repository may call its integration line.
///
/// Story work lands on the preferred branch so that the fallback moves only by promotion; a
/// repository that has not adopted that procedure keeps the old behaviour rather than failing to land,
/// so a base is resolved by asking whether the preferred branch exists.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BaseCandidates {
    /// The branch a landing prefers, when the repository has one.
    pub preferred: String,
    /// The branch a landing falls back to.
    pub fallback: String,
}

impl BaseCandidates {
    /// Build a pair of candidate bases.
    #[must_use]
    pub fn new(preferred: impl Into<String>, fallback: impl Into<String>) -> Self {
        Self {
            preferred: preferred.into(),
            fallback: fallback.into(),
        }
    }
}

impl Default for BaseCandidates {
    /// `working` and `main`, which are the reference's two names and the two most deployments use.
    fn default() -> Self {
        Self::new("working", "main")
    }
}

/// Everything a landing or a checkpoint may be told to do differently.
///
/// One value, so a caller cannot wire a landing to one artifact list and a checkpoint to another by
/// accident: the difference between them is a field, in one place, and it is documented.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Policy {
    /// The two branch names to choose a base from when the caller names none.
    pub base: BaseCandidates,
    /// The paths a landing leaves out of its commit.
    pub artifacts: crate::ArtifactRules,
    /// The paths a checkpoint leaves out of its commit. Narrower than [`Policy::artifacts`] on
    /// purpose; see [`ArtifactRules::checkpoint_default`](crate::ArtifactRules::checkpoint_default).
    pub checkpoint_artifacts: crate::ArtifactRules,
    /// The texts a landing writes.
    pub style: LandingStyle,
}

impl Default for Policy {
    fn default() -> Self {
        Self {
            base: BaseCandidates::default(),
            artifacts: crate::ArtifactRules::default_landing(),
            checkpoint_artifacts: crate::ArtifactRules::checkpoint_default(),
            style: LandingStyle::default(),
        }
    }
}
