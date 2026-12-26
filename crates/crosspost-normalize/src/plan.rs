//! What a target is asked to accept, and what a caller is told when it is not.

use std::fmt;

use post_model::{Attachment, PostKind, Tag};

use crate::{DISPATCH_SCHEMA, escape};

/// One post as one target is asked to accept it.
///
/// A payload is derived from the submission's post and adds exactly two facts: which target it is
/// addressed to, and whether the body was cut to fit that target. Everything else is the post's,
/// carried without being rewritten, so a reader comparing two payloads is comparing what the
/// targets were asked to accept rather than how this crate paraphrased it.
///
/// A payload is not a receipt. Nothing was delivered when one was built, so there is no instant on
/// it: the caller attempts delivery and records its own outcome.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Payload {
    /// The tag this rendering was made under.
    pub schema: String,
    /// The target the payload is addressed to.
    pub target: String,
    /// The canonical subject identifier of the post.
    pub subject: String,
    /// The post's dedupe key, `<source>:<id>`.
    pub dedupe_key: String,
    /// The source the post came from.
    pub source: String,
    /// Which kind of post this is.
    pub kind: PostKind,
    /// When the source published the post.
    pub posted_at: String,
    /// When the source last edited it.
    pub edited_at: Option<String>,
    /// The title, when the post has one.
    pub title: Option<String>,
    /// Who wrote it, as a participant identifier.
    pub author: Option<String>,
    /// The body this target is asked to accept, cut to fit when the target truncates.
    pub body: String,
    /// The length of `body` in characters.
    pub body_chars: usize,
    /// The length of the post's body in characters, before any truncation.
    pub original_body_chars: usize,
    /// Whether the body was cut to fit this target.
    pub truncated: bool,
    /// The post's tags, in the order the post carries them.
    pub tags: Vec<Tag>,
    /// The post's attachments, cited by content address.
    pub attachments: Vec<Attachment>,
    /// The dedupe key of the post this one replies to, when it replies to one.
    pub in_reply_to: Option<String>,
}

impl Payload {
    /// Render the payload as one JSON object, in a fixed field order with a fixed escape.
    ///
    /// The rendering is the deterministic form: the same post and the same capability produce the
    /// same bytes on every run, and two payloads that differ in any field differ in their bytes.
    /// Field order is the order the struct declares them, which is why the struct has no map in
    /// it: a map would render in whatever order it liked.
    #[must_use]
    pub fn render(&self) -> String {
        let mut fields: Vec<String> = Vec::with_capacity(17);
        fields.push(format!("\"schema\":{}", quoted(&self.schema)));
        fields.push(format!("\"target\":{}", quoted(&self.target)));
        fields.push(format!("\"subject\":{}", quoted(&self.subject)));
        fields.push(format!("\"dedupe_key\":{}", quoted(&self.dedupe_key)));
        fields.push(format!("\"source\":{}", quoted(&self.source)));
        fields.push(format!("\"kind\":{}", quoted(self.kind.as_str())));
        fields.push(format!("\"posted_at\":{}", quoted(&self.posted_at)));
        fields.push(format!("\"edited_at\":{}", optional(&self.edited_at)));
        fields.push(format!("\"title\":{}", optional(&self.title)));
        fields.push(format!("\"author\":{}", optional(&self.author)));
        fields.push(format!("\"body\":{}", quoted(&self.body)));
        fields.push(format!("\"body_chars\":{}", self.body_chars));
        fields.push(format!(
            "\"original_body_chars\":{}",
            self.original_body_chars
        ));
        fields.push(format!("\"truncated\":{}", self.truncated));
        fields.push(format!(
            "\"tags\":{}",
            list(self.tags.iter().map(render_tag).collect())
        ));
        fields.push(format!(
            "\"attachments\":{}",
            list(self.attachments.iter().map(render_attachment).collect())
        ));
        fields.push(format!("\"in_reply_to\":{}", optional(&self.in_reply_to)));
        format!("{{{}}}", fields.join(","))
    }
}

/// Render a list of already-rendered values as a JSON array.
fn list(items: Vec<String>) -> String {
    let mut out = String::with_capacity(items.len() * 32 + 2);
    out.push('[');
    out.push_str(&items.join(","));
    out.push(']');
    out
}

/// Render one tag as a JSON object.
fn render_tag(tag: &Tag) -> String {
    format!(
        "{{\"name\":{},\"vocabulary\":{}}}",
        quoted(&tag.name),
        optional(&tag.vocabulary)
    )
}

/// Render one attachment as a JSON object.
fn render_attachment(attachment: &Attachment) -> String {
    format!(
        "{{\"reference\":{},\"media_type\":{},\"description\":{},\"bytes\":{}}}",
        quoted(&attachment.reference),
        quoted(&attachment.media_type),
        optional(&attachment.description),
        attachment
            .bytes
            .map_or_else(|| "null".to_owned(), |bytes| bytes.to_string())
    )
}

/// Render a string as a JSON string: quote, backslash and control characters escaped.
///
/// Everything else is carried as UTF-8, which is what a JSON reader decodes and what makes two
/// renderings of the same text byte-identical.
fn quoted(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for character in text.chars() {
        match character {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            other if (other as u32) < 0x20 => {
                out.push_str(&format!("\\u{:04x}", other as u32));
            }
            other => out.push(other),
        }
    }
    out.push('"');
    out
}

/// Render an optional string as a JSON string or `null`.
fn optional(value: &Option<String>) -> String {
    value.as_deref().map_or_else(|| "null".to_owned(), quoted)
}

/// Why one target did not receive a payload.
///
/// A refusal is data, not an error: it is reported per target, it names the target it happened at,
/// and every other target in the table still receives a payload. Each variant has a stable
/// [`code`](Self::code) a caller routes on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// The table marks this target as read-only, so it is refused before its body is examined.
    ReadOnly {
        /// The target that refused.
        target: String,
    },
    /// A part of the post the target requires is absent or blank.
    MissingField {
        /// The target that refused.
        target: String,
        /// The part it required.
        field: crate::Requirement,
    },
    /// The post does not carry a tag naming a required destination.
    MissingDestination {
        /// The target that refused.
        target: String,
        /// The destination it required.
        destination: String,
    },
    /// The body is over the limit and the target refuses over-long bodies.
    BodyTooLong {
        /// The target that refused.
        target: String,
        /// The body's length in characters.
        chars: usize,
        /// The target's limit in characters.
        limit: usize,
    },
}

impl Refusal {
    /// A stable code for this refusal.
    ///
    /// A consumer routes on this string and a log line carries it. It does not change between
    /// releases of a minor version.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::ReadOnly { .. } => "read_only",
            Self::MissingField { .. } => "missing_field",
            Self::MissingDestination { .. } => "missing_destination",
            Self::BodyTooLong { .. } => "body_too_long",
        }
    }

    /// The target this refusal happened at.
    #[must_use]
    pub fn target(&self) -> &str {
        match self {
            Self::ReadOnly { target }
            | Self::MissingField { target, .. }
            | Self::MissingDestination { target, .. }
            | Self::BodyTooLong { target, .. } => target,
        }
    }
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ReadOnly { target } => write!(
                f,
                "{target} is read-only: the table refuses it outright, so no payload is built \
                 for it"
            ),
            Self::MissingField { target, field } => write!(
                f,
                "{target} requires a post to carry {field}, and this one does not"
            ),
            Self::MissingDestination {
                target,
                destination,
            } => write!(
                f,
                "{target} requires the post to be addressed to the destination {destination:?}, \
                 and no tag names it"
            ),
            Self::BodyTooLong {
                target,
                chars,
                limit,
            } => write!(
                f,
                "{target} accepts at most {limit} characters and the body is {chars}, and the \
                 table declares no truncation rule for it"
            ),
        }
    }
}

/// What happened at one target: a payload to deliver, or the reason there is none.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// The target can be given this payload.
    ///
    /// Boxed because a payload is much larger than a refusal, and a plan is an enum of the two:
    /// without the indirection every refusal would carry room for a payload it does not have.
    Ready(Box<Payload>),
    /// The target cannot be made valid, and this is why.
    Refused(Refusal),
}

/// One target and its outcome, which is either a payload or a coded refusal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TargetPlan {
    target: String,
    outcome: Outcome,
}

impl TargetPlan {
    /// A plan carrying a payload.
    pub(crate) fn ready(target: String, payload: Payload) -> Self {
        Self {
            target,
            outcome: Outcome::Ready(Box::new(payload)),
        }
    }

    /// A plan carrying a refusal.
    pub(crate) fn refused(target: String, refusal: Refusal) -> Self {
        Self {
            target,
            outcome: Outcome::Refused(refusal),
        }
    }

    /// The target this plan is for.
    #[must_use]
    pub fn target(&self) -> &str {
        &self.target
    }

    /// What happened at this target.
    #[must_use]
    pub fn outcome(&self) -> &Outcome {
        &self.outcome
    }

    /// The payload, when the target can be given one.
    #[must_use]
    pub fn payload(&self) -> Option<&Payload> {
        match &self.outcome {
            Outcome::Ready(payload) => Some(payload.as_ref()),
            Outcome::Refused(_) => None,
        }
    }

    /// The refusal, when the target cannot be made valid.
    #[must_use]
    pub fn refusal(&self) -> Option<&Refusal> {
        match &self.outcome {
            Outcome::Ready(_) => None,
            Outcome::Refused(refusal) => Some(refusal),
        }
    }

    /// Whether this target can be given a payload.
    #[must_use]
    pub fn is_ready(&self) -> bool {
        matches!(self.outcome, Outcome::Ready(_))
    }
}

/// One submission normalised for every target in a table, in target order.
///
/// A dispatch is the whole answer: one [`TargetPlan`] per target, each of which is a payload or a
/// refusal, so a caller never has to infer a missing target from an absent one. The plans are
/// ordered by target identifier rather than by the order the table listed them, which is what
/// makes two dispatches from one table and one submission equal whatever order the table was
/// written in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Dispatch {
    plans: Vec<TargetPlan>,
}

impl Dispatch {
    /// A dispatch over plans.
    pub(crate) fn new(plans: Vec<TargetPlan>) -> Self {
        Self { plans }
    }

    /// Every plan, in target order.
    #[must_use]
    pub fn plans(&self) -> &[TargetPlan] {
        &self.plans
    }

    /// The plan for one target, when the table named it.
    #[must_use]
    pub fn plan(&self, target: &str) -> Option<&TargetPlan> {
        self.plans.iter().find(|plan| plan.target == target)
    }

    /// The payloads, in target order: everything that can be delivered.
    #[must_use]
    pub fn payloads(&self) -> Vec<&Payload> {
        self.plans.iter().filter_map(TargetPlan::payload).collect()
    }

    /// The refusals, in target order: everything that cannot, and why.
    #[must_use]
    pub fn refusals(&self) -> Vec<&Refusal> {
        self.plans.iter().filter_map(TargetPlan::refusal).collect()
    }

    /// How many targets received a payload.
    #[must_use]
    pub fn ready_count(&self) -> usize {
        self.plans.iter().filter(|plan| plan.is_ready()).count()
    }

    /// How many targets were refused.
    #[must_use]
    pub fn refused_count(&self) -> usize {
        self.plans.len() - self.ready_count()
    }

    /// How many targets were planned.
    #[must_use]
    pub fn len(&self) -> usize {
        self.plans.len()
    }

    /// Whether nothing was planned. A dispatch from a built table never is: a table with no
    /// targets is refused.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.plans.is_empty()
    }

    /// Whether every target received a payload.
    ///
    /// `true` is a statement about this dispatch and not about a delivery: a ready payload has not
    /// been sent anywhere, and a caller that reads this as "posted" will eventually be wrong.
    #[must_use]
    pub fn is_complete(&self) -> bool {
        self.plans.iter().all(TargetPlan::is_ready)
    }

    /// Render the dispatch as one line per target, in target order.
    ///
    /// The same table and the same submission render to the same bytes, so this is what a test or
    /// a log compares when it asks whether two plans are the same plan.
    #[must_use]
    pub fn render(&self) -> String {
        let mut out = String::with_capacity(DISPATCH_SCHEMA.len() + 1 + self.plans.len() * 48);
        out.push_str(DISPATCH_SCHEMA);
        out.push('\n');
        for plan in &self.plans {
            out.push_str(&escape(plan.target()));
            match &plan.outcome {
                Outcome::Ready(payload) => out.push_str(&format!(
                    " ready chars={} truncated={}",
                    payload.body_chars, payload.truncated
                )),
                Outcome::Refused(refusal) => out.push_str(&format!(
                    " refused code={} detail={}",
                    refusal.code(),
                    escape(&refusal.to_string())
                )),
            }
            out.push('\n');
        }
        out
    }
}
