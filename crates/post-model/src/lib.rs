//! A canonical post, and the record of where it was published.
//!
//! A post is a bounded document: one source, one platform-local id, one canonical subject
//! identifier, a body, and the optional parts a reader sees - a title, an author, tags, attachments,
//! the post it replies to, and the instants the source reported. Nothing in this crate knows which
//! platform a post came from. A source name is a platform slug, and it is classified by the naming
//! layer rather than listed here, so a deployment that is not the one this was ported from uses the
//! same crate with its own vocabulary.
//!
//! # One post, one key
//!
//! [`Post::dedupe_key`] is derived, never stored: it is `<source>:<id>`, so the same post seen from
//! two feeds is one key, and a round trip through JSON cannot change it because it is computed from
//! two fields the round trip preserves. A source may not contain a colon and an id is a token, so the
//! key splits unambiguously at its first colon.
//!
//! # The merge is an ordering, not a fold
//!
//! [`merge_posts`] answers one question: given the same posts arriving in any order, what is the one
//! order they belong in? The answer is newest first, by the instant the post was published, and the
//! rule is total because of the tie-break:
//!
//! 1. a later `posted_at` instant comes first;
//! 2. two posts at the same instant are ordered by [`Post::dedupe_key`], ascending byte order.
//!
//! Instants are compared as instants, not as text, so `2026-12-26T12:00:00+02:00` and
//! `2026-12-26T10:00:00Z` tie even though they do not look alike. The tie-break is a key derived from
//! `(source, id)`, which is unique within a merge, so no pair of posts is ever left unordered and the
//! output does not depend on the input order.
//!
//! Two posts that share a key are the same post: identical copies collapse to one, and two *different*
//! posts under one key are refused with [`Error::ConflictingPost`], because a merge that silently
//! picks one of two conflicting bodies is a merge whose output depends on which arrived last.
//!
//! # A submission's status is derived, and a stored one is checked
//!
//! [`Submission`] binds a post to the outcome at each target and the aggregate [`Status`].
//! [`aggregate_status`] is the rule, and it is total over every list of results:
//!
//! | results | status |
//! |---|---|
//! | no results at all, or none attempted | `pending` |
//! | every result succeeded, at least one | `posted` |
//! | some succeeded, some did not | `partial` |
//! | none succeeded, at least one attempted | `failed` |
//!
//! "Did not" covers both a failure and a target that was never attempted, so a target still waiting
//! keeps a submission `partial` rather than letting it read as `posted`. [`Submission::validate`]
//! recomputes the status and refuses a record whose stored status disagrees with its own results: the
//! stored value is a cache for readers, and a cache that has drifted is not evidence.
//!
//! # Names arrive as data
//!
//! [`Rules`] holds a [`naming_profile::Profile`] and the registry derived from it.
//! [`Rules::mint_subject`] builds `urn:<estate>:<source>:<kind>:<id>` under the profile's `subject`
//! prefix and asks the profile's registry to classify it, so the source segment is checked by the same
//! grammar every other identifier uses and the estate name comes from the profile rather than from a
//! constant here. An author reference is a `participant` identifier, classified the same way, and a
//! role the profile does not declare is a refusal rather than an unchecked field.
//!
//! # No ambient authority
//!
//! No clock, no environment, no socket, no filesystem: every instant is a parameter the caller
//! supplies, and every comparison is derived from those parameters. This is what lets the same tests
//! run under qemu on arm64 with no network.
//!
//! # What fails closed
//!
//! A missing or blank required field, a record written against another contract's schema tag, a
//! source or id the naming profile cannot classify, a subject that is not the identifier of its own
//! `(source, id)`, an attachment that is not a content address, a tag or attachment listed twice, a
//! reply that names itself, an edit earlier than the post, a timestamp that is not an instant, an
//! outcome that claims success without a receipt, a failure without an explanation, a target that
//! reports twice, and a submission whose status disagrees with its results.
//!
//! # Example
//!
//! ```
//! use naming_profile::Profile;
//! use post_model::{
//!     Contract, Post, PostKind, Rules, Status, Submission, TargetResult, merge_posts,
//! };
//!
//! let rules = Rules::new(Profile::default_profile(), Contract::default()).expect("rules");
//! let older = Post::new(
//!     &rules,
//!     "feed-a",
//!     "p-1",
//!     PostKind::Note,
//!     "the earlier post",
//!     "2026-01-02T03:04:05Z",
//! )
//! .expect("a post");
//! let newer = Post::new(
//!     &rules,
//!     "feed-a",
//!     "p-2",
//!     PostKind::Note,
//!     "the later post",
//!     "2026-01-02T05:00:00Z",
//! )
//! .expect("a post");
//!
//! // The key is derived from the two fields, never stored.
//! assert_eq!(older.dedupe_key(), "feed-a:p-1");
//!
//! // The merge is newest first, whatever order the posts arrive in.
//! let merged = merge_posts([newer.clone(), older.clone()]).expect("one order");
//! assert_eq!(
//!     merged.first().map(Post::dedupe_key),
//!     Some("feed-a:p-2".to_owned())
//! );
//!
//! // A target nobody attempted keeps the submission partial rather than posted.
//! let submission = Submission::new(
//!     &rules,
//!     newer,
//!     vec![
//!         TargetResult::succeeded(
//!             "urn:diverge:relay-a:channel:c-1",
//!             "receipt-1",
//!             "2026-01-02T05:00:01Z",
//!         ),
//!         TargetResult::not_attempted("urn:diverge:relay-b:channel:c-2"),
//!     ],
//! )
//! .expect("a submission");
//! assert_eq!(submission.aggregate_status(), Status::Partial);
//! ```

#![deny(missing_docs)]

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use naming_profile::{Profile, Registry, Verdict};
use serde::{Deserialize, Serialize};

mod time;

/// The role the subject identifiers carry: `urn:<estate>:<source>:<kind>:<id>`.
pub const SUBJECT_ROLE: &str = "subject";

/// The role an author reference carries.
pub const PARTICIPANT_ROLE: &str = "participant";

/// The kind segment a post's subject identifier carries.
pub const POST_KIND: &str = "post";

/// How a deployment addresses the bytes of an attachment.
///
/// An attachment is cited by a content address and nothing else. A URL is not evidence that the
/// bytes were not rewritten: it resolves to whatever is behind it the second time somebody looks.
/// The scheme and the digest algorithm are data, because a deployment is allowed to change them and
/// every citation it already made keeps its meaning.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContentAddress {
    /// The scheme, without the `://`.
    pub scheme: String,
    /// The digest algorithm.
    pub algorithm: String,
}

impl ContentAddress {
    /// A rule for a scheme and a digest algorithm.
    ///
    /// # Errors
    ///
    /// [`Error::MissingField`] for an empty part, [`Error::SchemaViolation`] for one that is not a
    /// lowercase slug.
    pub fn new(scheme: impl Into<String>, algorithm: impl Into<String>) -> Result<Self, Error> {
        let address = Self {
            scheme: scheme.into(),
            algorithm: algorithm.into(),
        };
        address.validate()?;
        Ok(address)
    }

    /// The prefix a reference must carry: `<scheme>://<algorithm>/`.
    #[must_use]
    pub fn prefix(&self) -> String {
        let scheme = &self.scheme;
        let algorithm = &self.algorithm;
        format!("{scheme}://{algorithm}/")
    }

    /// Whether a reference is a content address under this rule: the prefix, then 64 lowercase hex.
    #[must_use]
    pub fn accepts(&self, reference: &str) -> bool {
        reference
            .strip_prefix(&self.prefix())
            .is_some_and(|digest| {
                digest.len() == 64
                    && digest
                        .bytes()
                        .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
            })
    }

    fn validate(&self) -> Result<(), Error> {
        for (name, value) in [
            ("attachment.scheme", self.scheme.as_str()),
            ("attachment.algorithm", self.algorithm.as_str()),
        ] {
            if value.trim().is_empty() {
                return Err(Error::MissingField(name));
            }
            if !is_slug(value) {
                return Err(Error::SchemaViolation(format!(
                    "{name} {value:?} is not a lowercase slug"
                )));
            }
        }
        Ok(())
    }
}

/// One deployment's contract: the schema tags its records carry, and how attachments are addressed.
///
/// The tags are data for the same reason the identifiers are. [`Contract::default`] names this
/// crate, not the deployment it runs in, so a deployment that reuses the crate without renaming
/// anything still records under its own contract string.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Contract {
    /// The schema tag a post carries.
    pub post_schema: String,
    /// The schema tag a submission carries.
    pub submission_schema: String,
    /// How attachment bytes are addressed.
    pub attachment: ContentAddress,
}

impl Default for Contract {
    fn default() -> Self {
        Self {
            post_schema: "post-model.post/v0".to_owned(),
            submission_schema: "post-model.submission/v0".to_owned(),
            attachment: ContentAddress {
                scheme: "artifact".to_owned(),
                algorithm: "sha256".to_owned(),
            },
        }
    }
}

impl Contract {
    /// A contract for two schema tags and an attachment rule.
    ///
    /// # Errors
    ///
    /// [`Error::MissingField`] for an empty tag, [`Error::SchemaViolation`] for a tag that is not
    /// `<name>/v<digits>`, or for an attachment rule that does not validate.
    pub fn new(
        post_schema: impl Into<String>,
        submission_schema: impl Into<String>,
        attachment: ContentAddress,
    ) -> Result<Self, Error> {
        let contract = Self {
            post_schema: post_schema.into(),
            submission_schema: submission_schema.into(),
            attachment,
        };
        contract.validate()?;
        Ok(contract)
    }

    /// Check the contract a deployment configured.
    ///
    /// # Errors
    ///
    /// As [`Contract::new`]. A `Contract` built by hand has public fields, so this is the gate that
    /// keeps a hand-built one honest: [`Rules::new`] runs it before anything is recorded.
    pub fn validate(&self) -> Result<(), Error> {
        for (name, value) in [
            ("post_schema", self.post_schema.as_str()),
            ("submission_schema", self.submission_schema.as_str()),
        ] {
            if value.trim().is_empty() {
                return Err(Error::MissingField(name));
            }
            if !is_schema_tag(value) {
                return Err(Error::SchemaViolation(format!(
                    "{name} {value:?} is not <name>/v<digits>"
                )));
            }
        }
        self.attachment.validate()
    }
}

/// The vocabulary a record is written against, and the only authority on what an identifier is.
///
/// A `Rules` owns a [`Profile`] and the [`Registry`] derived from it, so a token is classified by the
/// naming layer rather than by a pattern written here. It is not `Clone`: a registry is a set of
/// compiled patterns, and a caller who needs a second one builds it from the same profile.
#[derive(Debug)]
pub struct Rules {
    profile: Profile,
    registry: Registry,
    contract: Contract,
}

impl Rules {
    /// Rules for a deployment: its profile and its contract.
    ///
    /// The `subject` role is required up front, because every post in this crate carries a subject
    /// identifier and a deployment that cannot classify one cannot record a post. Every other role
    /// is required lazily, when a record actually cites it, and is refused as
    /// [`Error::UndeclaredRole`] at that point.
    ///
    /// # Errors
    ///
    /// [`Error::SchemaViolation`] when the contract or the profile's patterns do not validate, or
    /// [`Error::UndeclaredRole`] when the profile does not declare [`SUBJECT_ROLE`].
    pub fn new(profile: Profile, contract: Contract) -> Result<Self, Error> {
        contract.validate()?;
        let registry = profile.to_role_registry().map_err(|error| {
            Error::SchemaViolation(format!(
                "the naming profile's patterns do not compile: {error}"
            ))
        })?;
        let rules = Self {
            profile,
            registry,
            contract,
        };
        rules.prefix(SUBJECT_ROLE)?;
        Ok(rules)
    }

    /// The profile these rules classify with.
    #[must_use]
    pub fn profile(&self) -> &Profile {
        &self.profile
    }

    /// The contract these rules record under.
    #[must_use]
    pub fn contract(&self) -> &Contract {
        &self.contract
    }

    /// The prefix a role's identifiers carry.
    ///
    /// # Errors
    ///
    /// [`Error::UndeclaredRole`] when the profile does not map the role to a prefix: an unclassified
    /// reference is refused rather than accepted unchecked.
    pub fn prefix(&self, role: &str) -> Result<&str, Error> {
        self.profile
            .prefix_for(role)
            .ok_or_else(|| Error::UndeclaredRole(role.to_owned()))
    }

    /// Build the canonical subject identifier for a source, a kind and an id.
    ///
    /// This is where a source name is classified: the token is
    /// `<subject prefix><source>:<kind>:<id>`, and the profile's own registry decides whether the
    /// source is a platform the deployment accepts. Nothing here lists a platform.
    ///
    /// # Errors
    ///
    /// [`Error::UndeclaredRole`] when the profile does not declare [`SUBJECT_ROLE`], or
    /// [`Error::InvalidIdentifier`] when a part is empty or the profile refuses the token.
    pub fn mint_subject(&self, source: &str, kind: &str, id: &str) -> Result<String, Error> {
        let prefix = self.prefix(SUBJECT_ROLE)?;
        let token = format!("{prefix}{source}:{kind}:{id}");
        if source.is_empty() || kind.is_empty() || id.is_empty() {
            return Err(Error::InvalidIdentifier {
                role: SUBJECT_ROLE.to_owned(),
                token,
                detail:
                    "a subject identifier has a source, a kind and an id, and none may be empty"
                        .to_owned(),
            });
        }
        self.check(SUBJECT_ROLE, &token)?;
        Ok(token)
    }

    /// Check that a token is an identifier of a role, classified by the profile.
    ///
    /// # Errors
    ///
    /// [`Error::UndeclaredRole`] when the profile does not declare the role, or
    /// [`Error::InvalidIdentifier`] naming the naming layer's own code when it refuses the token.
    pub fn check(&self, role: &str, token: &str) -> Result<(), Error> {
        self.prefix(role)?;
        if token.is_empty() || token.trim() != token {
            return Err(Error::InvalidIdentifier {
                role: role.to_owned(),
                token: token.to_owned(),
                detail: "an identifier is a non-empty token with no surrounding whitespace"
                    .to_owned(),
            });
        }
        match self.registry.classify(token) {
            Verdict::Ok {
                role: Some(carried),
                ..
            } if carried == role => Ok(()),
            Verdict::Ok { role: carried, .. } => Err(Error::InvalidIdentifier {
                role: role.to_owned(),
                token: token.to_owned(),
                detail: format!(
                    "it carries role {:?}, not {role:?}",
                    carried.unwrap_or_else(|| "unknown".to_owned())
                ),
            }),
            Verdict::Info { code, detail } | Verdict::Denied { code, detail } => {
                Err(Error::InvalidIdentifier {
                    role: role.to_owned(),
                    token: token.to_owned(),
                    detail: format!("{code}: {detail}"),
                })
            }
        }
    }

    /// Check an attachment reference against the contract's address rule.
    ///
    /// # Errors
    ///
    /// [`Error::InvalidContentAddress`] when it is not a content address under the configured rule.
    pub fn attachment(&self, reference: &str) -> Result<(), Error> {
        let rule = &self.contract.attachment;
        if rule.accepts(reference) {
            Ok(())
        } else {
            Err(Error::InvalidContentAddress(format!(
                "{reference:?} is not a content address under {}<64 hex>; hold the bytes and cite \
                 the digest rather than a name that can be rewritten",
                rule.prefix()
            )))
        }
    }
}

/// Which kind of post this is.
///
/// The kinds are descriptions rather than permissions: an announcement is addressed to whoever reads
/// the source, and a note is a remark that happens to be public. A reply is a note that names its
/// parent through [`Post::in_reply_to`], because "is a reply" is a relationship and a kind cannot
/// hold a reference.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PostKind {
    /// Addressed to the source's readers.
    Announcement,
    /// A remark published without an addressee.
    Note,
}

impl PostKind {
    /// Every kind, in the order the contract lists them.
    pub const ALL: [Self; 2] = [Self::Announcement, Self::Note];

    /// The wire spelling.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Announcement => "announcement",
            Self::Note => "note",
        }
    }

    /// Read the wire spelling, refusing anything outside the contract's enum.
    ///
    /// # Errors
    ///
    /// [`Error::UnknownKind`].
    pub fn parse(text: &str) -> Result<Self, Error> {
        Self::ALL
            .into_iter()
            .find(|kind| kind.as_str() == text)
            .ok_or_else(|| Error::UnknownKind(text.to_owned()))
    }
}

impl fmt::Display for PostKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// One tag on a post: a name, and optionally the vocabulary it belongs to.
///
/// The vocabulary is a second slug rather than a second field on the post, because two deployments
/// may use the same word for different vocabularies and a reader has to be able to tell them apart.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct Tag {
    /// The tag itself, as a lowercase slug with no leading `#`.
    pub name: String,
    /// The vocabulary the tag belongs to, when it belongs to one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vocabulary: Option<String>,
}

impl Tag {
    /// A tag in no particular vocabulary.
    #[must_use]
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            vocabulary: None,
        }
    }

    /// The same tag, in a vocabulary.
    #[must_use]
    pub fn in_vocabulary(mut self, vocabulary: impl Into<String>) -> Self {
        self.vocabulary = Some(vocabulary.into());
        self
    }

    /// Check the tag's shape.
    ///
    /// # Errors
    ///
    /// [`Error::MissingField`] for an empty name or vocabulary, [`Error::SchemaViolation`] for one
    /// that is not a lowercase slug.
    pub fn validate(&self) -> Result<(), Error> {
        if self.name.trim().is_empty() {
            return Err(Error::MissingField("tags.name"));
        }
        if !is_slug(&self.name) {
            return Err(Error::SchemaViolation(format!(
                "tags.name {:?} is not a lowercase slug; a tag is a word, not a sentence",
                self.name
            )));
        }
        if let Some(vocabulary) = &self.vocabulary {
            if vocabulary.trim().is_empty() {
                return Err(Error::MissingField("tags.vocabulary"));
            }
            if !is_slug(vocabulary) {
                return Err(Error::SchemaViolation(format!(
                    "tags.vocabulary {vocabulary:?} is not a lowercase slug"
                )));
            }
        }
        Ok(())
    }
}

/// One attachment on a post: the bytes, cited by content address, and what a reader needs to decide
/// whether to fetch them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Attachment {
    /// A content address under the contract's rule.
    pub reference: String,
    /// The media type, as `type/subtype`.
    pub media_type: String,
    /// What the attachment shows, for a reader who cannot fetch it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// The size of the bytes, when the source reported it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bytes: Option<u64>,
}

impl Attachment {
    /// An attachment of a media type, addressed by content.
    #[must_use]
    pub fn new(reference: impl Into<String>, media_type: impl Into<String>) -> Self {
        Self {
            reference: reference.into(),
            media_type: media_type.into(),
            description: None,
            bytes: None,
        }
    }

    /// Describe what the attachment shows.
    #[must_use]
    pub fn with_description(mut self, description: impl Into<String>) -> Self {
        self.description = Some(description.into());
        self
    }

    /// Record how many bytes the attachment is.
    #[must_use]
    pub fn with_size(mut self, bytes: u64) -> Self {
        self.bytes = Some(bytes);
        self
    }

    /// Check the reference and the media type.
    ///
    /// # Errors
    ///
    /// [`Error::MissingField`] for an empty field, [`Error::InvalidContentAddress`] for a reference
    /// that is not a content address under this deployment's rule, or [`Error::SchemaViolation`] for
    /// a media type that is not `type/subtype`.
    pub fn validate(&self, rules: &Rules) -> Result<(), Error> {
        if self.reference.trim().is_empty() {
            return Err(Error::MissingField("attachments.reference"));
        }
        rules.attachment(&self.reference)?;
        if self.media_type.trim().is_empty() {
            return Err(Error::MissingField("attachments.media_type"));
        }
        if !is_media_type(&self.media_type) {
            return Err(Error::SchemaViolation(format!(
                "attachments.media_type {:?} is not type/subtype in lowercase",
                self.media_type
            )));
        }
        if let Some(description) = &self.description
            && description.trim().is_empty()
        {
            return Err(Error::MissingField("attachments.description"));
        }
        Ok(())
    }
}

/// A canonical post: one source, one platform-local id, one subject identifier.
///
/// # Building
///
/// [`Post::new`] builds the subject identifier through [`Rules::mint_subject`] and validates what it
/// built; [`Post::with_id`] adopts a subject minted elsewhere and checks it. The `with_*` methods add
/// fields and do not re-validate, because a builder that refuses in the middle of a chain is a
/// builder nobody can read. The gate is [`Post::validate`], which [`Submission::new`] runs before a
/// post is bound to any outcome.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Post {
    /// The contract tag this record was written against.
    pub schema: String,
    /// The platform-local id, as a token the source issued.
    pub id: String,
    /// The source the post came from, as a platform slug the naming profile classifies.
    pub source: String,
    /// The canonical subject identifier, minted through the naming profile.
    pub subject: String,
    /// Which kind of post this is.
    pub kind: PostKind,
    /// The post itself.
    pub body: String,
    /// A title, when the source gives one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// Who wrote it, as a participant identifier.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub author: Option<String>,
    /// Tags, in no particular order: a post's tags are a set.
    #[serde(default)]
    pub tags: Vec<Tag>,
    /// Attachments, cited by content address.
    #[serde(default)]
    pub attachments: Vec<Attachment>,
    /// The dedupe key of the post this one replies to, when it replies to one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub in_reply_to: Option<String>,
    /// When the source published it, as RFC 3339.
    pub posted_at: String,
    /// When the source last edited it, as RFC 3339.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub edited_at: Option<String>,
}

impl Post {
    /// A post whose subject identifier is minted through the naming profile.
    ///
    /// # Errors
    ///
    /// [`Error::MissingField`] for a blank body, whatever [`Rules::mint_subject`] refuses about the
    /// source or the id, or [`Error::InvalidTimestamp`] for a `posted_at` that is not an instant.
    pub fn new(
        rules: &Rules,
        source: &str,
        id: &str,
        kind: PostKind,
        body: impl Into<String>,
        posted_at: impl Into<String>,
    ) -> Result<Self, Error> {
        let post = Self {
            schema: rules.contract().post_schema.clone(),
            id: id.to_owned(),
            source: source.to_owned(),
            subject: rules.mint_subject(source, POST_KIND, id)?,
            kind,
            body: body.into(),
            title: None,
            author: None,
            tags: Vec::new(),
            attachments: Vec::new(),
            in_reply_to: None,
            posted_at: posted_at.into(),
            edited_at: None,
        };
        post.validate(rules)?;
        Ok(post)
    }

    /// A post whose subject identifier already exists.
    ///
    /// # Errors
    ///
    /// [`Error::MissingField`] for a blank body or id, [`Error::SchemaViolation`] when the subject is
    /// not the identifier of `(source, id)` under this deployment's profile, or
    /// [`Error::InvalidTimestamp`] for a `posted_at` that is not an instant.
    pub fn with_id(
        rules: &Rules,
        source: &str,
        id: &str,
        subject: impl Into<String>,
        kind: PostKind,
        body: impl Into<String>,
        posted_at: impl Into<String>,
    ) -> Result<Self, Error> {
        let post = Self {
            schema: rules.contract().post_schema.clone(),
            id: id.to_owned(),
            source: source.to_owned(),
            subject: subject.into(),
            kind,
            body: body.into(),
            title: None,
            author: None,
            tags: Vec::new(),
            attachments: Vec::new(),
            in_reply_to: None,
            posted_at: posted_at.into(),
            edited_at: None,
        };
        post.validate(rules)?;
        Ok(post)
    }

    /// Set the title.
    #[must_use]
    pub fn with_title(mut self, title: impl Into<String>) -> Self {
        self.title = Some(title.into());
        self
    }

    /// Record who wrote the post, as a participant identifier.
    #[must_use]
    pub fn with_author(mut self, author: impl Into<String>) -> Self {
        self.author = Some(author.into());
        self
    }

    /// Add a tag.
    #[must_use]
    pub fn with_tag(mut self, tag: Tag) -> Self {
        self.tags.push(tag);
        self
    }

    /// Add an attachment.
    #[must_use]
    pub fn with_attachment(mut self, attachment: Attachment) -> Self {
        self.attachments.push(attachment);
        self
    }

    /// Record the post this one replies to, by its dedupe key.
    #[must_use]
    pub fn in_reply_to(mut self, key: impl Into<String>) -> Self {
        self.in_reply_to = Some(key.into());
        self
    }

    /// Record when the source last edited the post.
    #[must_use]
    pub fn edited_at(mut self, at: impl Into<String>) -> Self {
        self.edited_at = Some(at.into());
        self
    }

    /// This post's dedupe key: `<source>:<id>`.
    ///
    /// Derived rather than stored, so it is the same before and after a serialisation round trip and
    /// the same for two copies of one post. A source is a slug and so cannot contain a colon, which
    /// is what makes the key unambiguous.
    #[must_use]
    pub fn dedupe_key(&self) -> String {
        dedupe_key(&self.source, &self.id)
    }

    /// Check the whole record.
    ///
    /// # Errors
    ///
    /// [`Error::MissingField`], [`Error::SchemaViolation`], [`Error::InvalidIdentifier`],
    /// [`Error::InvalidContentAddress`], [`Error::InvalidTimestamp`] or [`Error::UndeclaredRole`].
    pub fn validate(&self, rules: &Rules) -> Result<(), Error> {
        if self.schema.trim().is_empty() {
            return Err(Error::MissingField("schema"));
        }
        if self.schema != rules.contract().post_schema {
            return Err(Error::SchemaViolation(format!(
                "the record was written against {:?}, and this deployment records {:?}",
                self.schema,
                rules.contract().post_schema
            )));
        }
        if self.id.trim().is_empty() {
            return Err(Error::MissingField("id"));
        }
        if self.source.trim().is_empty() {
            return Err(Error::MissingField("source"));
        }
        // The subject is not trusted: it is recomputed from (source, id) through the naming profile,
        // which both classifies the source and refuses a subject that names another post.
        let expected = rules.mint_subject(&self.source, POST_KIND, &self.id)?;
        if self.subject != expected {
            return Err(Error::SchemaViolation(format!(
                "subject {:?} is not the canonical identifier of {}:{}, which is {expected:?}",
                self.subject, self.source, self.id
            )));
        }
        if self.body.trim().is_empty() {
            return Err(Error::MissingField("body"));
        }
        if let Some(title) = &self.title {
            require("title", title)?;
        }
        if let Some(author) = &self.author {
            rules.check(PARTICIPANT_ROLE, author)?;
        }
        let mut tag_seen: BTreeSet<(&str, &str)> = BTreeSet::new();
        for tag in &self.tags {
            tag.validate()?;
            if !tag_seen.insert((tag.vocabulary.as_deref().unwrap_or(""), &tag.name)) {
                return Err(Error::SchemaViolation(format!(
                    "tags lists {:?} more than once; a post's tags are a set",
                    tag.name
                )));
            }
        }
        let mut reference_seen: BTreeSet<&str> = BTreeSet::new();
        for attachment in &self.attachments {
            attachment.validate(rules)?;
            if !reference_seen.insert(attachment.reference.as_str()) {
                return Err(Error::SchemaViolation(format!(
                    "attachments lists {:?} more than once",
                    attachment.reference
                )));
            }
        }
        let posted = time::parse("posted_at", &self.posted_at)?;
        if let Some(edited) = &self.edited_at {
            require("edited_at", edited)?;
            if time::parse("edited_at", edited)? < posted {
                return Err(Error::SchemaViolation(format!(
                    "edited_at {edited:?} is earlier than posted_at {:?}; an edit follows the post",
                    self.posted_at
                )));
            }
        }
        if let Some(parent) = &self.in_reply_to {
            require("in_reply_to", parent)?;
            if !is_dedupe_key(parent) {
                return Err(Error::SchemaViolation(format!(
                    "in_reply_to {parent:?} is not a dedupe key of the form <source>:<id>"
                )));
            }
            if parent == &self.dedupe_key() {
                return Err(Error::SchemaViolation(
                    "a post cannot reply to itself".to_owned(),
                ));
            }
        }
        Ok(())
    }
}

/// The dedupe key of a `(source, id)` pair: `<source>:<id>`.
///
/// A source is a platform slug, so it cannot contain a colon; an id is a token. The key therefore
/// splits at its first colon and nowhere else.
#[must_use]
pub fn dedupe_key(source: &str, id: &str) -> String {
    format!("{source}:{id}")
}

/// Merge posts into one order: newest first, with a documented tie-break.
///
/// The output depends on the set of posts and not on the order they arrive in:
///
/// 1. duplicates are collapsed by [`Post::dedupe_key`], and two *different* posts under one key are
///    refused as [`Error::ConflictingPost`] rather than resolved by arrival order; the refusal names
///    the smallest conflicting key, so it does not depend on arrival order either;
/// 2. a later `posted_at` instant comes first;
/// 3. two posts at the same instant are ordered by dedupe key, ascending.
///
/// Instants are compared as instants, so equal moments written with different offsets tie, and the
/// key is unique within the merge, so the remaining order is total.
///
/// # Errors
///
/// [`Error::ConflictingPost`] for one key carrying two different posts, or
/// [`Error::InvalidTimestamp`] for a `posted_at` that is not an instant.
pub fn merge_posts(posts: impl IntoIterator<Item = Post>) -> Result<Vec<Post>, Error> {
    let mut by_key: BTreeMap<String, Post> = BTreeMap::new();
    let mut conflicts: BTreeSet<String> = BTreeSet::new();
    for post in posts {
        let key = post.dedupe_key();
        match by_key.get(&key) {
            Some(existing) if existing == &post => {}
            // The first copy stands in the map so the scan can finish; which key is refused is
            // decided below from the smallest one, so even the refusal does not depend on arrival
            // order.
            Some(_) => {
                conflicts.insert(key);
            }
            None => {
                by_key.insert(key, post);
            }
        }
    }
    if let Some(key) = conflicts.into_iter().next() {
        return Err(Error::ConflictingPost(key));
    }
    let mut ordered: Vec<(time::Stamp, String, Post)> = Vec::with_capacity(by_key.len());
    for (key, post) in by_key {
        let stamp = time::parse("posted_at", &post.posted_at)?;
        ordered.push((stamp, key, post));
    }
    ordered.sort_by(|left, right| right.0.cmp(&left.0).then_with(|| left.1.cmp(&right.1)));
    Ok(ordered.into_iter().map(|(_, _, post)| post).collect())
}

/// The outcome of posting one post to one target.
///
/// A target is a subject identifier - a channel, a timeline, a mailbox - classified by the naming
/// profile like every other identifier here. An outcome is one of three states, and each state has
/// its own required evidence: a success carries the target's receipt and the instant of the attempt,
/// a failure carries the explanation and the instant, and a target nobody attempted carries neither.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TargetResult {
    /// The target, as a subject identifier.
    pub target: String,
    /// What happened.
    pub state: TargetState,
    /// The target's own identifier for the published copy, when it accepted one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub receipt: Option<String>,
    /// Why, when something needs explaining.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    /// When the attempt happened, as RFC 3339.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attempted_at: Option<String>,
}

impl TargetResult {
    /// A target nobody attempted yet.
    #[must_use]
    pub fn not_attempted(target: impl Into<String>) -> Self {
        Self {
            target: target.into(),
            state: TargetState::NotAttempted,
            receipt: None,
            detail: None,
            attempted_at: None,
        }
    }

    /// A target that accepted the post.
    #[must_use]
    pub fn succeeded(
        target: impl Into<String>,
        receipt: impl Into<String>,
        attempted_at: impl Into<String>,
    ) -> Self {
        Self {
            target: target.into(),
            state: TargetState::Succeeded,
            receipt: Some(receipt.into()),
            detail: None,
            attempted_at: Some(attempted_at.into()),
        }
    }

    /// A target that refused the post, or could not be reached.
    #[must_use]
    pub fn failed(
        target: impl Into<String>,
        detail: impl Into<String>,
        attempted_at: impl Into<String>,
    ) -> Self {
        Self {
            target: target.into(),
            state: TargetState::Failed,
            receipt: None,
            detail: Some(detail.into()),
            attempted_at: Some(attempted_at.into()),
        }
    }

    /// Attach or replace the explanation.
    #[must_use]
    pub fn with_detail(mut self, detail: impl Into<String>) -> Self {
        self.detail = Some(detail.into());
        self
    }

    /// Whether anybody tried to post to this target.
    #[must_use]
    pub fn is_attempted(&self) -> bool {
        self.state.is_attempted()
    }

    /// Whether this target accepted the post.
    #[must_use]
    pub fn is_success(&self) -> bool {
        self.state == TargetState::Succeeded
    }

    /// Check the outcome on its own terms and against the deployment's naming profile.
    ///
    /// # Errors
    ///
    /// [`Error::MissingField`] for an empty field or for evidence a state requires, or
    /// [`Error::InvalidIdentifier`] when the target is not a subject identifier, or
    /// [`Error::InvalidTimestamp`] for an `attempted_at` that is not an instant.
    pub fn validate(&self, rules: &Rules) -> Result<(), Error> {
        if self.target.trim().is_empty() {
            return Err(Error::MissingField("targets.target"));
        }
        rules.check(SUBJECT_ROLE, &self.target)?;
        if let Some(detail) = &self.detail
            && detail.trim().is_empty()
        {
            return Err(Error::MissingField("targets.detail"));
        }
        if let Some(receipt) = &self.receipt
            && receipt.trim().is_empty()
        {
            return Err(Error::MissingField("targets.receipt"));
        }
        match self.state {
            TargetState::NotAttempted => {
                if self.receipt.is_some() {
                    return Err(Error::SchemaViolation(format!(
                        "target {:?} was not attempted but carries a receipt",
                        self.target
                    )));
                }
                if self.attempted_at.is_some() {
                    return Err(Error::SchemaViolation(format!(
                        "target {:?} was not attempted but carries an attempt instant",
                        self.target
                    )));
                }
            }
            TargetState::Succeeded => {
                if self.receipt.is_none() {
                    return Err(Error::MissingField("targets.receipt"));
                }
                if self.attempted_at.is_none() {
                    return Err(Error::MissingField("targets.attempted_at"));
                }
            }
            TargetState::Failed => {
                if self.receipt.is_some() {
                    return Err(Error::SchemaViolation(format!(
                        "target {:?} failed but carries a receipt; a receipt is what a target \
                         returns when it accepts the post",
                        self.target
                    )));
                }
                if self.attempted_at.is_none() {
                    return Err(Error::MissingField("targets.attempted_at"));
                }
                if self.detail.is_none() {
                    return Err(Error::MissingField("targets.detail"));
                }
            }
        }
        if let Some(at) = &self.attempted_at {
            time::check("targets.attempted_at", at)?;
        }
        Ok(())
    }
}

/// What happened at one target.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TargetState {
    /// Nobody tried yet.
    NotAttempted,
    /// The target accepted the post.
    Succeeded,
    /// The target refused the post, or could not be reached.
    Failed,
}

impl TargetState {
    /// Every state, in the order the contract lists them.
    pub const ALL: [Self; 3] = [Self::NotAttempted, Self::Succeeded, Self::Failed];

    /// The wire spelling.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::NotAttempted => "not_attempted",
            Self::Succeeded => "succeeded",
            Self::Failed => "failed",
        }
    }

    /// Whether anybody tried to post to a target in this state.
    #[must_use]
    pub const fn is_attempted(self) -> bool {
        matches!(self, Self::Succeeded | Self::Failed)
    }

    /// Read the wire spelling, refusing anything outside the contract's enum.
    ///
    /// # Errors
    ///
    /// [`Error::UnknownState`].
    pub fn parse(text: &str) -> Result<Self, Error> {
        Self::ALL
            .into_iter()
            .find(|state| state.as_str() == text)
            .ok_or_else(|| Error::UnknownState(text.to_owned()))
    }
}

impl fmt::Display for TargetState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// The aggregate status of a submission.
///
/// The four states are the only answers [`aggregate_status`] gives, and the spelling of each is the
/// stable wire value: `pending`, `partial`, `posted`, `failed`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    /// Nobody has attempted a target yet.
    Pending,
    /// Some targets accepted the post and some did not.
    Partial,
    /// Every target accepted the post.
    Posted,
    /// At least one target was attempted and none accepted the post.
    Failed,
}

impl Status {
    /// Every status, in the order the contract lists them.
    pub const ALL: [Self; 4] = [Self::Pending, Self::Partial, Self::Posted, Self::Failed];

    /// The wire spelling.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Partial => "partial",
            Self::Posted => "posted",
            Self::Failed => "failed",
        }
    }

    /// Read the wire spelling, refusing anything outside the contract's enum.
    ///
    /// # Errors
    ///
    /// [`Error::UnknownStatus`].
    pub fn parse(text: &str) -> Result<Self, Error> {
        Self::ALL
            .into_iter()
            .find(|status| status.as_str() == text)
            .ok_or_else(|| Error::UnknownStatus(text.to_owned()))
    }
}

impl fmt::Display for Status {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// The aggregate status of a set of target outcomes.
///
/// The rules are total over every list, including an empty one:
///
/// 1. no results at all, or no result attempted: `pending` - nothing has happened yet;
/// 2. every result succeeded, and there is at least one: `posted`;
/// 3. at least one succeeded and at least one did not: `partial`;
/// 4. none succeeded and at least one was attempted: `failed`.
///
/// A result that is still `not_attempted` counts as "did not succeed", so a target that is waiting
/// keeps a submission `partial` or `failed` rather than letting it read as `posted`.
#[must_use]
pub fn aggregate_status(results: &[TargetResult]) -> Status {
    let mut succeeded = 0_usize;
    let mut attempted = 0_usize;
    for result in results {
        if result.state.is_attempted() {
            attempted += 1;
        }
        if result.state == TargetState::Succeeded {
            succeeded += 1;
        }
    }
    if attempted == 0 {
        Status::Pending
    } else if succeeded == results.len() {
        Status::Posted
    } else if succeeded == 0 {
        Status::Failed
    } else {
        Status::Partial
    }
}

/// A post bound to the outcomes at its targets, and the status those outcomes add up to.
///
/// [`Submission::new`] computes the status; [`Submission::validate`] recomputes it and refuses a
/// record whose stored status disagrees with its own results. The field is there for a reader who
/// should not have to fold the results themselves, not for a writer to decide.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Submission {
    /// The contract tag this record was written against.
    pub schema: String,
    /// The post that was, or is being, published.
    pub post: Post,
    /// One outcome per target.
    #[serde(default)]
    pub targets: Vec<TargetResult>,
    /// What the outcomes add up to.
    pub status: Status,
    /// When the submission was assembled, as RFC 3339.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub submitted_at: Option<String>,
}

impl Submission {
    /// Bind a post to its target outcomes, computing the status from them.
    ///
    /// # Errors
    ///
    /// Whatever [`Post::validate`] refuses, [`Error::DuplicateTarget`] when one target reports twice,
    /// or whatever [`TargetResult::validate`] refuses about an outcome.
    pub fn new(rules: &Rules, post: Post, targets: Vec<TargetResult>) -> Result<Self, Error> {
        let submission = Self {
            schema: rules.contract().submission_schema.clone(),
            post,
            status: aggregate_status(&targets),
            targets,
            submitted_at: None,
        };
        submission.validate(rules)?;
        Ok(submission)
    }

    /// Record when the submission was assembled.
    #[must_use]
    pub fn submitted_at(mut self, at: impl Into<String>) -> Self {
        self.submitted_at = Some(at.into());
        self
    }

    /// What this submission's own results add up to.
    #[must_use]
    pub fn aggregate_status(&self) -> Status {
        aggregate_status(&self.targets)
    }

    /// Check the record.
    ///
    /// # Errors
    ///
    /// [`Error::MissingField`], [`Error::SchemaViolation`], [`Error::DuplicateTarget`], or whatever
    /// the post and its outcomes are refused for. A stored status that disagrees with the results is
    /// a [`Error::SchemaViolation`], never a silent correction.
    pub fn validate(&self, rules: &Rules) -> Result<(), Error> {
        if self.schema.trim().is_empty() {
            return Err(Error::MissingField("schema"));
        }
        if self.schema != rules.contract().submission_schema {
            return Err(Error::SchemaViolation(format!(
                "the record was written against {:?}, and this deployment records {:?}",
                self.schema,
                rules.contract().submission_schema
            )));
        }
        self.post.validate(rules)?;
        let mut seen: BTreeSet<&str> = BTreeSet::new();
        for result in &self.targets {
            result.validate(rules)?;
            if !seen.insert(result.target.as_str()) {
                return Err(Error::DuplicateTarget(result.target.clone()));
            }
        }
        let derived = aggregate_status(&self.targets);
        if self.status != derived {
            return Err(Error::SchemaViolation(format!(
                "status is {:?}, and the target results add up to {:?}; the status is derived and a \
                 stored value that disagrees is a cache that has drifted",
                self.status.as_str(),
                derived.as_str()
            )));
        }
        if let Some(at) = &self.submitted_at {
            require("submitted_at", at)?;
            time::check("submitted_at", at)?;
        }
        Ok(())
    }
}

/// Why a record, a reference or a merge was refused.
///
/// Every variant carries a stable [`code`](Self::code): a refusal is consumed by a caller that has to
/// route it, and a code that moves between releases is a routing table that silently stops working.
/// A new refusal gets a new code; none is renamed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// A required field was absent, empty or whitespace.
    MissingField(&'static str),
    /// The record does not conform to the contract's shape.
    SchemaViolation(String),
    /// A timestamp is not RFC 3339, or names an instant that does not exist.
    InvalidTimestamp {
        /// The field that carried it.
        field: &'static str,
        /// The text that was refused.
        text: String,
        /// The first thing wrong with it.
        problem: &'static str,
    },
    /// A token is not an identifier of the role it was used as.
    InvalidIdentifier {
        /// The role the token was used as.
        role: String,
        /// The token.
        token: String,
        /// What the naming layer said, or what was wrong with the token's shape.
        detail: String,
    },
    /// A reference is not a content address under the deployment's rule.
    InvalidContentAddress(String),
    /// A role the record cites is not declared by the naming profile.
    UndeclaredRole(String),
    /// A post kind is not in the contract's enum.
    UnknownKind(String),
    /// A target state is not in the contract's enum.
    UnknownState(String),
    /// An aggregate status is not in the contract's enum.
    UnknownStatus(String),
    /// One target reports its outcome more than once.
    DuplicateTarget(String),
    /// Two different posts carry one dedupe key.
    ConflictingPost(String),
}

impl Error {
    /// A stable code for this refusal.
    ///
    /// A consumer routes on this string and a log line carries it. It does not change between
    /// releases of a minor version.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::MissingField(_) => "missing_field",
            Self::SchemaViolation(_) => "schema_violation",
            Self::InvalidTimestamp { .. } => "invalid_timestamp",
            Self::InvalidIdentifier { .. } => "invalid_identifier",
            Self::InvalidContentAddress(_) => "invalid_content_address",
            Self::UndeclaredRole(_) => "undeclared_role",
            Self::UnknownKind(_) => "unknown_kind",
            Self::UnknownState(_) => "unknown_state",
            Self::UnknownStatus(_) => "unknown_status",
            Self::DuplicateTarget(_) => "duplicate_target",
            Self::ConflictingPost(_) => "conflicting_post",
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingField(name) => write!(f, "required field {name} is missing or empty"),
            Self::SchemaViolation(detail) => {
                write!(f, "the record violates the contract: {detail}")
            }
            Self::InvalidTimestamp {
                field,
                text,
                problem,
            } => write!(f, "{field} {text:?} is not an RFC 3339 instant: {problem}"),
            Self::InvalidIdentifier {
                role,
                token,
                detail,
            } => write!(f, "{token:?} is not a {role} identifier: {detail}"),
            Self::InvalidContentAddress(detail) => f.write_str(detail),
            Self::UndeclaredRole(role) => write!(
                f,
                "the naming profile does not declare role {role:?}, so a reference carrying it \
                 cannot be classified and is refused rather than passed through unchecked"
            ),
            Self::UnknownKind(text) => {
                write!(f, "unknown post kind {text:?}; expected one of the two")
            }
            Self::UnknownState(text) => write!(
                f,
                "unknown target state {text:?}; expected not_attempted, succeeded or failed"
            ),
            Self::UnknownStatus(text) => write!(
                f,
                "unknown aggregate status {text:?}; expected pending, partial, posted or failed"
            ),
            Self::DuplicateTarget(target) => write!(
                f,
                "target {target} reports twice; one target has one outcome"
            ),
            Self::ConflictingPost(key) => write!(
                f,
                "two different posts carry the dedupe key {key:?}; one key is one post, and a merge \
                 will not choose between them"
            ),
        }
    }
}

impl std::error::Error for Error {}

/// Whether a string is a lowercase slug: `[a-z0-9][a-z0-9._-]*`, at most 63 bytes.
fn is_slug(text: &str) -> bool {
    let mut bytes = text.bytes();
    match bytes.next() {
        Some(first) if first.is_ascii_lowercase() || first.is_ascii_digit() => {}
        _ => return false,
    }
    text.len() <= 63
        && bytes.all(|byte| {
            byte.is_ascii_lowercase() || byte.is_ascii_digit() || matches!(byte, b'.' | b'_' | b'-')
        })
}

/// Whether a string is a printable ASCII token: no spaces, no control characters.
fn is_ascii_token(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|byte| (0x21..=0x7e).contains(&byte))
}

/// Whether a string is a schema tag: a dotted lowercase name, then `/v` and digits.
fn is_schema_tag(text: &str) -> bool {
    let Some((name, version)) = text.rsplit_once('/') else {
        return false;
    };
    if name.is_empty()
        || name.len() > 96
        || !name.bytes().all(|byte| {
            byte.is_ascii_lowercase() || byte.is_ascii_digit() || matches!(byte, b'.' | b'_' | b'-')
        })
    {
        return false;
    }
    let Some(digits) = version.strip_prefix('v') else {
        return false;
    };
    !digits.is_empty() && digits.len() <= 9 && digits.bytes().all(|byte| byte.is_ascii_digit())
}

/// Whether a string is a dedupe key: a source slug, a colon, and a token with no colon in it.
fn is_dedupe_key(text: &str) -> bool {
    match text.split_once(':') {
        Some((source, id)) => is_slug(source) && is_ascii_token(id) && !id.contains(':'),
        None => false,
    }
}

/// Whether a string is a media type: `type/subtype`, both lowercase.
///
/// Parameters (`; charset=...`) are refused rather than parsed: a media type in a record is the type
/// of the bytes, and a parameter is something a caller can keep beside it.
fn is_media_type(text: &str) -> bool {
    let allow = |byte: u8| {
        byte.is_ascii_lowercase()
            || byte.is_ascii_digit()
            || matches!(byte, b'.' | b'+' | b'-' | b'_')
    };
    let Some((kind, subtype)) = text.split_once('/') else {
        return false;
    };
    !kind.is_empty()
        && kind.len() <= 63
        && kind.bytes().all(allow)
        && !subtype.is_empty()
        && subtype.len() <= 127
        && subtype.bytes().all(allow)
}

/// Refuse an empty required string, naming the field.
fn require(field: &'static str, value: &str) -> Result<(), Error> {
    if value.trim().is_empty() {
        Err(Error::MissingField(field))
    } else {
        Ok(())
    }
}
