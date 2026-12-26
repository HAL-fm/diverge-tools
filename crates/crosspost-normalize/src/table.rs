//! The capability table: what each target accepts, requires, and how it fails.

use std::collections::BTreeSet;

use post_model::{Post, Submission};

use crate::plan::{Dispatch, Payload, Refusal, TargetPlan};
use crate::{Error, Normalizer, char_count, post_of};

/// One optional part of a post that a target can insist on.
///
/// These are the parts a target can be without: a body is required for a post to exist at all, so
/// requiring one is not something a table can express or needs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Requirement {
    /// The post carries a title.
    Title,
    /// The post names its author.
    Author,
    /// The post carries at least one tag.
    Tags,
    /// The post carries at least one attachment.
    Attachments,
    /// The post replies to another post.
    InReplyTo,
}

impl Requirement {
    /// Every requirement, in the order the contract lists them.
    pub const ALL: [Self; 5] = [
        Self::Title,
        Self::Author,
        Self::Tags,
        Self::Attachments,
        Self::InReplyTo,
    ];

    /// The wire spelling, which is also the field name a refusal reports.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Title => "title",
            Self::Author => "author",
            Self::Tags => "tags",
            Self::Attachments => "attachments",
            Self::InReplyTo => "in_reply_to",
        }
    }

    /// Whether a post carries this part, with a blank value counting as absent.
    #[must_use]
    pub fn satisfied(self, post: &Post) -> bool {
        match self {
            Self::Title => post
                .title
                .as_deref()
                .is_some_and(|value| !value.trim().is_empty()),
            Self::Author => post
                .author
                .as_deref()
                .is_some_and(|value| !value.trim().is_empty()),
            Self::Tags => !post.tags.is_empty(),
            Self::Attachments => !post.attachments.is_empty(),
            Self::InReplyTo => post
                .in_reply_to
                .as_deref()
                .is_some_and(|value| !value.trim().is_empty()),
        }
    }
}

impl std::fmt::Display for Requirement {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// What a target does when the body is longer than its character limit.
///
/// The default under [`Capability::new`] is [`Overflow::Refuse`]: a target that silently dropped
/// words would be worse than one that said no, so truncation is a rule an operator declares rather
/// than a fallback the crate chooses.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Overflow {
    /// Refuse the target with `body_too_long`.
    Refuse,
    /// Fit the body into the limit by cutting it and appending the marker.
    ///
    /// The rule is stated in full in the crate docs: the head is cut at its last space, trailing
    /// whitespace is trimmed, the untrimmed head stands if that would blank the body, and the
    /// marker is appended. A body that already fits is not touched.
    Truncate {
        /// What is appended to a truncated body, so a reader can see that words are missing.
        marker: String,
    },
}

impl Overflow {
    /// Truncate over-long bodies, appending this marker.
    #[must_use]
    pub fn truncate(marker: impl Into<String>) -> Self {
        Self::Truncate {
            marker: marker.into(),
        }
    }
}

/// What one target accepts: its limit, its requirements, its destinations, and how it fails.
///
/// A capability built with [`Capability::new`] imposes nothing: no limit, no required parts, no
/// required destinations, [`Overflow::Refuse`], and writable. The builder methods add one rule at
/// a time and do not validate, because a builder that refuses in the middle of a chain is a
/// builder nobody can read. The gate is [`Table::new`], which checks every entry before a table
/// exists.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Capability {
    /// The target, as a subject identifier the naming profile classifies.
    pub target: String,
    /// The longest body the target accepts, in characters, or `None` for no limit.
    pub max_body_chars: Option<usize>,
    /// The optional parts of a post this target insists on.
    pub required: Vec<Requirement>,
    /// Destinations the post must be addressed to, as tag names.
    pub required_destinations: Vec<String>,
    /// What happens when the body is over the limit.
    pub overflow: Overflow,
    /// Whether the target must be refused outright.
    pub read_only: bool,
}

impl Capability {
    /// A capability for a target that imposes nothing.
    #[must_use]
    pub fn new(target: impl Into<String>) -> Self {
        Self {
            target: target.into(),
            max_body_chars: None,
            required: Vec::new(),
            required_destinations: Vec::new(),
            overflow: Overflow::Refuse,
            read_only: false,
        }
    }

    /// The longest body the target accepts, in characters.
    #[must_use]
    pub fn limited_to(mut self, chars: usize) -> Self {
        self.max_body_chars = Some(chars);
        self
    }

    /// Insist on one more optional part of the post.
    #[must_use]
    pub fn requiring(mut self, requirement: Requirement) -> Self {
        self.required.push(requirement);
        self
    }

    /// Insist that the post is addressed to this destination.
    #[must_use]
    pub fn requiring_destination(mut self, destination: impl Into<String>) -> Self {
        self.required_destinations.push(destination.into());
        self
    }

    /// Over-long bodies are cut and this marker appended, rather than refused.
    #[must_use]
    pub fn truncating(mut self, marker: impl Into<String>) -> Self {
        self.overflow = Overflow::truncate(marker);
        self
    }

    /// Mark the target read-only: it is refused outright, before its body is examined.
    #[must_use]
    pub fn read_only(mut self) -> Self {
        self.read_only = true;
        self
    }

    /// Check the entry on its own terms and against the deployment's vocabulary.
    ///
    /// # Errors
    ///
    /// [`Error::MissingField`] for a blank target, [`Error::InvalidIdentifier`] or
    /// [`Error::UndeclaredRole`] when the target is not a subject identifier, or
    /// [`Error::Malformed`] for a rule that cannot be satisfied: a limit of zero, a marker at
    /// least as long as the limit, a requirement or destination listed twice, or a destination
    /// that is not a lowercase slug.
    fn validate(&self, vocabulary: &Normalizer) -> Result<(), Error> {
        if self.target.trim().is_empty() {
            return Err(Error::MissingField("target"));
        }
        vocabulary.check_target(&self.target)?;
        if self.max_body_chars == Some(0) {
            return Err(Error::Malformed {
                field: "max_body_chars",
                detail: format!(
                    "target {} declares a limit of zero characters, which no post can satisfy",
                    self.target
                ),
            });
        }
        if let (Some(limit), Overflow::Truncate { marker }) = (self.max_body_chars, &self.overflow)
            && char_count(marker) >= limit
        {
            return Err(Error::Malformed {
                field: "overflow.marker",
                detail: format!(
                    "target {} declares a truncation marker of {} characters inside a limit of \
                     {limit}, so the rule could never be satisfied",
                    self.target,
                    char_count(marker)
                ),
            });
        }
        let mut requirements: BTreeSet<Requirement> = BTreeSet::new();
        for requirement in &self.required {
            if !requirements.insert(*requirement) {
                return Err(Error::Malformed {
                    field: "required",
                    detail: format!(
                        "target {} lists the requirement {requirement:?} twice; a requirement is \
                         a set, and a repeat hides which one a refusal would name",
                        self.target
                    ),
                });
            }
        }
        let mut destinations: BTreeSet<&str> = BTreeSet::new();
        for destination in &self.required_destinations {
            if !is_slug(destination) {
                return Err(Error::Malformed {
                    field: "required_destinations",
                    detail: format!(
                        "target {} requires the destination {destination:?}, which is not a \
                         lowercase slug",
                        self.target
                    ),
                });
            }
            if !destinations.insert(destination.as_str()) {
                return Err(Error::Malformed {
                    field: "required_destinations",
                    detail: format!(
                        "target {} requires the destination {destination:?} twice",
                        self.target
                    ),
                });
            }
        }
        Ok(())
    }

    /// The plan for this target: its payload, or the one reason it was refused.
    fn plan(&self, post: &Post) -> TargetPlan {
        match self.refusal(post) {
            Some(refusal) => TargetPlan::refused(self.target.clone(), refusal),
            None => TargetPlan::ready(self.target.clone(), self.payload(post)),
        }
    }

    /// The reason this target refuses the post, if it does.
    ///
    /// The order is fixed and documented in the crate docs: read-only, then `required` in the
    /// order the capability lists it, then `required_destinations`, then the body limit.
    fn refusal(&self, post: &Post) -> Option<Refusal> {
        if self.read_only {
            return Some(Refusal::ReadOnly {
                target: self.target.clone(),
            });
        }
        for requirement in &self.required {
            if !requirement.satisfied(post) {
                return Some(Refusal::MissingField {
                    target: self.target.clone(),
                    field: *requirement,
                });
            }
        }
        for destination in &self.required_destinations {
            if !post.tags.iter().any(|tag| &tag.name == destination) {
                return Some(Refusal::MissingDestination {
                    target: self.target.clone(),
                    destination: destination.clone(),
                });
            }
        }
        if let Some(limit) = self.max_body_chars {
            let chars = char_count(&post.body);
            if chars > limit && self.overflow == Overflow::Refuse {
                return Some(Refusal::BodyTooLong {
                    target: self.target.clone(),
                    chars,
                    limit,
                });
            }
        }
        None
    }

    /// The payload this target is asked to accept.
    fn payload(&self, post: &Post) -> Payload {
        let original_chars = char_count(&post.body);
        let (body, truncated) = match (self.max_body_chars, &self.overflow) {
            (Some(limit), Overflow::Truncate { marker }) if original_chars > limit => {
                (fit(&post.body, limit, marker), true)
            }
            _ => (post.body.clone(), false),
        };
        Payload {
            schema: crate::PAYLOAD_SCHEMA.to_owned(),
            target: self.target.clone(),
            subject: post.subject.clone(),
            dedupe_key: post.dedupe_key(),
            source: post.source.clone(),
            kind: post.kind,
            posted_at: post.posted_at.clone(),
            edited_at: post.edited_at.clone(),
            title: post.title.clone(),
            author: post.author.clone(),
            body_chars: char_count(&body),
            original_body_chars: original_chars,
            truncated,
            body,
            tags: post.tags.clone(),
            attachments: post.attachments.clone(),
            in_reply_to: post.in_reply_to.clone(),
        }
    }
}

/// Fit a body into a limit by the rule stated in the crate docs.
///
/// The caller guarantees `limit > 0` and `char_count(marker) < limit` (a table that cannot keep
/// that promise is refused), so the budget is at least one character and the result is never
/// empty.
fn fit(body: &str, limit: usize, marker: &str) -> String {
    let budget = limit.saturating_sub(char_count(marker));
    let head: String = body.chars().take(budget).collect();
    let cut = match head.rfind(' ') {
        Some(index) => head[..index].trim_end(),
        None => head.trim_end(),
    };
    // A head made only of spaces would blank the body; the untrimmed head stands instead, so a
    // truncated body always says something.
    let cut = if cut.is_empty() { head.as_str() } else { cut };
    let mut out = String::with_capacity(cut.len() + marker.len());
    out.push_str(cut);
    out.push_str(marker);
    out
}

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

/// A validated capability table: one entry per target, in target order.
///
/// A table is a map keyed by target, so walking it walks targets in identifier order and the order
/// the entries were supplied in cannot reach a payload. It is built by [`Table::new`] (or
/// [`Normalizer::table`]) and there is no way to add an entry afterwards, because a table that
/// changed between two plans would make the two plans incomparable.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Table {
    entries: crate::Entries,
}

impl Table {
    /// Build a table from entries, classified against a deployment's vocabulary.
    ///
    /// The entries are ordered by target before any of them is checked, so a defective table
    /// reports the same defect whatever order it was supplied in. A table is refused as a whole:
    /// it is the operator's data, it is checked once, and no payload is planned from a table that
    /// is not valid.
    ///
    /// # Errors
    ///
    /// [`Error::EmptyTable`] for a table with no entries, [`Error::DuplicateTarget`] when one
    /// target is listed twice, [`Error::MissingField`] for a blank target, or whatever an entry's
    /// own checks refuse about it: a limit of zero, a marker that cannot fit, a requirement or
    /// destination listed twice, a destination that is not a slug, or a target the profile cannot
    /// classify.
    pub fn new(mut entries: Vec<Capability>, vocabulary: &Normalizer) -> Result<Self, Error> {
        if entries.is_empty() {
            return Err(Error::EmptyTable);
        }
        entries.sort_by(|left, right| left.target.cmp(&right.target));
        for pair in entries.windows(2) {
            if pair[0].target == pair[1].target {
                return Err(Error::DuplicateTarget(pair[0].target.clone()));
            }
        }
        let mut map = crate::Entries::new();
        for capability in entries {
            capability.validate(vocabulary)?;
            map.insert(capability.target.clone(), capability);
        }
        Ok(Self { entries: map })
    }

    /// Every target the table names, in identifier order.
    pub fn targets(&self) -> impl Iterator<Item = &str> {
        self.entries.keys().map(String::as_str)
    }

    /// The capability for one target, when the table has one.
    #[must_use]
    pub fn capability(&self, target: &str) -> Option<&Capability> {
        self.entries.get(target)
    }

    /// How many targets the table names.
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether the table names no targets. A built table never does: [`Table::new`] refuses one.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Turn one submission into a plan: a payload or a coded refusal for every target.
    ///
    /// The submission's own target results are not consulted (see the crate docs); the post it
    /// carries is what every payload is built from.
    ///
    /// # Errors
    ///
    /// [`Error::InvalidPost`] when the post has no id, no subject or no body, because a payload
    /// without them would be delivered as if the post had said them.
    pub fn plan(&self, submission: &Submission) -> Result<Dispatch, Error> {
        let post = post_of(submission)?;
        let plans: Vec<TargetPlan> = self
            .entries
            .values()
            .map(|capability| capability.plan(post))
            .collect();
        Ok(Dispatch::new(plans))
    }
}
