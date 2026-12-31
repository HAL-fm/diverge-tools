//! A public tree built from a private one, and a second pair of eyes that does not trust the first.
//!
//! Two halves, and the second is the one that matters:
//!
//! - [`stage`] builds the public tree from an allow-list. Nothing that the list does not name is
//!   published; nothing is copied and then filtered.
//! - [`rewrite`] replaces the private tokens that are going to ship with public stand-ins.
//! - [`verify`] reads the built tree and the rules, and refuses to publish when a forbidden pattern is
//!   still in it.
//!
//! # The allow-list excludes, it does not filter
//!
//! Publication is a subtraction problem only if someone remembers to subtract, and a filter is only as
//! good as the list of things somebody thought of. [`AllowList`] inverts that: the output paths are
//! resolved from the list *first*, every entry is checked to still name something, and only then is
//! content read for the paths the resolution named. A private file nothing lists is never read, and
//! [`Staged::withheld`] names it and says why, so "it did not ship" is evidence rather than hope. A
//! file added to the private tree after the list was written cannot leak, because nothing copies it.
//!
//! # The verifier does not trust the builder
//!
//! [`verify`] is a free function whose only inputs are a [`Tree`] and a [`RuleSet`]. It cannot see the
//! rewrite's [`Report`], the allow-list, what was staged, or any claim that the tree was already
//! sanitised. A rule set that misses a case is exactly the failure this crate exists to catch, and the
//! way to catch it is to have something that reads the output rather than a second opinion about it.
//! [`Publication::run`] runs it unconditionally, after the rewrite, on the tree that would ship.
//!
//! # Stand-ins are stable
//!
//! A [`StandIn`] is a literal (`text:primary-node`) or a template over capture groups
//! (`template:192.0.2.\1`). It counts nothing and remembers nothing, so the same private token becomes
//! the same public token on every page, in every file, and on every run: a public tree diffs cleanly
//! against the last one, and an address that keeps its host octet (`198.51.100.7` becoming `192.0.2.7`)
//! still describes a coherent system instead of a smear of placeholders. An address that maps into
//! RFC 5737 documentation space points at nothing real, which is the point.
//!
//! # Determinism
//!
//! [`Tree`] is ordered by path, so the built tree, the touched list and the report do not depend on
//! the order the caller presented its files in. Findings are sorted by path, line, kind and matched
//! text, so the finding that stands for a refusal is the same one every run: not the first one the
//! rule loop happened to reach ([`verify`] explains why that matters). The first refusal a build
//! raises is chosen from a sorted list, so two allow-lists with the same defect report the same
//! path whichever order they were written in.
//!
//! # What fails closed
//!
//! A rule set that cannot apply is refused rather than ignored: an unknown pattern kind
//! ([`Refusal::UnknownPattern`]), a malformed pattern or stand-in, a stand-in that refers to a capture
//! group the pattern does not have, a kind that is not a usable label, and, the structural one, a
//! forbidden pattern that no rewrite rule covers ([`Refusal::ForbiddenWithoutStandIn`]), because a
//! pattern nothing rewrites can never be made unreachable. A rule set with no forbidden patterns at
//! all is refused ([`Refusal::NoForbiddenPatterns`]): a verifier that cannot fail is not a verifier. An
//! empty allow-list ([`Refusal::EmptyAllowList`]), an allow-list that names a path the tree does not
//! have ([`Refusal::MissingInput`]), an allow-list whose members exclude each other
//! ([`Refusal::EmptyPublication`]), two producers claiming one output path
//! ([`Refusal::DuplicateTarget`]) and a replacement writing to an excluded path
//! ([`Refusal::ExcludedTarget`]) are all refusals too. [`verify`] refuses an empty tree rather than
//! reporting it clean.
//!
//! # Where this is stricter than the reference
//!
//! The reference was a command line over a real tree, and four of its behaviours ended in something a
//! publisher had to catch by eye. Each is a refusal here, and each has a test that records what the
//! reference did, so the divergence is a decision on the record:
//!
//! 1. **An empty allow-list.** The reference published nothing and exited 0.
//! 2. **Two producers on one output path.** The reference took whichever copy ran last.
//! 3. **A forbidden pattern nothing rewrites.** The reference accepted the rule set and then reported
//!    findings on every run it ever made.
//! 4. **A rules file with no forbidden patterns at all.** The reference verified clean, trivially.
//!
//! Four further differences are structural rather than fail-open:
//!
//! - **Patterns are typed, not regular expressions.** A [`Pattern`] is a word, a prefixed token, an
//!   address prefix or a subdomain apex. The reference compiled a regular expression per rule; this
//!   crate has no dependencies and will not hide a second parser inside the thing that is supposed to
//!   be auditable. The four kinds cover every shape the publication rules actually use, and a spec of
//!   any other shape is refused instead of silently never matching.
//! - **Word boundaries are ASCII.** The reference's `\b` was Unicode-aware; a token next to a
//!   non-ASCII letter matched there and matches here. Paths are ASCII by type and every publication
//!   rule is written over ASCII tokens.
//! - **The tree is text by type.** A [`Tree`] holds `String`, so binary content cannot enter one and
//!   the reference's suffix and NUL-byte skipping has nothing left to skip. There is no rule-level
//!   exclusion list either: the allow-list is the single gate, because a second filter is a second
//!   thing to forget.
//! - **The clean verdict names a file count, not a directory.** [`Published::render`] ends
//!   `verified clean: no forbidden patterns in N file(s)` where the reference printed the output
//!   directory it had just written. There is no directory: the tree is the value in hand.
//!
//! One behaviour is kept exactly: rules apply in the order declared, each over the whole text, and a
//! stand-in is never rescanned by the rule that produced it. A rule set whose stand-ins do not
//! themselves match their own patterns therefore rewrites to a fixed point, and running
//! [`rewrite`] twice changes nothing.
//!
//! # No filesystem, no clock, no process
//!
//! Every decision is taken on a [`Tree`], which is a map of path to text. [`TreeSource`] is the seam
//! for a caller reading one off a disk or a store; the crate ships only the in-memory implementation,
//! and no decision needs it.
//!
//! # Example
//!
//! ```
//! use publication_sanitize::{
//!     AllowList, Forbidden, Publication, Rule, RuleSet, Tree, TreePath,
//! };
//!
//! fn main() -> Result<(), Box<dyn std::error::Error>> {
//!     // The private tree, as data. One file is listed, one is excluded, one is never mentioned.
//!     let private = Tree::from_files([
//!         ("docs/guide.md", "Run this on node-7 at 198.51.100.7.\n"),
//!         ("docs/internal.md", "Notes about node-7.\n"),
//!         ("build.key", "not for publication\n"),
//!     ])?;
//!
//!     // The list decides what is read: `docs/internal.md` is excluded and `build.key` is unlisted.
//!     let allow = AllowList::new()
//!         .include("docs")?
//!         .exclude("docs/internal.md")?;
//!
//!     // Every forbidden pattern is covered by a rewrite rule, or the set is refused.
//!     let rules = RuleSet::new(
//!         vec![
//!             Rule::new("host", "word:node-7", "text:primary-node")?,
//!             Rule::new("address", "address:198.51.100", "template:192.0.2.\\1")?,
//!         ],
//!         vec![
//!             Forbidden::new("host", "word:node-7", "a private host name")?,
//!             Forbidden::new("address", "address:198.51.100", "a private address")?,
//!         ],
//!     )?;
//!
//!     let published = Publication::new(allow, rules)?.run(&private)?;
//!     assert!(published.is_clean());
//!     assert_eq!(published.exit_code(), 0);
//!
//!     // The stand-in is stable: the host octet survives, the network does not.
//!     let guide = TreePath::parse("docs/guide.md")?;
//!     assert_eq!(
//!         published.tree().get(&guide),
//!         Some("Run this on primary-node at 192.0.2.7.\n")
//!     );
//!
//!     // Nothing the list did not name reached the public tree.
//!     assert_eq!(published.tree().len(), 1);
//!     assert!(published.render().contains("verified clean"));
//!     Ok(())
//! }
//! ```

#![deny(missing_docs)]

pub mod allow;
pub mod path;
pub mod refusal;
pub mod rewrite;
pub mod rules;
pub mod tree;
pub mod verify;

pub use allow::{AllowList, StageSummary, Staged, Withheld, WithheldReason, stage};
pub use path::TreePath;
pub use refusal::Refusal;
pub use rewrite::{Report, RewriteSummary, Touched, rewrite};
pub use rules::{Forbidden, Found, Part, Pattern, Rule, RuleSet, SUPPORTED_VERSION, StandIn};
pub use tree::{Tree, TreeSource};
pub use verify::{Finding, MAX_MATCHED, MAX_RENDERED, verify};

/// An allow-list and a rule set, wired together: the two halves as one caller drives them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Publication {
    allow: AllowList,
    rules: RuleSet,
}

impl Publication {
    /// Wire an allow-list to a rule set.
    ///
    /// Both halves are validated here as well as where they are used, because a publication that
    /// cannot run should say so before it is handed a tree.
    ///
    /// # Errors
    ///
    /// Anything [`AllowList::validate`] or [`RuleSet::validate`] refuses.
    pub fn new(allow: AllowList, rules: RuleSet) -> Result<Self, Refusal> {
        allow.validate()?;
        rules.validate()?;
        Ok(Self { allow, rules })
    }

    /// The allow-list.
    #[must_use]
    pub fn allow(&self) -> &AllowList {
        &self.allow
    }

    /// The rule set.
    #[must_use]
    pub fn rules(&self) -> &RuleSet {
        &self.rules
    }

    /// Stage, rewrite, then verify, in that order and unconditionally.
    ///
    /// The verifier sees the tree the rewrite produced and the rule set, and nothing else. If it
    /// cannot run, the whole publication fails: a verifier that fails to run is not a verifier that
    /// passed.
    ///
    /// # Errors
    ///
    /// [`Refusal::MissingInput`], [`Refusal::EmptyPublication`], [`Refusal::DuplicateTarget`],
    /// [`Refusal::ExcludedTarget`], [`Refusal::EmptyTree`], plus anything the rule set or the rewrite
    /// refuses. A tree that carries a forbidden pattern is **not** an error: it comes back as
    /// [`Published::Withheld`], with the findings that withheld it.
    pub fn run(&self, private: &Tree) -> Result<Published, Refusal> {
        let staged = stage(private, &self.allow)?;
        let (tree, rewrite) = rewrite(staged.tree(), &self.rules)?;
        let report = Report {
            stage: staged.summary(),
            rewrite,
        };
        let findings = verify(&tree, &self.rules)?;
        if findings.is_empty() {
            Ok(Published::Clean { tree, report })
        } else {
            Ok(Published::Withheld {
                tree,
                report,
                findings,
            })
        }
    }

    /// [`Publication::run`] over a tree read from a source.
    ///
    /// # Errors
    ///
    /// Whatever the source refuses, then as [`Publication::run`].
    pub fn run_from(&self, source: &dyn TreeSource) -> Result<Published, Refusal> {
        let tree = source.load()?;
        self.run(&tree)
    }
}

/// The outcome of a publication run.
///
/// The two variants are the reference's two exit codes: a tree that may ship, and a tree that may not.
/// [`exit_code`](Published::exit_code) says which without a process exit, and the withheld tree is kept
/// so a reviewer can see what was withheld and where.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Published {
    /// The verifier found nothing. This tree may ship.
    Clean {
        /// The tree that may ship.
        tree: Tree,
        /// What the run did.
        report: Report,
    },
    /// The verifier found something. This tree must not ship.
    Withheld {
        /// The tree as it would have shipped, kept for inspection. Do not publish it.
        tree: Tree,
        /// What the run did.
        report: Report,
        /// Every forbidden pattern found, in the order [`verify`] states.
        findings: Vec<Finding>,
    },
}

impl Published {
    /// Whether the tree may ship.
    #[must_use]
    pub const fn is_clean(&self) -> bool {
        matches!(self, Self::Clean { .. })
    }

    /// The tree, whether or not it may ship.
    #[must_use]
    pub fn tree(&self) -> &Tree {
        match self {
            Self::Clean { tree, .. } | Self::Withheld { tree, .. } => tree,
        }
    }

    /// What the run did.
    #[must_use]
    pub fn report(&self) -> &Report {
        match self {
            Self::Clean { report, .. } | Self::Withheld { report, .. } => report,
        }
    }

    /// The findings, empty when the tree is clean.
    #[must_use]
    pub fn findings(&self) -> &[Finding] {
        match self {
            Self::Clean { .. } => &[],
            Self::Withheld { findings, .. } => findings,
        }
    }

    /// The status the reference's command line would have exited with.
    #[must_use]
    pub const fn exit_code(&self) -> u8 {
        match self {
            Self::Clean { .. } => 0,
            Self::Withheld { .. } => 1,
        }
    }

    /// The run rendered the way the reference printed it: the rewrite's one-line account, then either
    /// a clean verdict or a refusal naming up to [`MAX_RENDERED`] findings.
    #[must_use]
    pub fn render(&self) -> String {
        let mut out = self.report().summary();
        out.push('\n');
        match self {
            Self::Clean { tree, .. } => {
                out.push_str(&format!(
                    "verified clean: no forbidden patterns in {} file(s)",
                    tree.len()
                ));
            }
            Self::Withheld { findings, .. } => {
                out.push_str(&format!(
                    "REFUSING TO PUBLISH: {} forbidden finding(s)",
                    findings.len()
                ));
                for finding in findings.iter().take(MAX_RENDERED) {
                    out.push('\n');
                    out.push_str("  ");
                    out.push_str(&finding.render());
                }
            }
        }
        out
    }
}
