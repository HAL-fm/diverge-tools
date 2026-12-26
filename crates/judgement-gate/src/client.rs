//! The judgement client, as a seam.
//!
//! The crate never makes a network call. A deployment supplies a [`JudgeClient`]; the tests supply a
//! stub; and the gate's every failure mode is reachable without one, because the error taxonomy is
//! explicit rather than inferred from an exception's class name.

use std::collections::BTreeMap;

use serde_json::{Map, Value as Json, json};

/// One answer to one question.
#[derive(Debug, Clone, PartialEq)]
pub enum Answer {
    /// A choice, with the distribution the model reported.
    Choice {
        /// The option chosen.
        choice: String,
        /// The model's confidence in it, when the client reports one.
        confidence: Option<f64>,
        /// The full distribution over the choice's options.
        probabilities: BTreeMap<String, f64>,
    },
    /// A score on an ordered scale.
    Score {
        /// The score, when the client reports one.
        score: Option<f64>,
    },
    /// A yes/no/degree answer.
    Noul {
        /// The value, when the client reports one.
        noul: Option<f64>,
    },
}

impl Answer {
    /// Read an answer from JSON, by shape.
    ///
    /// `None` means the object is not an answer at all — an empty object, or a distribution with no
    /// stated outcome — which the gate treats as a missing answer rather than as a zero.
    #[must_use]
    pub fn from_json(value: &Json) -> Option<Self> {
        let object = value.as_object()?;
        if let Some(Json::String(choice)) = object.get("choice") {
            let probabilities = object
                .get("probabilities")
                .and_then(Json::as_object)
                .map(|map| {
                    map.iter()
                        .filter_map(|(key, value)| value.as_f64().map(|score| (key.clone(), score)))
                        .collect()
                })
                .unwrap_or_default();
            return Some(Self::Choice {
                choice: choice.clone(),
                confidence: object.get("confidence").and_then(Json::as_f64),
                probabilities,
            });
        }
        if let Some(score) = object.get("score") {
            return Some(Self::Score {
                score: score.as_f64(),
            });
        }
        if let Some(noul) = object.get("noul") {
            return Some(Self::Noul {
                noul: noul.as_f64(),
            });
        }
        None
    }

    /// The chosen option, for a choice answer.
    #[must_use]
    pub fn choice(&self) -> Option<&str> {
        match self {
            Self::Choice { choice, .. } => Some(choice.as_str()),
            Self::Score { .. } | Self::Noul { .. } => None,
        }
    }

    /// The distribution, for a choice answer.
    #[must_use]
    pub fn probabilities(&self) -> BTreeMap<String, f64> {
        match self {
            Self::Choice { probabilities, .. } => probabilities.clone(),
            Self::Score { .. } | Self::Noul { .. } => BTreeMap::new(),
        }
    }

    /// The model's confidence, where the client reports one on a choice.
    ///
    /// A yes/no answer carries no confidence field, and none is invented here: the reference read one by
    /// attribute presence and this reads one by shape, and neither manufactures a number.
    #[must_use]
    pub fn confidence(&self) -> Option<f64> {
        match self {
            Self::Choice { confidence, .. } => *confidence,
            Self::Score { .. } | Self::Noul { .. } => None,
        }
    }

    /// The numeric answer, for a yes/no answer.
    #[must_use]
    pub fn noul(&self) -> Option<f64> {
        match self {
            Self::Noul { noul } => *noul,
            Self::Score { score } => *score,
            Self::Choice { .. } => None,
        }
    }

    /// The answer as the ledger records it.
    #[must_use]
    pub fn to_json(&self) -> Json {
        match self {
            Self::Choice {
                choice,
                confidence,
                probabilities,
            } => {
                let mut map = Map::new();
                map.insert("choice".to_owned(), json!(choice));
                if let Some(confidence) = confidence {
                    map.insert("confidence".to_owned(), json!(confidence));
                }
                if !probabilities.is_empty() {
                    map.insert("probabilities".to_owned(), json!(probabilities));
                }
                Json::Object(map)
            }
            Self::Score { score } => {
                let mut map = Map::new();
                map.insert("score".to_owned(), score.map_or(Json::Null, |s| json!(s)));
                Json::Object(map)
            }
            Self::Noul { noul } => {
                let mut map = Map::new();
                map.insert("noul".to_owned(), noul.map_or(Json::Null, |n| json!(n)));
                Json::Object(map)
            }
        }
    }
}

/// Token usage, where the client reports it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Usage {
    /// Tokens in the request.
    pub input_tokens: Option<u64>,
    /// Tokens in the response.
    pub output_tokens: Option<u64>,
}

impl Usage {
    /// Usage as the ledger records it.
    #[must_use]
    pub fn to_json(&self) -> Json {
        json!({
            "input_tokens": self.input_tokens,
            "output_tokens": self.output_tokens,
        })
    }
}

/// What the gate asks the client.
#[derive(Debug, Clone, PartialEq)]
pub struct JudgeRequest {
    /// The derived state: the only thing about the event the client sees.
    pub state: Json,
    /// The questions, in the model-facing shape (no ids, no purposes).
    pub questions: Json,
    /// The pinned model version.
    pub model: String,
}

/// What the client answers.
#[derive(Debug, Clone, PartialEq)]
pub struct JudgeResponse {
    /// Answers by question id.
    pub answers: BTreeMap<String, Answer>,
    /// The model version the client actually used, when it says.
    pub model: Option<String>,
    /// Token usage, when it says.
    pub usage: Usage,
}

/// Why a judgement could not be obtained.
///
/// The reference classified by an exception's class name (`"Timeout" in name`). A typed error is the
/// same information without the string matching, and it makes "an unclassified failure is
/// `DecisionUnavailable`" a property of the type rather than of a `else` branch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JudgeError {
    /// The client gave up waiting.
    Timeout,
    /// The client could not reach the service.
    Connection,
    /// The service refused the request for rate.
    RateLimited,
    /// The service refused the credentials.
    Authentication,
    /// The request was malformed.
    BadRequest,
    /// The service returned an error it did not classify.
    Service {
        /// What it said.
        message: String,
        /// The request id it quoted, for support.
        request_id: Option<String>,
    },
    /// Anything else the client raised.
    Other {
        /// What it said.
        message: String,
        /// The request id it quoted, for support.
        request_id: Option<String>,
    },
}

impl JudgeError {
    /// The request id, when the failure carried one.
    ///
    /// Copied off the error, never invented: a decision that names a request the service never issued is
    /// worse than one that names none.
    #[must_use]
    pub fn request_id(&self) -> Option<&str> {
        match self {
            Self::Service { request_id, .. } | Self::Other { request_id, .. } => {
                request_id.as_deref()
            }
            Self::Timeout
            | Self::Connection
            | Self::RateLimited
            | Self::Authentication
            | Self::BadRequest => None,
        }
    }

    /// What it said, for the decision's summary.
    #[must_use]
    pub fn detail(&self) -> String {
        match self {
            Self::Timeout => "Timeout".to_owned(),
            Self::Connection => "Connection".to_owned(),
            Self::RateLimited => "RateLimited".to_owned(),
            Self::Authentication => "Authentication".to_owned(),
            Self::BadRequest => "BadRequest".to_owned(),
            Self::Service { message, .. } | Self::Other { message, .. } => message.clone(),
        }
    }
}

/// A judgement service.
///
/// Implemented by the deployment, stubbed by the tests. Nothing in this crate opens a socket, reads an
/// environment variable, or knows the service's address.
pub trait JudgeClient: Send + Sync {
    /// Ask the questions about one state.
    ///
    /// # Errors
    /// Any failure, classified. Every error makes the gate decline; none of them can produce an action.
    fn judge(&self, request: &JudgeRequest) -> Result<JudgeResponse, JudgeError>;
}
