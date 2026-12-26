//! Why a request, an answer or a bid was refused, and the one shape an acceptance has.

use std::fmt;

use crate::instant::Instant;
use crate::role::RoleId;

/// Which part of a request an acceptance answered.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AcceptedPart {
    /// An answer.
    Answer,
    /// A bid.
    Bid,
}

impl AcceptedPart {
    /// The part's name: `"answer"` or `"bid"`.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Answer => "answer",
            Self::Bid => "bid",
        }
    }
}

/// An answer or a bid that the request admitted.
///
/// This is the only success value the crate produces, and `Accepted::new` is the only line that
/// builds it. It carries the request it answers, the instant it was judged at, and the score when the
/// request demanded one, so a record of the decision needs nothing else to be checkable.
#[derive(Debug, Clone, PartialEq)]
pub struct Accepted {
    request: RoleId,
    part: AcceptedPart,
    at: Instant,
    score: Option<f64>,
}

impl Accepted {
    /// The one place an acceptance is built. Crate-private: every path to it runs after the whole
    /// request, answer or bid has been checked, so an `Accepted` cannot exist for something that was
    /// not admitted.
    pub(crate) fn new(
        request: RoleId,
        part: AcceptedPart,
        at: Instant,
        score: Option<f64>,
    ) -> Self {
        Self {
            request,
            part,
            at,
            score,
        }
    }

    /// The request that was answered.
    #[must_use]
    pub fn request(&self) -> &RoleId {
        &self.request
    }

    /// Which part of the request this acceptance answers.
    #[must_use]
    pub const fn part(&self) -> AcceptedPart {
        self.part
    }

    /// The instant the request was judged at, carried verbatim.
    #[must_use]
    pub const fn at(&self) -> Instant {
        self.at
    }

    /// The score the request demanded, when it demanded one.
    #[must_use]
    pub const fn score(&self) -> Option<f64> {
        self.score
    }
}

/// Why an answer or a bid was refused.
///
/// Every variant carries a stable [`code`](Self::code). A refusal is a result, never a clamp: a score
/// outside the declared range comes back as a refusal with the range it missed, and nothing in this
/// crate moves a number into a range.
#[derive(Debug, Clone, PartialEq)]
pub enum Refusal {
    /// The judged instant is at or after the request's expiry.
    Expired {
        /// The expiry the request declared.
        expiry: Instant,
        /// The instant it was judged at.
        at: Instant,
    },
    /// The answer declares a different shape from the one the request demanded.
    AnswerShapeMismatch {
        /// The shape the answer declared.
        declared: &'static str,
        /// The shape the request demanded.
        required: &'static str,
    },
    /// The answer carries less text than the request demanded.
    AnswerTooShort {
        /// The least number of bytes the requirement named.
        required_bytes: usize,
        /// How many bytes the answer carried.
        got_bytes: usize,
    },
    /// The request demanded a score and the answer carried none.
    MissingScore,
    /// A verdict or a text answer carried a score, which its shape does not admit.
    UnexpectedScore {
        /// Which part carried it: `"answer"`.
        part: &'static str,
    },
    /// The submission cites nothing while the request demands evidence.
    EvidenceRequired {
        /// Which part was empty: `"answer"` or `"bid"`.
        part: &'static str,
    },
    /// A score is not a finite number.
    ScoreNotFinite {
        /// Which part carried it: `"answer"` or `"bid"`.
        part: &'static str,
        /// The score that was refused.
        score: f64,
    },
    /// A score is outside the range the request declared.
    ScoreOutOfRange {
        /// Which part carried it: `"answer"` or `"bid"`.
        part: &'static str,
        /// The score that was refused.
        score: f64,
        /// The lowest score the rule admits.
        floor: f64,
        /// The highest score the rule admits.
        ceiling: f64,
    },
    /// The bid came from a party that is not the request's respondent.
    BidNotFromRespondent {
        /// The respondent the request addressed.
        expected: String,
        /// The party that bid.
        found: String,
    },
    /// The answer names a different request from the one judging it.
    ///
    /// An answer that does not name its request can be judged by any request whose shape and range it
    /// happens to satisfy, so the same answer would be accepted wherever it was replayed.
    AnswerForOtherRequest {
        /// The request the answer names.
        found: String,
        /// The request doing the judging.
        expected: String,
    },
    /// The answer names an author other than the request's respondent.
    AnswerNotFromRespondent {
        /// The respondent the request addressed.
        expected: String,
        /// The party the answer names as its author.
        found: String,
    },
    /// A cited digest is not a content address.
    MalformedEvidence {
        /// Which part cited it: `"answer"` or `"bid"`.
        part: &'static str,
        /// The digest as it was cited.
        digest: String,
        /// What is wrong with it.
        problem: &'static str,
    },
    /// One digest is cited twice in the same submission.
    DuplicateEvidence {
        /// Which part cited it: `"answer"` or `"bid"`.
        part: &'static str,
        /// The digest cited more than once.
        digest: String,
    },
}

impl Refusal {
    /// A stable code for this refusal.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::Expired { .. } => "expired",
            Self::AnswerShapeMismatch { .. } => "answer_shape_mismatch",
            Self::AnswerTooShort { .. } => "answer_too_short",
            Self::MissingScore => "missing_score",
            Self::UnexpectedScore { .. } => "unexpected_score",
            Self::EvidenceRequired { .. } => "evidence_required",
            Self::ScoreNotFinite { .. } => "score_not_finite",
            Self::ScoreOutOfRange { .. } => "score_out_of_range",
            Self::BidNotFromRespondent { .. } => "bid_not_from_respondent",
            Self::AnswerForOtherRequest { .. } => "answer_for_other_request",
            Self::AnswerNotFromRespondent { .. } => "answer_not_from_respondent",
            Self::MalformedEvidence { .. } => "malformed_evidence",
            Self::DuplicateEvidence { .. } => "duplicate_evidence",
        }
    }
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Expired { expiry, at } => {
                write!(f, "the request expired at {expiry} and was judged at {at}")
            }
            Self::AnswerShapeMismatch { declared, required } => write!(
                f,
                "the answer declares {declared:?} where the request demanded {required:?}"
            ),
            Self::AnswerTooShort {
                required_bytes,
                got_bytes,
            } => write!(
                f,
                "the answer carries {got_bytes} bytes where the request demands at least {required_bytes}"
            ),
            Self::MissingScore => {
                f.write_str("the request demanded a score and the answer carried none")
            }
            Self::UnexpectedScore { part } => {
                write!(f, "a {part} without the score shape carried a score")
            }
            Self::EvidenceRequired { part } => {
                write!(f, "the request demands evidence and the {part} cites none")
            }
            Self::ScoreNotFinite { part, score } => {
                write!(f, "the {part} score {score} is not a finite number")
            }
            Self::ScoreOutOfRange {
                part,
                score,
                floor,
                ceiling,
            } => write!(
                f,
                "the {part} score {score} is outside the declared range {floor}..={ceiling}"
            ),
            Self::BidNotFromRespondent { expected, found } => write!(
                f,
                "the request addressed {expected:?} and the bid came from {found:?}"
            ),
            Self::AnswerForOtherRequest { found, expected } => write!(
                f,
                "the answer names the request {found:?} and it was judged by {expected:?}"
            ),
            Self::AnswerNotFromRespondent { expected, found } => write!(
                f,
                "the request addressed {expected:?} and the answer names {found:?} as its author"
            ),
            Self::MalformedEvidence {
                part,
                digest,
                problem,
            } => write!(f, "the {part} cites {digest:?}, and {problem}"),
            Self::DuplicateEvidence { part, digest } => write!(
                f,
                "the {part} cites {digest:?} more than once, so its support is counted twice"
            ),
        }
    }
}

impl std::error::Error for Refusal {}
