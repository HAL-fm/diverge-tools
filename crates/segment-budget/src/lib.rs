//! `segment-budget` — how much work a story gets before the wall clock decides.
//!
//! Port of the estate's segmenter (`infradom/segment.py`). It does not schedule, queue or kill
//! anything: it answers one question at admission and at a checkpoint — *is the next slice worth
//! paying for, and how big is it?* The supervisor still owns the timer; it takes the number from here
//! instead of guessing.
//!
//! Four verdicts, each defined by what the caller does with it:
//!
//! * [`Verdict::Continue`] — start or resume this segment with the given budget;
//! * [`Verdict::Extend`] — grant more wall clock than the default, **before** dispatch (a run already
//!   dying cannot be reprieved);
//! * [`Verdict::Split`] — end cleanly at a checkpoint; the next segment resumes with the packet;
//! * [`Verdict::Close`] — the story cannot fit, or its attempts are spent. A close always carries a
//!   [`ReasonCode`], because a ledger can record an enum and cannot record an apology.
//!
//! Two refusals are not verdicts: a segment with no attributed payer never executes (it is an
//! [`ErrorKind::Unattributed`]), and a packet larger than the ward's context cap is refused at fetch
//! rather than truncated at the model.
//!
//! The packet is story-shaped on purpose — the story, its acceptance criteria, the remaining work, the
//! checkpoint, the ward. Not the repository.
//!
//! # Deliberate deviations from the Python reference
//!
//! * **The payer is whatever the naming profile calls a participant.** The reference hard-codes
//!   one estate's `<estate>:agent:<name>`. Here [`Policy::payer_role`] names the role and a
//!   [`naming_profile::Registry`] decides which tokens carry it, so a deployment is not asked to
//!   pretend its participants are somebody else's. A registry whose participant prefix is coarser
//!   than the reference's regex (one prefix carrying several kinds) needs an explicit profile
//!   pattern — that is what the naming layer is for, and the alternative is a second hardcoded
//!   pattern here.
//! * **Story states are configuration, compared case-insensitively.** The reference pins four
//!   doctype states. [`Policy::runnable_states`] carries them as data, and the comparison ignores
//!   case so a caller's `running` is not a different state from `Running`.
//! * **The cost reason no longer names one tracker's doctype.** It says no pricing contract
//!   exists yet, which is the fact; the doctype name was the estate's implementation detail.
//! * **The digest comes from [`canonical_json`]**, not from a second hand-written serialiser. The
//!   rule is the same one (`reliquary.canonical/v1` is sorted, compact, UTF-8), so the bytes agree
//!   with the reference — which a golden vector asserts against the reference's own digest.
//!
//! Everything else — verdict order, the `chars/4 x1.10` estimate, the packet's shape, the
//! `resume_from` on a split, refusing unknown contract fields — is the reference's behaviour.
//!
//! # Example
//!
//! ```rust
//! use naming_profile::Profile;
//! use segment_budget::{
//!     MapStories, Policy, ReasonCode, SegmentPlan, SegmentRequest, StorySnapshot, Verdict, decide,
//! };
//!
//! let registry = Profile::default_profile()
//!     .to_role_registry()
//!     .expect("the default profile renders");
//!
//! let mut stories = MapStories::new();
//! stories.insert(StorySnapshot {
//!     id: "story-1".to_owned(),
//!     subject: "Pass the context cap into the dispatch payload".to_owned(),
//!     state: "Running".to_owned(),
//!     attempt: 1,
//!     branch: Some("feat/context-cap".to_owned()),
//!     description: "The cap has to reach the payload.".to_owned(),
//!     acceptance: vec!["the cap is passed".to_owned()],
//!     remaining_work: vec!["write the payload field".to_owned()],
//!     checkpoint_sha: None,
//! });
//!
//! let plan = SegmentPlan {
//!     agent: "diverge:participant:bob".to_owned(),
//!     ward: "surgical".to_owned(),
//!     context_cap_tokens: 26_000,
//!     consumed_tokens: 400,
//!     elapsed_s: 300,
//!     ..SegmentPlan::default()
//! };
//!
//! let request =
//!     SegmentRequest::from_source(&stories, "story-1", plan).expect("the story is in the source");
//! let decision = decide(&request, &Policy::default(), &registry).expect("a paid segment decides");
//!
//! assert_eq!(decision.verdict, Verdict::Continue);
//! assert_eq!(decision.reason_code, ReasonCode::BudgetGranted);
//! assert_eq!(decision.budget.seconds, 1_800);
//! assert_eq!(decision.cost.payer, "diverge:participant:bob");
//! assert!(!decision.cost.priced);
//!
//! // A segment with no attributed payer never executes.
//! let mut unpaid = request.clone();
//! unpaid.plan.agent = String::new();
//! let refused = decide(&unpaid, &Policy::default(), &registry).expect_err("no payer, no segment");
//! assert_eq!(refused.kind(), segment_budget::ErrorKind::Unattributed);
//! ```

use canonical_json::Value;
use naming_profile::Registry;
use std::collections::{BTreeMap, BTreeSet};

/// Characters per token in the documented fallback estimate.
pub const CHARS_PER_TOKEN: f64 = 4.0;

/// The safety multiplier on that estimate: the cap is enforced before the model sees the text.
pub const TOKEN_SAFETY: f64 = 1.10;

/// The method string the estimate reports, so a caller never implies a precision we do not have.
pub const TOKEN_METHOD: &str = "chars/4 x1.10";

/// The states a segment may be granted to, when a policy does not say otherwise.
pub const DEFAULT_RUNNABLE_STATES: &[&str] = &["proposed", "ready", "assigned", "running"];

/// The role a payer must carry in the naming profile, unless a policy says otherwise.
pub const DEFAULT_PAYER_ROLE: &str = "participant";

/// Why a segment could not be decided.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorKind {
    /// No attributed payer: the segment cannot be charged, so it does not run.
    Unattributed,
    /// The story source could not produce the snapshot.
    Source,
    /// The contract payload was not the shape the segmenter accepts.
    Shape,
    /// The packet could not be assembled or digested.
    Packet,
}

/// A refusal, with the kind a caller can branch on and a message a human can read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error {
    kind: ErrorKind,
    message: String,
}

impl Error {
    /// Build a refusal. Public because a [`StorySource`] living outside this crate must be able to
    /// answer with one.
    #[must_use]
    pub fn new(kind: ErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
        }
    }

    /// The kind of refusal.
    #[must_use]
    pub fn kind(&self) -> ErrorKind {
        self.kind
    }

    /// The message, which names what was wrong rather than apologising for it.
    #[must_use]
    pub fn message(&self) -> &str {
        &self.message
    }
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for Error {}

/// What the caller does next.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    /// Start or resume with the given budget.
    Continue,
    /// Grant more than the default, before dispatch.
    Extend,
    /// End at a checkpoint and resume with the packet.
    Split,
    /// The story cannot fit, or its attempts are spent.
    Close,
}

impl Verdict {
    /// The contract spelling.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Continue => "continue",
            Self::Extend => "extend",
            Self::Split => "split",
            Self::Close => "close",
        }
    }
}

/// Why a verdict was reached. A close always carries one; a grant carries the one that fits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReasonCode {
    /// Budget granted at the policy default.
    BudgetGranted,
    /// The story is not in a state that can run.
    StoryNotRunnable,
    /// More wall clock than the default was granted.
    BudgetExtended,
    /// Enough of the budget is spent that the segment should end at a checkpoint.
    CheckpointRequired,
    /// The attempt limit is spent.
    AttemptsExhausted,
    /// The packet does not fit the ward's context cap.
    CapExceeded,
    /// No remaining work was named, so there is nothing to segment.
    NothingRemaining,
}

impl ReasonCode {
    /// The contract spelling, which is what a ledger records.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::BudgetGranted => "budget_granted",
            Self::StoryNotRunnable => "story_not_runnable",
            Self::BudgetExtended => "budget_extended",
            Self::CheckpointRequired => "checkpoint_required",
            Self::AttemptsExhausted => "attempts_exhausted",
            Self::CapExceeded => "cap_exceeded",
            Self::NothingRemaining => "nothing_remaining",
        }
    }
}

/// The budgets a segmenter is allowed to grant.
#[derive(Debug, Clone)]
pub struct Policy {
    /// The loop's current default, so a caller that does nothing different gets today's behaviour.
    pub default_seconds: u64,
    /// The ceiling on what can be granted at all.
    pub max_seconds: u64,
    /// The ceiling on the token budget.
    pub max_tokens: u64,
    /// The fraction of the granted window at which a segment should split.
    pub split_at: f64,
    /// How many attempts a story gets.
    pub max_attempts: u32,
    /// The naming-profile role a payer must carry.
    pub payer_role: String,
    /// States a segment may be granted to, compared case-insensitively.
    pub runnable_states: BTreeSet<String>,
}

impl Default for Policy {
    fn default() -> Self {
        Self {
            default_seconds: 1800,
            max_seconds: 3600,
            max_tokens: 12_000,
            split_at: 0.8,
            max_attempts: 3,
            payer_role: DEFAULT_PAYER_ROLE.to_owned(),
            runnable_states: DEFAULT_RUNNABLE_STATES
                .iter()
                .map(|s| (*s).to_owned())
                .collect(),
        }
    }
}

/// What a story source knows about a story. The story-shaped half of a request.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct StorySnapshot {
    /// The story's identifier, as the source names it.
    pub id: String,
    /// What the story is about, in one line.
    pub subject: String,
    /// The source's state for the story.
    pub state: String,
    /// Which attempt this is.
    pub attempt: u32,
    /// The branch the work happens on.
    pub branch: Option<String>,
    /// What the story must satisfy.
    pub description: String,
    /// The acceptance criteria.
    pub acceptance: Vec<String>,
    /// What is left to do, named by the source.
    pub remaining_work: Vec<String>,
    /// The commit a resumed segment should start from.
    pub checkpoint_sha: Option<String>,
}

/// Where a story snapshot comes from: an issue tracker, a ledger, a file. In-crate so a caller
/// supplies the seam rather than this crate guessing at one.
pub trait StorySource {
    /// The snapshot for one story.
    ///
    /// # Errors
    /// Whatever the source cannot answer: an unknown story, an unreachable tracker.
    fn snapshot(&self, story_id: &str) -> Result<StorySnapshot, Error>;
}

/// A [`StorySource`] over stories held in memory. Useful for tests and for a caller that already has
/// the story in hand.
#[derive(Debug, Clone, Default)]
pub struct MapStories {
    stories: BTreeMap<String, StorySnapshot>,
}

impl MapStories {
    /// An empty source.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Add or replace a story.
    pub fn insert(&mut self, story: StorySnapshot) {
        self.stories.insert(story.id.clone(), story);
    }
}

impl StorySource for MapStories {
    fn snapshot(&self, story_id: &str) -> Result<StorySnapshot, Error> {
        self.stories.get(story_id).cloned().ok_or_else(|| {
            Error::new(
                ErrorKind::Source,
                format!("story '{story_id}' is not in this source"),
            )
        })
    }
}

/// The parts of a request that do not come from the story: who pays and how much is assumed spent.
#[derive(Debug, Clone, Default)]
pub struct SegmentPlan {
    /// The payer. Never inferred, never an environment variable.
    pub agent: String,
    /// The ward whose context cap applies.
    pub ward: String,
    /// The ward's context cap.
    pub context_cap_tokens: u64,
    /// Tokens already spent in this attempt.
    pub consumed_tokens: u64,
    /// Seconds already spent in this attempt.
    pub elapsed_s: u64,
    /// Wall clock asked for, if the caller asked for a specific number.
    pub requested_seconds: Option<u64>,
    /// Who asked for the segment.
    pub requester: Option<String>,
    /// Who the requester is acting for.
    pub on_behalf_of: Option<String>,
}

/// One segment request: a story snapshot and the budget facts about it.
#[derive(Debug, Clone)]
pub struct SegmentRequest {
    /// The story.
    pub story: StorySnapshot,
    /// The payer and the spent budget.
    pub plan: SegmentPlan,
}

impl SegmentRequest {
    /// Build a request from a story source, so the story-shaped fields come from the source rather
    /// than from whatever the caller happened to type.
    ///
    /// # Errors
    /// [`ErrorKind::Source`] when the source has no such story.
    pub fn from_source(
        source: &dyn StorySource,
        story_id: &str,
        plan: SegmentPlan,
    ) -> Result<Self, Error> {
        let story = source.snapshot(story_id)?;
        Ok(Self { story, plan })
    }

    /// The identity this segment is charged to.
    ///
    /// # Errors
    /// [`ErrorKind::Unattributed`] when the agent does not classify as the payer role in the naming
    /// profile. A segment never executes without one.
    pub fn payer(&self, registry: &Registry, policy: &Policy) -> Result<String, Error> {
        let agent = &self.plan.agent;
        if agent.is_empty() {
            return Err(Error::new(
                ErrorKind::Unattributed,
                "segment has no attributed payer: agent is empty and must classify as the payer \
                 role in the naming profile",
            ));
        }
        match registry.classify(agent) {
            naming_profile::Verdict::Ok { role, .. }
                if role.as_deref() == Some(&policy.payer_role) =>
            {
                Ok(agent.clone())
            }
            _ => Err(Error::new(
                ErrorKind::Unattributed,
                format!(
                    "segment has no attributed payer: agent={agent:?} must classify as the '{}' \
                     role in the naming profile",
                    policy.payer_role
                ),
            )),
        }
    }
}

/// The context packet: story-shaped, not repository-shaped.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContextPacket {
    story: StorySnapshot,
    ward_name: String,
    ward_cap: u64,
    consumed_tokens: u64,
    consumed_seconds: u64,
}

/// A node of the packet body: a leaf value, or an object whose key order is the reference's.
///
/// The order is load-bearing. The digest is taken over the *canonical* form, where keys sort, but
/// the token estimate is taken over the text a model reads, where Python preserved insertion order.
/// Rendering the body from a sorted map would change the character count and so the estimate.
enum Node {
    Leaf(Value),
    Object(Vec<(&'static str, Node)>),
}

fn obj(pairs: Vec<(&'static str, Node)>) -> Node {
    Node::Object(pairs)
}

fn leaf_text(value: &str) -> Node {
    Node::Leaf(Value::Text(value.to_owned()))
}

fn leaf_int(value: i64) -> Node {
    Node::Leaf(Value::Integer(value))
}

fn leaf_null() -> Node {
    Node::Leaf(Value::Null)
}

fn leaf_strings(values: &[String]) -> Node {
    Node::Leaf(Value::Array(
        values.iter().map(|v| Value::Text(v.clone())).collect(),
    ))
}

fn node_to_value(node: Node) -> Value {
    match node {
        Node::Leaf(value) => value,
        Node::Object(pairs) => Value::Object(
            pairs
                .into_iter()
                .map(|(key, node)| (key.to_owned(), node_to_value(node)))
                .collect(),
        ),
    }
}

fn object(pairs: Vec<(&str, Value)>) -> Value {
    Value::Object(pairs.into_iter().map(|(k, v)| (k.to_owned(), v)).collect())
}

fn text(value: &str) -> Value {
    Value::Text(value.to_owned())
}

impl ContextPacket {
    /// The packet for a request: story-shaped, not repository-shaped.
    #[must_use]
    pub fn build(request: &SegmentRequest) -> Self {
        Self {
            story: request.story.clone(),
            ward_name: request.plan.ward.clone(),
            ward_cap: request.plan.context_cap_tokens,
            consumed_tokens: request.plan.consumed_tokens,
            consumed_seconds: request.plan.elapsed_s,
        }
    }

    /// The packet's fields in the reference's order.
    fn pairs(&self) -> Vec<(&'static str, Node)> {
        vec![
            (
                "story",
                obj(vec![
                    ("id", leaf_text(&self.story.id)),
                    ("subject", leaf_text(&self.story.subject)),
                    ("state", leaf_text(&self.story.state)),
                    ("attempt", leaf_int(i64::from(self.story.attempt))),
                    (
                        "branch",
                        self.story
                            .branch
                            .as_deref()
                            .map_or_else(leaf_null, leaf_text),
                    ),
                ]),
            ),
            ("acceptance", leaf_strings(&self.story.acceptance)),
            ("description", leaf_text(self.story.description.trim())),
            ("remaining_work", leaf_strings(&self.story.remaining_work)),
            (
                "checkpoint",
                self.story
                    .checkpoint_sha
                    .as_deref()
                    .map_or_else(leaf_null, |sha| obj(vec![("sha", leaf_text(sha))])),
            ),
            (
                "ward",
                obj(vec![
                    ("name", leaf_text(&self.ward_name)),
                    ("context_cap_tokens", leaf_int(as_i64(self.ward_cap))),
                ]),
            ),
            (
                "consumed",
                obj(vec![
                    ("tokens", leaf_int(as_i64(self.consumed_tokens))),
                    ("seconds", leaf_int(as_i64(self.consumed_seconds))),
                ]),
            ),
        ]
    }

    /// The packet as a canonical value: an object, keys sorted by the rule.
    #[must_use]
    pub fn to_value(&self) -> Value {
        node_to_value(obj(self.pairs()))
    }

    /// The text a model would actually read: the packet without its digest, indented as the
    /// reference indents it. The estimate is taken over these characters.
    ///
    /// # Errors
    /// Never in practice: the packet holds only the types rendered here.
    pub fn body_text(&self) -> Result<String, Error> {
        let mut out = String::new();
        render_object(&self.pairs(), 0, &mut out)?;
        Ok(out)
    }

    /// The digest a resumed segment carries: `sha256:` over the canonical bytes of the packet.
    ///
    /// # Errors
    /// [`ErrorKind::Packet`] if the packet cannot be canonicalised, which a test asserts it can.
    pub fn digest(&self) -> Result<String, Error> {
        let hex = canonical_json::canonical_sha256(&self.to_value())
            .map_err(|e| Error::new(ErrorKind::Packet, format!("packet digest: {e}")))?;
        Ok(format!("sha256:{hex}"))
    }
}

/// Tokens are `u64` in the contract; the packet's integers are `i64` because that is what the
/// canonical value model and the reference's JSON both carry. A cap or a spend beyond `i64::MAX` is
/// not a budget, it is a bug.
fn as_i64(value: u64) -> i64 {
    i64::try_from(value).unwrap_or(i64::MAX)
}

// --- the estimate -----------------------------------------------------------

/// The estimated model cost of a packet, and the method used to reach it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TokenEstimate {
    /// Estimated tokens.
    pub tokens: u64,
    /// The method, reported rather than implied.
    pub method: &'static str,
}

/// Estimate the model cost of a text.
///
/// `chars/4` is the documented fallback; it is deliberately conservative (x1.10) because the cap is
/// enforced before the model sees the text.
#[must_use]
pub fn estimate_tokens(text: &str) -> TokenEstimate {
    // Python's `len` counts characters, not bytes, so a non-ASCII packet does not inflate the count.
    let chars = text.chars().count() as f64;
    let raw = (chars / CHARS_PER_TOKEN).ceil().max(1.0);
    TokenEstimate {
        tokens: (raw * TOKEN_SAFETY).ceil() as u64,
        method: TOKEN_METHOD,
    }
}

// --- the decision -----------------------------------------------------------

/// What a segment is granted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Budget {
    /// Wall clock, in seconds.
    pub seconds: u64,
    /// Tokens.
    pub tokens: u64,
}

impl Budget {
    /// A refused segment is granted nothing.
    pub const NONE: Self = Self {
        seconds: 0,
        tokens: 0,
    };
}

/// What the packet costs and what the caller will read.
#[derive(Debug, Clone, PartialEq)]
pub struct ContextReport {
    /// The packet, including its digest.
    pub packet: Value,
    /// The digest, repeated for convenience: a resumed segment cites it.
    pub digest: String,
    /// The token estimate over the packet body.
    pub tokens_est: u64,
    /// How that estimate was reached.
    pub tokens_method: &'static str,
    /// The cap it was measured against.
    pub cap: u64,
}

/// The cost row a ledger records.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cost {
    /// The identity charged.
    pub payer: String,
    /// Who asked.
    pub requester: Option<String>,
    /// Who the requester acted for.
    pub on_behalf_of: Option<String>,
    /// Whether a price exists. False until a pricing contract lands.
    pub priced: bool,
    /// The price, when one exists.
    pub estimate: Option<i64>,
    /// The unit of that price.
    pub unit: &'static str,
    /// Why it is or is not priced.
    pub reason: &'static str,
}

/// The whole answer for one segment.
#[derive(Debug, Clone, PartialEq)]
pub struct Decision {
    /// What the caller does next.
    pub verdict: Verdict,
    /// Why.
    pub reason_code: ReasonCode,
    /// The reason in a sentence, for a human reading the ledger.
    pub reason: String,
    /// What is granted.
    pub budget: Budget,
    /// The packet and its cost.
    pub context: ContextReport,
    /// The cost row.
    pub cost: Cost,
    /// The checkpoint a split resumes from.
    pub resume_from: Option<String>,
}

impl Decision {
    /// The contract shape, as a JSON value.
    #[must_use]
    pub fn to_json(&self) -> Value {
        let mut root = BTreeMap::new();
        root.insert("verdict".to_owned(), text(self.verdict.as_str()));
        root.insert("reason_code".to_owned(), text(self.reason_code.as_str()));
        root.insert("reason".to_owned(), text(&self.reason));
        root.insert(
            "budget".to_owned(),
            object(vec![
                ("seconds", Value::Integer(as_i64(self.budget.seconds))),
                ("tokens", Value::Integer(as_i64(self.budget.tokens))),
            ]),
        );
        root.insert(
            "context".to_owned(),
            object(vec![
                ("packet", self.context.packet.clone()),
                ("digest", text(&self.context.digest)),
                (
                    "tokens_est",
                    Value::Integer(as_i64(self.context.tokens_est)),
                ),
                ("tokens_method", text(self.context.tokens_method)),
                ("cap", Value::Integer(as_i64(self.context.cap))),
            ]),
        );
        root.insert(
            "cost".to_owned(),
            object(vec![
                ("payer", text(&self.cost.payer)),
                (
                    "requester",
                    self.cost.requester.as_deref().map_or(Value::Null, text),
                ),
                (
                    "on_behalf_of",
                    self.cost.on_behalf_of.as_deref().map_or(Value::Null, text),
                ),
                ("priced", Value::Bool(self.cost.priced)),
                (
                    "estimate",
                    self.cost.estimate.map_or(Value::Null, Value::Integer),
                ),
                ("unit", text(self.cost.unit)),
                ("reason", text(self.cost.reason)),
            ]),
        );
        if let Some(resume) = &self.resume_from {
            root.insert("resume_from".to_owned(), text(resume));
        }
        Value::Object(root)
    }

    /// The contract shape, serialised.
    ///
    /// # Errors
    /// [`ErrorKind::Packet`] if the decision cannot be canonicalised.
    pub fn to_json_string(&self) -> Result<String, Error> {
        // The contract is read by a human or a parser, not signed, so this uses the canonical
        // serialiser for a stable, sorted rendering rather than a pretty printer we would have to
        // write twice.
        let value = self.to_json();
        std::str::from_utf8(
            &canonical_json::canonical_bytes(&value)
                .map_err(|e| Error::new(ErrorKind::Packet, format!("decision: {e}")))?,
        )
        .map(str::to_owned)
        .map_err(|e| Error::new(ErrorKind::Packet, format!("decision: {e}")))
    }
}

/// Decide one segment.
///
/// Order matters, and it is the reference's: a story that cannot fit is closed before any budget is
/// granted, and spent attempts are closed before more money is allocated.
///
/// # Errors
/// [`ErrorKind::Unattributed`] when the payer does not classify as the payer role;
/// [`ErrorKind::Packet`] if the packet cannot be digested.
pub fn decide(
    request: &SegmentRequest,
    policy: &Policy,
    registry: &Registry,
) -> Result<Decision, Error> {
    let payer = request.payer(registry, policy)?;
    let packet = ContextPacket::build(request);
    let body = packet.body_text()?;
    let estimate = estimate_tokens(&body);
    let digest = packet.digest()?;

    let context = ContextReport {
        packet: with_digest(packet.to_value(), &digest),
        digest,
        tokens_est: estimate.tokens,
        tokens_method: estimate.method,
        cap: request.plan.context_cap_tokens,
    };
    let cost = Cost {
        payer,
        requester: request.plan.requester.clone(),
        on_behalf_of: request.plan.on_behalf_of.clone(),
        priced: false,
        estimate: None,
        unit: "unpriced",
        reason: "no pricing contract exists yet, so a segment can be attributed but not billed; the \
                 ledger records the row when one lands",
    };

    let close = |reason_code: ReasonCode, reason: String| Decision {
        verdict: Verdict::Close,
        reason_code,
        reason,
        budget: Budget::NONE,
        context: context.clone(),
        cost: cost.clone(),
        resume_from: None,
    };

    let policy = policy.clone();
    if !request.story.state.is_empty() && !is_runnable(&request.story.state, &policy) {
        let mut states: Vec<&str> = policy.runnable_states.iter().map(String::as_str).collect();
        states.sort_unstable();
        return Ok(close(
            ReasonCode::StoryNotRunnable,
            format!(
                "story is {:?}; a budget belongs to a story that can run ({})",
                request.story.state,
                states.join(", ")
            ),
        ));
    }
    if estimate.tokens > request.plan.context_cap_tokens {
        return Ok(close(
            ReasonCode::CapExceeded,
            format!(
                "packet needs {} tokens against a {} cap; refused at fetch rather than truncated",
                estimate.tokens, request.plan.context_cap_tokens
            ),
        ));
    }
    if request.story.attempt > policy.max_attempts {
        return Ok(close(
            ReasonCode::AttemptsExhausted,
            format!(
                "attempt {} exceeds the {}-attempt limit",
                request.story.attempt, policy.max_attempts
            ),
        ));
    }
    if request.story.remaining_work.is_empty() {
        return Ok(close(
            ReasonCode::NothingRemaining,
            "no remaining work was named; landing owns completion, not the segmenter".to_owned(),
        ));
    }

    let remaining_tokens = request
        .plan
        .context_cap_tokens
        .saturating_sub(estimate.tokens);
    let requested = request
        .plan
        .requested_seconds
        .unwrap_or(policy.default_seconds);
    let seconds = requested.min(policy.max_seconds).max(1);
    let budget = Budget {
        seconds,
        tokens: remaining_tokens.min(policy.max_tokens),
    };

    let spent_ratio = if seconds == 0 {
        0.0
    } else {
        request.plan.elapsed_s as f64 / seconds as f64
    };
    let grant =
        |verdict: Verdict, reason_code: ReasonCode, reason: String, resume: Option<String>| {
            Decision {
                verdict,
                reason_code,
                reason,
                budget,
                context: context.clone(),
                cost: cost.clone(),
                resume_from: resume,
            }
        };

    if spent_ratio >= policy.split_at {
        return Ok(grant(
            Verdict::Split,
            ReasonCode::CheckpointRequired,
            format!(
                "{}s of a {seconds}s budget consumed with work remaining; end at a checkpoint and \
                 resume with this packet",
                request.plan.elapsed_s
            ),
            request.story.checkpoint_sha.clone(),
        ));
    }
    if requested > policy.default_seconds {
        return Ok(grant(
            Verdict::Extend,
            ReasonCode::BudgetExtended,
            format!(
                "granting {seconds}s instead of the {}s default; the supervisor takes this number \
                 before dispatch",
                policy.default_seconds
            ),
            None,
        ));
    }
    Ok(grant(
        Verdict::Continue,
        ReasonCode::BudgetGranted,
        format!("grant {seconds}s for this segment"),
        None,
    ))
}

fn is_runnable(state: &str, policy: &Policy) -> bool {
    policy
        .runnable_states
        .iter()
        .any(|candidate| candidate.eq_ignore_ascii_case(state))
}

fn with_digest(mut value: Value, digest: &str) -> Value {
    if let Value::Object(map) = &mut value {
        map.insert("digest".to_owned(), Value::Text(digest.to_owned()));
    }
    value
}

// --- the contract seam ------------------------------------------------------

/// The fields the contract accepts. Anything else is refused rather than ignored: a caller who
/// passes `budget` expects it to matter, and silently dropping it is how a limit gets believed.
pub const ACCEPTED_FIELDS: &[&str] = &[
    "story_id",
    "agent",
    "ward",
    "context_cap_tokens",
    "story_state",
    "attempt",
    "subject",
    "description",
    "acceptance",
    "remaining_work",
    "checkpoint_sha",
    "branch",
    "consumed_tokens",
    "elapsed_s",
    "requested_seconds",
    "requester",
    "on_behalf_of",
];

/// Build a request from the contract payload: the same flat shape the reference accepts.
///
/// # Errors
/// [`ErrorKind::Shape`] on an unknown field, a missing required field, or a value of the wrong type.
pub fn request_from_json(payload: &serde_json::Value) -> Result<SegmentRequest, Error> {
    let object = payload
        .as_object()
        .ok_or_else(|| Error::new(ErrorKind::Shape, "segment request must be a JSON object"))?;

    let mut unknown: Vec<&str> = object
        .keys()
        .map(String::as_str)
        .filter(|key| !ACCEPTED_FIELDS.contains(key))
        .collect();
    if !unknown.is_empty() {
        unknown.sort_unstable();
        return Err(Error::new(
            ErrorKind::Shape,
            format!("unknown segment field(s): {}", unknown.join(", ")),
        ));
    }

    let required = |key: &str| -> Result<String, Error> {
        object
            .get(key)
            .and_then(serde_json::Value::as_str)
            .map(str::to_owned)
            .ok_or_else(|| {
                Error::new(
                    ErrorKind::Shape,
                    format!("segment field '{key}' is required"),
                )
            })
    };
    let number = |key: &str| -> Result<Option<u64>, Error> {
        match object.get(key) {
            None | Some(serde_json::Value::Null) => Ok(None),
            Some(value) => value.as_u64().map(Some).ok_or_else(|| {
                Error::new(
                    ErrorKind::Shape,
                    format!("segment field '{key}' must be a non-negative integer"),
                )
            }),
        }
    };
    let optional = |key: &str| -> Result<Option<String>, Error> {
        match object.get(key) {
            None | Some(serde_json::Value::Null) => Ok(None),
            Some(value) => value.as_str().map(|s| Some(s.to_owned())).ok_or_else(|| {
                Error::new(
                    ErrorKind::Shape,
                    format!("segment field '{key}' must be a string"),
                )
            }),
        }
    };
    let list = |key: &str| -> Result<Vec<String>, Error> {
        match object.get(key) {
            None | Some(serde_json::Value::Null) => Ok(Vec::new()),
            Some(value) => value
                .as_array()
                .ok_or_else(|| {
                    Error::new(
                        ErrorKind::Shape,
                        format!("segment field '{key}' must be an array"),
                    )
                })?
                .iter()
                .map(|item| {
                    item.as_str().map(str::to_owned).ok_or_else(|| {
                        Error::new(
                            ErrorKind::Shape,
                            format!("segment field '{key}' must contain strings"),
                        )
                    })
                })
                .collect(),
        }
    };

    let story = StorySnapshot {
        id: required("story_id")?,
        subject: optional("subject")?.unwrap_or_default(),
        state: optional("story_state")?.unwrap_or_else(|| "Running".to_owned()),
        attempt: u32::try_from(number("attempt")?.unwrap_or(1)).unwrap_or(u32::MAX),
        branch: optional("branch")?,
        description: optional("description")?.unwrap_or_default(),
        acceptance: list("acceptance")?,
        remaining_work: list("remaining_work")?,
        checkpoint_sha: optional("checkpoint_sha")?,
    };
    let plan = SegmentPlan {
        agent: required("agent")?,
        ward: required("ward")?,
        context_cap_tokens: number("context_cap_tokens")?.ok_or_else(|| {
            Error::new(
                ErrorKind::Shape,
                "segment field 'context_cap_tokens' is required",
            )
        })?,
        consumed_tokens: number("consumed_tokens")?.unwrap_or(0),
        elapsed_s: number("elapsed_s")?.unwrap_or(0),
        requested_seconds: number("requested_seconds")?,
        requester: optional("requester")?,
        on_behalf_of: optional("on_behalf_of")?,
    };
    Ok(SegmentRequest { story, plan })
}

/// Decide from a contract payload — the HTTP/MCP seam.
///
/// # Errors
/// [`ErrorKind::Shape`] for a payload the contract does not accept, plus everything [`decide`] can
/// refuse.
pub fn decide_mapping(
    payload: &serde_json::Value,
    policy: &Policy,
    registry: &Registry,
) -> Result<Decision, Error> {
    let request = request_from_json(payload)?;
    decide(&request, policy, registry)
}

// --- rendering the body text exactly as the reference does ------------------

fn indent(level: usize, out: &mut String) {
    for _ in 0..level {
        out.push(' ');
    }
}

fn render_object(pairs: &[(&str, Node)], level: usize, out: &mut String) -> Result<(), Error> {
    if pairs.is_empty() {
        out.push_str("{}");
        return Ok(());
    }
    out.push_str("{\n");
    for (index, (key, node)) in pairs.iter().enumerate() {
        if index > 0 {
            out.push_str(",\n");
        }
        indent(level + 1, out);
        write_string(out, key);
        out.push_str(": ");
        match node {
            Node::Leaf(value) => render_value(value, level + 1, out)?,
            Node::Object(nested) => render_object(nested, level + 1, out)?,
        }
    }
    out.push('\n');
    indent(level, out);
    out.push('}');
    Ok(())
}

fn render_value(value: &Value, level: usize, out: &mut String) -> Result<(), Error> {
    match value {
        Value::Null => out.push_str("null"),
        Value::Bool(true) => out.push_str("true"),
        Value::Bool(false) => out.push_str("false"),
        Value::Integer(number) => out.push_str(&number.to_string()),
        Value::UInteger(number) => out.push_str(&number.to_string()),
        Value::Text(text) => write_string(out, text),
        Value::Array(items) => {
            if items.is_empty() {
                out.push_str("[]");
                return Ok(());
            }
            out.push_str("[\n");
            for (index, item) in items.iter().enumerate() {
                if index > 0 {
                    out.push_str(",\n");
                }
                indent(level + 1, out);
                render_value(item, level + 1, out)?;
            }
            out.push('\n');
            indent(level, out);
            out.push(']');
        }
        Value::Object(map) => {
            // Sorted, because a canonical value has already lost its insertion order; the packet
            // body never comes through here, it is rendered from `Node::Object`.
            let pairs: Vec<(&str, Node)> = map
                .iter()
                .map(|(key, value)| (key.as_str(), Node::Leaf(value.clone())))
                .collect();
            render_object(&pairs, level, out)?;
        }
        Value::Float(_) | Value::Timestamp(_) | Value::Date(_) => {
            return Err(Error::new(
                ErrorKind::Packet,
                "a packet holds no floats or typed timestamps",
            ));
        }
    }
    Ok(())
}

/// JSON string escaping as `json.dumps(ensure_ascii=False)` does it.
fn write_string(out: &mut String, text: &str) {
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{08}' => out.push_str("\\b"),
            '\u{0c}' => out.push_str("\\f"),
            c if (c as u32) < 0x20 => {
                out.push_str(&format!("\\u{:04x}", c as u32));
            }
            c => out.push(c),
        }
    }
    out.push('"');
}
