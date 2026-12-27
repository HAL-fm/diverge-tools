//! Everything the document says about whose estate it belongs to, supplied by the caller.
//!
//! The reference wrote six deployment facts into its source: the identifier prefix every settled item
//! is minted under, the repository a document is filed in, the handle recorded as the canonizer, the
//! scope label, the scheme of the source URL built when a hypothesis states none, and the metrics key
//! that names the forum the score came from. It also wrote the document's type and domain label, the
//! community a hypothesis with none belongs to, and the title an untitled hypothesis is given.
//!
//! None of those is a fact about deliberation. They are facts about one installation, so they arrive
//! here as data and this crate ships only the generic defaults below. A deployment that wants its own
//! vocabulary starts from [`Profile::default`] and overrides the fields it owns:
//!
//! ```
//! use hypothesis_canonize::{Profile, canonize, CanonizeRequest, Target};
//! # use hypothesis_canonize::{PostView, Timestamp};
//! let profile = Profile {
//!     urn_prefix: "urn:example:notes".to_owned(),
//!     target_repo: "notes".to_owned(),
//!     canonizer: "editor".to_owned(),
//!     ..Profile::default()
//! };
//! let post = PostView {
//!     id: "7",
//!     author_handle: "alice",
//!     content: "A claim with a source at https://example.org/spec.",
//!     ..PostView::default()
//! };
//! let request = CanonizeRequest::new(
//!     Target::Post(&post),
//!     &[],
//!     &profile,
//!     Timestamp::parse("2026-01-01T00:00:00Z").unwrap(),
//! );
//! let artifact = canonize(&request).unwrap();
//! assert_eq!(artifact.urn, "urn:example:notes:a-claim-with-a-source-at-https-example-org-spec");
//! assert_eq!(artifact.target_file, "sources/notes/a-claim-with-a-source-at-https-example-org-spec.md");
//! ```
//!
//! # What a profile may not be
//!
//! Every field is a token the document writes somewhere, so [`Profile::validate`] refuses an empty
//! one, a prefix with a trailing colon (which would mint `urn:x::slug`), a repository name that is
//! not one path segment (which would file a document outside its own directory), a scheme that is not
//! a scheme, and a metrics key that is not a key. A caller that writes `Profile { ..Profile::default() }`
//! and changes nothing gets a valid profile with generic vocabulary.

use crate::Error;

/// The prefix a settled item's identifier is minted under, without the trailing colon.
pub const DEFAULT_URN_PREFIX: &str = "urn:diverge:research";

/// The repository a document is filed under when the caller names none.
pub const DEFAULT_TARGET_REPO: &str = "research";

/// The handle recorded as the canonizer when the caller names none.
pub const DEFAULT_CANONIZER: &str = "canonizer";

/// The scope label a document carries when the caller names none.
pub const DEFAULT_SCOPE_LABEL: &str = "research";

/// The domain label a document carries when the caller names none.
pub const DEFAULT_DOMAIN_LABEL: &str = "platform";

/// The document's declared type.
pub const DEFAULT_DOCUMENT_TYPE: &str = "research";

/// The status a settled document carries.
pub const DEFAULT_STATUS_LABEL: &str = "validated";

/// The scheme of the source URL built for a hypothesis that states no evidence URL.
pub const DEFAULT_SOURCE_SCHEME: &str = "debate";

/// The metrics key that names the forum a score came from.
pub const DEFAULT_FORUM_METRIC_KEY: &str = "forum_score";

/// The community a hypothesis that names none belongs to.
pub const DEFAULT_COMMUNITY: &str = "general-research";

/// The title an untitled hypothesis with no content is given.
pub const DEFAULT_UNTITLED_TITLE: &str = "Untitled Hypothesis";

/// The vocabulary and defaults one installation supplies.
///
/// Every field is written into the document, so a value that is empty or is not shaped like the thing
/// it names is refused by [`Profile::validate`] before anything is rendered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Profile {
    /// The identifier prefix a settled item is minted under, for example `urn:diverge:research`.
    ///
    /// The document's identifier is `<urn_prefix>:<slug>` unless the hypothesis already carries a
    /// crystallised identifier of its own.
    pub urn_prefix: String,
    /// The repository a document is filed in, which is also one segment of its target path.
    pub target_repo: String,
    /// The handle recorded as the canonizer.
    pub canonizer: String,
    /// The scope label.
    pub scope_label: String,
    /// The domain label.
    pub domain_label: String,
    /// The document's declared type.
    pub document_type: String,
    /// The status a settled document carries.
    pub status_label: String,
    /// The scheme of the source URL built for a hypothesis that states no evidence URL.
    pub source_scheme: String,
    /// The metrics key that names the forum a score came from.
    pub forum_metric_key: String,
    /// The community a hypothesis that names none belongs to.
    pub default_community: String,
    /// The title an untitled hypothesis with no content is given.
    pub untitled_title: String,
}

impl Default for Profile {
    /// Generic vocabulary, and nothing named after an estate.
    fn default() -> Self {
        Self {
            urn_prefix: DEFAULT_URN_PREFIX.to_owned(),
            target_repo: DEFAULT_TARGET_REPO.to_owned(),
            canonizer: DEFAULT_CANONIZER.to_owned(),
            scope_label: DEFAULT_SCOPE_LABEL.to_owned(),
            domain_label: DEFAULT_DOMAIN_LABEL.to_owned(),
            document_type: DEFAULT_DOCUMENT_TYPE.to_owned(),
            status_label: DEFAULT_STATUS_LABEL.to_owned(),
            source_scheme: DEFAULT_SOURCE_SCHEME.to_owned(),
            forum_metric_key: DEFAULT_FORUM_METRIC_KEY.to_owned(),
            default_community: DEFAULT_COMMUNITY.to_owned(),
            untitled_title: DEFAULT_UNTITLED_TITLE.to_owned(),
        }
    }
}

impl Profile {
    /// The generic profile. The same value as [`Profile::default`], named for what it is.
    #[must_use]
    pub fn generic() -> Self {
        Self::default()
    }

    /// Check the profile for values the document cannot carry.
    ///
    /// Nothing here changes what a render does with a bad profile: the refusal happens once, at the
    /// start of [`crate::canonize`], rather than leaving a document with a broken path or a value no
    /// reader can parse.
    ///
    /// # Errors
    ///
    /// [`Error::InvalidProfile`], naming the field and the reason.
    pub fn validate(&self) -> Result<(), Error> {
        let fields = [
            ("urn_prefix", &self.urn_prefix),
            ("target_repo", &self.target_repo),
            ("canonizer", &self.canonizer),
            ("scope_label", &self.scope_label),
            ("domain_label", &self.domain_label),
            ("document_type", &self.document_type),
            ("status_label", &self.status_label),
            ("source_scheme", &self.source_scheme),
            ("forum_metric_key", &self.forum_metric_key),
            ("default_community", &self.default_community),
            ("untitled_title", &self.untitled_title),
        ];
        for (field, value) in fields {
            if value.is_empty() {
                return Err(Error::InvalidProfile {
                    field,
                    reason: "the field is empty, and an empty value is not a name",
                });
            }
        }
        if self.urn_prefix.ends_with(':') {
            return Err(Error::InvalidProfile {
                field: "urn_prefix",
                reason: "a prefix carries no trailing colon; the document adds the separator",
            });
        }
        if self.urn_prefix.chars().any(char::is_whitespace) {
            return Err(Error::InvalidProfile {
                field: "urn_prefix",
                reason: "an identifier prefix carries no whitespace",
            });
        }
        if self.target_repo.contains(['/', '\\'])
            || self.target_repo == "."
            || self.target_repo == ".."
        {
            return Err(Error::InvalidProfile {
                field: "target_repo",
                reason: "a repository is one path segment under sources/",
            });
        }
        if self.target_repo.chars().any(char::is_whitespace) {
            return Err(Error::InvalidProfile {
                field: "target_repo",
                reason: "a repository name carries no whitespace",
            });
        }
        let mut scheme = self.source_scheme.chars();
        let scheme_ok = scheme
            .next()
            .is_some_and(|first| first.is_ascii_alphabetic())
            && scheme.all(|rest| rest.is_ascii_alphanumeric() || matches!(rest, '+' | '-' | '.'));
        if !scheme_ok {
            return Err(Error::InvalidProfile {
                field: "source_scheme",
                reason: "a scheme starts with a letter and continues with letters, digits, +, - or .",
            });
        }
        if !is_key(&self.forum_metric_key) {
            return Err(Error::InvalidProfile {
                field: "forum_metric_key",
                reason: "a metrics key is A-Za-z0-9, `_`, `-` and `.` with no spaces",
            });
        }
        Ok(())
    }
}

/// Whether a string is a frontmatter key name.
fn is_key(key: &str) -> bool {
    !key.is_empty()
        && key
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-' | b'.'))
}
