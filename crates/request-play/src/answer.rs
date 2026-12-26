//! What a request demands of an answer, and an answer offered against it.

use crate::declaration::DeclarationError;

/// The shape an answer must take.
///
/// Three shapes, deliberately few and deliberately data-free: a shape carries no thresholds of its
/// own, so the only thing an answer is matched against is the requirement, which is on the request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AnswerShape {
    /// A yes or a no.
    Verdict,
    /// A score inside the request's declared scoring range.
    Score,
    /// Prose.
    Text,
}

impl AnswerShape {
    /// The shape's name: `"verdict"`, `"score"` or `"text"`.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Verdict => "verdict",
            Self::Score => "score",
            Self::Text => "text",
        }
    }

    /// Read a declared shape.
    ///
    /// # Errors
    ///
    /// [`DeclarationError`] with code `invalid_answer_shape` for text that names none of the three.
    pub fn parse(text: &str) -> Result<Self, DeclarationError> {
        match text {
            "verdict" => Ok(Self::Verdict),
            "score" => Ok(Self::Score),
            "text" => Ok(Self::Text),
            _ => Err(DeclarationError::new(
                "invalid_answer_shape",
                "an answer shape is \"verdict\", \"score\" or \"text\"",
            )),
        }
    }
}

/// What the requester demands of an answer: a shape, a size, and whether it must cite evidence.
///
/// The requirement always pins something. A requirement of zero bytes that asks for no evidence
/// would accept any answer at all, which is a request with no answer requirement in substance; it is
/// refused where it is declared rather than discovered when an empty answer is accepted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AnswerRequirement {
    shape: AnswerShape,
    min_bytes: usize,
    requires_evidence: bool,
}

impl AnswerRequirement {
    /// A requirement for an answer of `shape`, at least `min_bytes` bytes of text, with evidence
    /// mandatory or not.
    ///
    /// # Errors
    ///
    /// [`DeclarationError`] with code `invalid_answer_requirement` when `min_bytes` is zero: a
    /// requirement that pins nothing is not a requirement.
    pub fn new(
        shape: AnswerShape,
        min_bytes: usize,
        requires_evidence: bool,
    ) -> Result<Self, DeclarationError> {
        if min_bytes == 0 {
            return Err(DeclarationError::new(
                "invalid_answer_requirement",
                "an answer requirement pins at least one byte of text",
            ));
        }
        Ok(Self {
            shape,
            min_bytes,
            requires_evidence,
        })
    }

    /// A verdict of at least `min_bytes` bytes, with evidence mandatory or not.
    ///
    /// # Errors
    ///
    /// As [`AnswerRequirement::new`].
    pub fn verdict(min_bytes: usize, requires_evidence: bool) -> Result<Self, DeclarationError> {
        Self::new(AnswerShape::Verdict, min_bytes, requires_evidence)
    }

    /// A score answer, with evidence mandatory or not.
    ///
    /// # Errors
    ///
    /// As [`AnswerRequirement::new`].
    pub fn score(requires_evidence: bool) -> Result<Self, DeclarationError> {
        Self::new(AnswerShape::Score, 1, requires_evidence)
    }

    /// The shape an answer must take.
    #[must_use]
    pub const fn shape(&self) -> AnswerShape {
        self.shape
    }

    /// The least text an answer must carry, in bytes.
    #[must_use]
    pub const fn min_bytes(&self) -> usize {
        self.min_bytes
    }

    /// Whether an answer must cite at least one piece of evidence.
    #[must_use]
    pub const fn requires_evidence(&self) -> bool {
        self.requires_evidence
    }
}

/// An answer offered against a request.
///
/// The fields are private and set by the constructors, so an answer always carries the shape it
/// declares. Whether that shape and the payload agree -- a score answer with no score, or a verdict
/// carrying one -- is the request's to judge, because the requirement lives on the request.
///
/// An answer also names the request it answers and the party that authored it. Both are bound from the
/// request at construction rather than left implicit: an answer that named nothing could be judged by
/// any request whose shape and range it happened to satisfy, so the same answer would be accepted
/// wherever it was replayed.
#[derive(Debug, Clone, PartialEq)]
pub struct Answer {
    request: crate::RoleId,
    respondent: crate::RoleId,
    shape: AnswerShape,
    text: String,
    score: Option<f64>,
    evidence: Vec<crate::Evidence>,
}

impl Answer {
    /// An answer to `request`, declaring `shape` and carrying `text`, with no score.
    ///
    /// The shape and the payload are separate here because an answer arrives as data: a deployment
    /// reads a shape and an optional score out of a message, and it is exactly that pair that
    /// [`Request::judge_answer`](crate::Request::judge_answer) refuses when they disagree.
    #[must_use]
    pub fn new(request: &crate::Request, shape: AnswerShape, text: impl Into<String>) -> Self {
        Self {
            request: request.id().clone(),
            respondent: request.respondent().clone(),
            shape,
            text: text.into(),
            score: None,
            evidence: Vec::new(),
        }
    }

    /// The same answer, naming `respondent` as its author instead of the request's respondent.
    ///
    /// An answer is supposed to come from the party the request addressed. Keeping a way to say
    /// otherwise is what makes that check testable, and it is the shape a misdirected reply arrives in.
    #[must_use]
    pub fn authored_by(mut self, respondent: crate::RoleId) -> Self {
        self.respondent = respondent;
        self
    }

    /// The request this answer names.
    #[must_use]
    pub fn request(&self) -> &crate::RoleId {
        &self.request
    }

    /// The party this answer names as its author.
    #[must_use]
    pub fn respondent(&self) -> &crate::RoleId {
        &self.respondent
    }

    /// The same answer, carrying `score`.
    #[must_use]
    pub fn with_score(mut self, score: f64) -> Self {
        self.score = Some(score);
        self
    }

    /// A prose answer to `request`.
    #[must_use]
    pub fn prose(request: &crate::Request, text: impl Into<String>) -> Self {
        Self::new(request, AnswerShape::Text, text)
    }

    /// A verdict answer to `request`.
    #[must_use]
    pub fn verdict(request: &crate::Request, text: impl Into<String>) -> Self {
        Self::new(request, AnswerShape::Verdict, text)
    }

    /// A score answer to `request`, carrying the score it declares.
    #[must_use]
    pub fn scored(request: &crate::Request, score: f64, text: impl Into<String>) -> Self {
        Self::new(request, AnswerShape::Score, text).with_score(score)
    }

    /// The same answer, citing `evidence`.
    #[must_use]
    pub fn citing(mut self, evidence: Vec<crate::Evidence>) -> Self {
        self.evidence = evidence;
        self
    }

    /// The shape this answer declares.
    #[must_use]
    pub const fn shape(&self) -> AnswerShape {
        self.shape
    }

    /// The text this answer carries.
    #[must_use]
    pub fn text(&self) -> &str {
        &self.text
    }

    /// The score this answer carries, when it is a score answer.
    #[must_use]
    pub const fn score(&self) -> Option<f64> {
        self.score
    }

    /// What this answer cites.
    #[must_use]
    pub fn evidence(&self) -> &[crate::Evidence] {
        &self.evidence
    }
}
