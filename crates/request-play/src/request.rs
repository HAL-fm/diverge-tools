//! The request: bounded by construction, judged from a supplied instant.

use std::fmt;

use crate::answer::{Answer, AnswerRequirement, AnswerShape};
use crate::evidence::Evidence;
use crate::instant::Instant;
use crate::refusal::{Accepted, AcceptedPart, Refusal};
use crate::role::RoleId;
use crate::scoring::{Bid, ScoringRule};

/// Which part of a request is absent.
///
/// One name and one code per part, because "no expiry" and "no answer requirement" are different
/// ways to be unbounded and an operator needs to know which one a draft was missing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MissingField {
    /// The request has no identifier.
    Identifier,
    /// The request names no requester.
    Requester,
    /// The request names no respondent.
    Respondent,
    /// The request declares no answer requirement, so any answer at all would satisfy it.
    AnswerRequirement,
    /// The request declares no expiry, so nothing would ever end it.
    Expiry,
    /// The request declares no scoring rule, so a scored answer could not be judged.
    ScoringRule,
    /// The request carries no evidence, so a respondent has nothing to read.
    Evidence,
}

impl MissingField {
    /// The part's name, for a message.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Identifier => "identifier",
            Self::Requester => "requester",
            Self::Respondent => "respondent",
            Self::AnswerRequirement => "answer requirement",
            Self::Expiry => "expiry",
            Self::ScoringRule => "scoring rule",
            Self::Evidence => "evidence",
        }
    }

    /// A stable code for the absent part, as `missing_<part>`.
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::Identifier => "missing_identifier",
            Self::Requester => "missing_requester",
            Self::Respondent => "missing_respondent",
            Self::AnswerRequirement => "missing_answer_requirement",
            Self::Expiry => "missing_expiry",
            Self::ScoringRule => "missing_scoring_rule",
            Self::Evidence => "missing_evidence",
        }
    }
}

/// Why a request was refused at construction.
///
/// A refusal here means the request was never built, which is a producer error rather than a reply to
/// a respondent. Every variant carries a stable [`code`](Self::code).
#[derive(Debug, Clone, PartialEq)]
pub enum RequestError {
    /// A part the request cannot exist without is absent.
    Missing(MissingField),
    /// The body is empty or whitespace only, so there is nothing to answer.
    EmptyBody,
    /// The requester and the respondent are the same party.
    RequesterIsRespondent {
        /// The party named in both positions.
        party: String,
    },
    /// The expiry is not after the instant the request was built at, so the request would be spent
    /// before anyone could answer it.
    ExpiryNotAfter {
        /// The expiry the draft declared.
        expiry: Instant,
        /// The instant the request was built at.
        at: Instant,
    },
    /// The same content is cited twice.
    DuplicateEvidence {
        /// The position of the repeat.
        index: usize,
        /// The digest that was already cited.
        digest: String,
    },
    /// A citation's digest is not a content address.
    MalformedEvidence {
        /// The position of the citation.
        index: usize,
        /// What is wrong with its digest.
        problem: &'static str,
    },
}

impl RequestError {
    /// A stable code for this refusal.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::Missing(field) => field.code(),
            Self::EmptyBody => "empty_body",
            Self::RequesterIsRespondent { .. } => "requester_is_respondent",
            Self::ExpiryNotAfter { .. } => "expiry_not_after",
            Self::DuplicateEvidence { .. } => "duplicate_evidence",
            Self::MalformedEvidence { .. } => "malformed_evidence",
        }
    }
}

impl fmt::Display for RequestError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Missing(field) => write!(f, "the request carries no {}", field.name()),
            Self::EmptyBody => f.write_str("the request body is empty"),
            Self::RequesterIsRespondent { party } => {
                write!(f, "{party:?} is both the requester and the respondent")
            }
            Self::ExpiryNotAfter { expiry, at } => write!(
                f,
                "the expiry {expiry} is not after the instant the request was built at, {at}"
            ),
            Self::DuplicateEvidence { index, digest } => {
                write!(
                    f,
                    "evidence {index} cites {digest:?}, which is already cited"
                )
            }
            Self::MalformedEvidence { index, problem } => {
                write!(f, "evidence {index} is not a citation: {problem}")
            }
        }
    }
}

impl std::error::Error for RequestError {}

/// A request being assembled, before it is checked.
///
/// Every part is optional here and none is optional in a [`Request`]: that gap is exactly what
/// [`Request::build`] closes. A draft is not a request, holds no expiry decision and refuses nothing.
#[derive(Debug, Clone, Default)]
pub struct RequestDraft {
    id: Option<RoleId>,
    requester: Option<RoleId>,
    respondent: Option<RoleId>,
    body: String,
    answer: Option<AnswerRequirement>,
    expiry: Option<Instant>,
    scoring: Option<ScoringRule>,
    evidence: Vec<Evidence>,
}

impl RequestDraft {
    /// An empty draft: nothing declared yet.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Declare the request's identifier.
    #[must_use]
    pub fn with_id(mut self, id: RoleId) -> Self {
        self.id = Some(id);
        self
    }

    /// Declare who is asking.
    #[must_use]
    pub fn with_requester(mut self, requester: RoleId) -> Self {
        self.requester = Some(requester);
        self
    }

    /// Declare who is being asked.
    #[must_use]
    pub fn with_respondent(mut self, respondent: RoleId) -> Self {
        self.respondent = Some(respondent);
        self
    }

    /// Declare what is being asked.
    #[must_use]
    pub fn with_body(mut self, body: impl Into<String>) -> Self {
        self.body = body.into();
        self
    }

    /// Declare what an answer must contain.
    #[must_use]
    pub fn with_answer(mut self, answer: AnswerRequirement) -> Self {
        self.answer = Some(answer);
        self
    }

    /// Declare the instant after which the request is spent.
    #[must_use]
    pub fn with_expiry(mut self, expiry: Instant) -> Self {
        self.expiry = Some(expiry);
        self
    }

    /// Declare how an answer is scored.
    #[must_use]
    pub fn with_scoring(mut self, scoring: ScoringRule) -> Self {
        self.scoring = Some(scoring);
        self
    }

    /// Declare the evidence a respondent may read.
    #[must_use]
    pub fn with_evidence(mut self, evidence: Vec<Evidence>) -> Self {
        self.evidence = evidence;
        self
    }

    /// Add one citation to the evidence.
    #[must_use]
    pub fn citing(mut self, evidence: Evidence) -> Self {
        self.evidence.push(evidence);
        self
    }
}

/// A bounded agent-to-agent request: who asks whom, what for, by when, and how it is scored.
///
/// # Bounded by construction
///
/// A request carries an answer requirement, an expiry, a scoring rule and evidence, and
/// [`Request::build`] refuses a draft that omits any of them. There is no other constructor, so a
/// request that could run forever, accept any answer, or be scored against nothing cannot exist.
///
/// # Expiry is a decision, not a reading
///
/// No function in this crate reads a clock. The instant a request is built at and the instant it is
/// judged at are both parameters, so the same request judged at two instants answers differently and
/// a replay decides exactly as the original run did. The expiry is the first instant at which the
/// request is no longer admitted: a judgement at the expiry instant is [`Refusal::Expired`].
#[derive(Debug, Clone, PartialEq)]
pub struct Request {
    id: RoleId,
    requester: RoleId,
    respondent: RoleId,
    body: String,
    answer: AnswerRequirement,
    expiry: Instant,
    scoring: ScoringRule,
    evidence: Vec<Evidence>,
}

impl Request {
    /// The one place a request is built, and the only path by which one exists.
    ///
    /// The checks run in a fixed order and are all reported, one at a time:
    ///
    /// 1. every required part is present -- id, requester, respondent, answer requirement, expiry,
    ///    scoring rule, evidence ([`RequestError::Missing`]);
    /// 2. the body is not blank ([`RequestError::EmptyBody`]);
    /// 3. the requester is not the respondent ([`RequestError::RequesterIsRespondent`]);
    /// 4. the expiry is after `now` ([`RequestError::ExpiryNotAfter`]) -- an expiry equal to the
    ///    instant the request is built at is already spent, not merely close;
    /// 5. every citation's digest is a content address ([`RequestError::MalformedEvidence`]) and no
    ///    content is cited twice ([`RequestError::DuplicateEvidence`]).
    ///
    /// # Errors
    ///
    /// [`RequestError`] with the code for the first check that failed.
    pub fn build(draft: RequestDraft, now: Instant) -> Result<Self, RequestError> {
        let RequestDraft {
            id,
            requester,
            respondent,
            body,
            answer,
            expiry,
            scoring,
            evidence,
        } = draft;

        let id = id.ok_or(RequestError::Missing(MissingField::Identifier))?;
        let requester = requester.ok_or(RequestError::Missing(MissingField::Requester))?;
        let respondent = respondent.ok_or(RequestError::Missing(MissingField::Respondent))?;
        let answer = answer.ok_or(RequestError::Missing(MissingField::AnswerRequirement))?;
        let expiry = expiry.ok_or(RequestError::Missing(MissingField::Expiry))?;
        let scoring = scoring.ok_or(RequestError::Missing(MissingField::ScoringRule))?;
        if evidence.is_empty() {
            return Err(RequestError::Missing(MissingField::Evidence));
        }
        if body.trim().is_empty() {
            return Err(RequestError::EmptyBody);
        }
        if requester == respondent {
            return Err(RequestError::RequesterIsRespondent {
                party: requester.text(),
            });
        }
        if expiry <= now {
            return Err(RequestError::ExpiryNotAfter { expiry, at: now });
        }
        for (index, citation) in evidence.iter().enumerate() {
            if let Some(problem) = citation.problem() {
                return Err(RequestError::MalformedEvidence { index, problem });
            }
        }
        for (index, citation) in evidence.iter().enumerate() {
            if evidence
                .iter()
                .take(index)
                .any(|earlier| earlier.digest == citation.digest)
            {
                return Err(RequestError::DuplicateEvidence {
                    index,
                    digest: citation.digest.clone(),
                });
            }
        }

        Ok(Self {
            id,
            requester,
            respondent,
            body,
            answer,
            expiry,
            scoring,
            evidence,
        })
    }

    /// The request's identifier.
    #[must_use]
    pub fn id(&self) -> &RoleId {
        &self.id
    }

    /// The party asking.
    #[must_use]
    pub fn requester(&self) -> &RoleId {
        &self.requester
    }

    /// The party being asked.
    #[must_use]
    pub fn respondent(&self) -> &RoleId {
        &self.respondent
    }

    /// What is being asked.
    #[must_use]
    pub fn body(&self) -> &str {
        &self.body
    }

    /// What an answer must contain.
    #[must_use]
    pub const fn answer_requirement(&self) -> AnswerRequirement {
        self.answer
    }

    /// The instant the request is spent.
    #[must_use]
    pub const fn expiry(&self) -> Instant {
        self.expiry
    }

    /// How an answer is scored.
    #[must_use]
    pub const fn scoring(&self) -> ScoringRule {
        self.scoring
    }

    /// The evidence a respondent may read.
    #[must_use]
    pub fn evidence(&self) -> &[Evidence] {
        &self.evidence
    }

    /// Whether `now` is past the request's expiry.
    #[must_use]
    pub fn is_spent_at(&self, now: Instant) -> bool {
        now >= self.expiry
    }

    /// Whether the request is still open at `now`.
    ///
    /// # Errors
    ///
    /// [`Refusal::Expired`] when `now` is at or after the expiry. The instant is the caller's: this
    /// crate has no clock to consult and no opinion about what time it is.
    pub fn admits(&self, now: Instant) -> Result<(), Refusal> {
        if self.is_spent_at(now) {
            return Err(Refusal::Expired {
                expiry: self.expiry,
                at: now,
            });
        }
        Ok(())
    }

    /// Judge an answer at `now`.
    ///
    /// The checks run in a fixed order: the expiry first, because a spent request refuses everything
    /// it is handed; then the answer's shape; then its length; then whether it cites evidence when
    /// the request demands it; then, for a score answer, that the score is a finite number inside the
    /// declared range. A score outside the range is refused, never clamped.
    ///
    /// # Errors
    ///
    /// [`Refusal`] with the code for the first check that failed.
    pub fn judge_answer(&self, answer: &Answer, now: Instant) -> Result<Accepted, Refusal> {
        self.admits(now)?;
        // The answer has to name this request before anything else about it matters: an answer that
        // names another request satisfies this one only by coincidence of shape and range.
        if answer.request() != &self.id {
            return Err(Refusal::AnswerForOtherRequest {
                found: answer.request().text(),
                expected: self.id.text(),
            });
        }
        if answer.respondent() != &self.respondent {
            return Err(Refusal::AnswerNotFromRespondent {
                expected: self.respondent.text(),
                found: answer.respondent().text(),
            });
        }
        if answer.shape() != self.answer.shape() {
            return Err(Refusal::AnswerShapeMismatch {
                declared: answer.shape().name(),
                required: self.answer.shape().name(),
            });
        }
        if answer.text().len() < self.answer.min_bytes() {
            return Err(Refusal::AnswerTooShort {
                required_bytes: self.answer.min_bytes(),
                got_bytes: answer.text().len(),
            });
        }
        self.check_evidence(answer.evidence(), "answer")?;
        if self.answer.requires_evidence() && answer.evidence().is_empty() {
            return Err(Refusal::EvidenceRequired { part: "answer" });
        }
        let score = if self.answer.shape() == AnswerShape::Score {
            let score = answer.score().ok_or(Refusal::MissingScore)?;
            self.check_score(score, "answer")?;
            Some(score)
        } else {
            if answer.score().is_some() {
                return Err(Refusal::UnexpectedScore { part: "answer" });
            }
            None
        };
        Ok(Accepted::new(
            self.id.clone(),
            AcceptedPart::Answer,
            now,
            score,
        ))
    }

    /// Judge a bid at `now`.
    ///
    /// The checks run in a fixed order: the expiry; that the bidder is the request's respondent, so a
    /// request cannot be answered by a party it did not address; the score against the declared rule;
    /// and evidence when the request demands it.
    ///
    /// # Errors
    ///
    /// [`Refusal`] with the code for the first check that failed.
    pub fn judge_bid(&self, bid: &Bid, now: Instant) -> Result<Accepted, Refusal> {
        self.admits(now)?;
        if bid.bidder != self.respondent {
            return Err(Refusal::BidNotFromRespondent {
                expected: self.respondent.text(),
                found: bid.bidder.text(),
            });
        }
        self.check_score(bid.score, "bid")?;
        self.check_evidence(&bid.evidence, "bid")?;
        if self.answer.requires_evidence() && bid.evidence.is_empty() {
            return Err(Refusal::EvidenceRequired { part: "bid" });
        }
        Ok(Accepted::new(
            self.id.clone(),
            AcceptedPart::Bid,
            now,
            Some(bid.score),
        ))
    }

    /// Check the evidence a reply cites: every digest is a content address, and none is cited twice.
    ///
    /// This runs whether or not the request demands evidence. A reply that cites nothing chose not to;
    /// a reply that cites a malformed or repeated digest is a reply whose support does not mean what it
    /// appears to, and that is refused in either case. Two citations of one digest are one piece of
    /// support counted twice, so a duplicate is refused rather than silently collapsed.
    fn check_evidence(&self, evidence: &[Evidence], part: &'static str) -> Result<(), Refusal> {
        let mut seen: Vec<&str> = Vec::with_capacity(evidence.len());
        for cited in evidence {
            if let Some(problem) = cited.problem() {
                return Err(Refusal::MalformedEvidence {
                    part,
                    digest: cited.digest.clone(),
                    problem,
                });
            }
            if seen.contains(&cited.digest.as_str()) {
                return Err(Refusal::DuplicateEvidence {
                    part,
                    digest: cited.digest.clone(),
                });
            }
            seen.push(&cited.digest);
        }
        Ok(())
    }

    /// Check one score against the declared rule.
    fn check_score(&self, score: f64, part: &'static str) -> Result<(), Refusal> {
        if !score.is_finite() {
            return Err(Refusal::ScoreNotFinite { part, score });
        }
        if !self.scoring.admits(score) {
            return Err(Refusal::ScoreOutOfRange {
                part,
                score,
                floor: self.scoring.floor(),
                ceiling: self.scoring.ceiling(),
            });
        }
        Ok(())
    }
}
