//! Versioned questions, as data.
//!
//! The questions live in a document, not in code, so wording changes without a code change and the
//! `questions_version` recorded on every decision refers to something a reader can fetch. Validation is
//! deliberately strict and always fatal: a question set that cannot be trusted to be a question set is
//! a configuration error, and a gate that guessed at it would be calibrating thresholds against
//! questions nobody wrote.
//!
//! The rules are the reference's, ported one for one.

use std::collections::BTreeMap;

use regex::Regex;
use serde_json::{Map, Value as Json, json};

/// The hard option limit of the question API.
pub const MAX_CHOICE_OPTIONS: usize = 255;

/// The kinds of question a gate may ask.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// Pick one of a named set.
    Choice,
    /// A position on an ordered scale.
    Score,
    /// A yes/no judgement, optionally weighted.
    Noul,
}

impl Kind {
    /// The wire form.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Choice => "choice",
            Self::Score => "score",
            Self::Noul => "noul",
        }
    }

    /// Parse the wire form.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        [Self::Choice, Self::Score, Self::Noul]
            .into_iter()
            .find(|kind| kind.as_str() == text)
    }
}

/// One question.
#[derive(Debug, Clone, PartialEq)]
pub struct Question {
    /// What kind of answer it takes.
    pub kind: Kind,
    /// The whole question, in words. Question ids are not sent to the model, so anything the model must
    /// know has to be here.
    pub instructions: String,
    /// Options (choice), an ordered scale (score), or the two outcomes (yes/no).
    pub criteria: Json,
    /// The option that means "none of these", for a choice.
    pub no_match_option: Option<String>,
    /// Why the question exists. Ours, not the service's: it is not sent.
    pub purpose: Option<String>,
}

/// A versioned set of questions.
#[derive(Debug, Clone, PartialEq)]
pub struct QuestionSet {
    /// The version a decision records.
    pub version: String,
    /// The model the set was calibrated against, when it names one.
    pub model: Option<String>,
    /// The questions, by id.
    pub questions: BTreeMap<String, Question>,
}

/// Why a question set is unusable.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuestionError {
    /// What is wrong, and where.
    pub detail: String,
}

impl QuestionError {
    fn new(detail: impl Into<String>) -> Self {
        Self {
            detail: detail.into(),
        }
    }
}

impl std::fmt::Display for QuestionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.detail)
    }
}

impl std::error::Error for QuestionError {}

impl QuestionSet {
    /// Load and validate a question set.
    ///
    /// # Errors
    /// [`QuestionError`] for any structural defect: no version, an alias model, no questions, a question
    /// with no instructions, a choice with no options or no "none of these", too many options, a yes/no
    /// question whose optional criteria are not exactly `true` and `false`, or an id that appears in its
    /// own text.
    pub fn from_json(raw: &Json) -> Result<Self, QuestionError> {
        let object = raw
            .as_object()
            .ok_or_else(|| QuestionError::new("the question set is not a mapping"))?;
        let version = match object.get("version") {
            Some(Json::String(version)) if !version.trim().is_empty() => version.clone(),
            _ => return Err(QuestionError::new("the question set has no `version`")),
        };
        let model = match object.get("model") {
            Some(Json::String(model)) => {
                if model.ends_with("-latest") {
                    return Err(QuestionError::new(
                        "`model` must pin a version, not an alias: a moving model invalidates calibrated thresholds",
                    ));
                }
                Some(model.clone())
            }
            Some(Json::Null) | None => None,
            Some(_) => return Err(QuestionError::new("`model` is not a string")),
        };
        let questions = match object.get("questions") {
            Some(Json::Object(questions)) if !questions.is_empty() => questions.clone(),
            Some(Json::Object(_)) => {
                return Err(QuestionError::new(
                    "the question set has no `questions` mapping",
                ));
            }
            Some(_) => return Err(QuestionError::new("`questions` is not a mapping")),
            None => {
                return Err(QuestionError::new(
                    "the question set has no `questions` mapping",
                ));
            }
        };

        let mut parsed = BTreeMap::new();
        for (id, raw) in &questions {
            parsed.insert(id.clone(), question(id, raw)?);
        }
        Ok(Self {
            version,
            model,
            questions: parsed,
        })
    }

    /// The questions in the shape the service takes: type, instructions and criteria, and nothing else.
    ///
    /// Ids and purposes are deliberately dropped. The reference made the same point in its validation:
    /// an id is not sent to the model, so a question that refers to its own id is asking the model to
    /// answer something it cannot see.
    #[must_use]
    pub fn to_request_json(&self) -> Json {
        let mut out = Map::new();
        for (id, question) in &self.questions {
            let mut entry = Map::new();
            entry.insert("type".to_owned(), json!(question.kind.as_str()));
            entry.insert("instructions".to_owned(), json!(question.instructions));
            if question.criteria != Json::Null {
                entry.insert("criteria".to_owned(), question.criteria.clone());
            }
            out.insert(id.clone(), Json::Object(entry));
        }
        Json::Object(out)
    }

    /// The ids a gate needs before it can judge at all.
    #[must_use]
    pub fn misses(&self, required: &[&str]) -> Vec<String> {
        required
            .iter()
            .filter(|id| !self.questions.contains_key(**id))
            .map(|id| (*id).to_owned())
            .collect()
    }
}

fn question(id: &str, raw: &Json) -> Result<Question, QuestionError> {
    let where_ = format!("question '{id}'");
    let object = raw
        .as_object()
        .ok_or_else(|| QuestionError::new(format!("{where_} is not a mapping")))?;
    let kind_text = match object.get("type") {
        Some(Json::String(text)) => text.clone(),
        _ => return Err(QuestionError::new(format!("{where_} has no `type`"))),
    };
    let kind = Kind::parse(&kind_text).ok_or_else(|| {
        QuestionError::new(format!(
            "{where_} has unknown type '{kind_text}'; expected one of choice, score, noul"
        ))
    })?;
    let instructions = match object.get("instructions") {
        Some(Json::String(text)) if !text.trim().is_empty() => text.clone(),
        _ => {
            return Err(QuestionError::new(format!(
                "{where_} has no `instructions` — ids are not sent to the model, so the whole question must live in the instructions text"
            )));
        }
    };
    let criteria = object.get("criteria").cloned().unwrap_or(Json::Null);
    let no_match_option = match object.get("no_match_option") {
        Some(Json::String(option)) => Some(option.clone()),
        Some(Json::Null) | None => None,
        Some(_) => {
            return Err(QuestionError::new(format!(
                "{where_} has a `no_match_option` that is not a string"
            )));
        }
    };
    let purpose = match object.get("purpose") {
        Some(Json::String(text)) => Some(text.clone()),
        _ => None,
    };

    match kind {
        Kind::Choice => {
            let options = criteria.as_object().ok_or_else(|| {
                QuestionError::new(format!("{where_} is a choice with no `criteria`"))
            })?;
            if options.is_empty() {
                return Err(QuestionError::new(format!(
                    "{where_} is a choice with no `criteria`"
                )));
            }
            if options.len() > MAX_CHOICE_OPTIONS {
                return Err(QuestionError::new(format!(
                    "{where_} declares {} options; the service rejects more than {MAX_CHOICE_OPTIONS}",
                    options.len()
                )));
            }
            let no_match = no_match_option.as_deref().ok_or_else(|| {
                QuestionError::new(format!(
                    "{where_} is a choice with no `no_match_option`; an unmatched input still lands somewhere, so name the option that means 'none of these'"
                ))
            })?;
            if !options.contains_key(no_match) {
                return Err(QuestionError::new(format!(
                    "{where_} declares no_match_option '{no_match}', which is not one of its criteria"
                )));
            }
        }
        Kind::Score => {
            let levels = criteria.as_array().ok_or_else(|| {
                QuestionError::new(format!(
                    "{where_} is a score whose `criteria` must be an ordered list"
                ))
            })?;
            if levels.is_empty() {
                return Err(QuestionError::new(format!(
                    "{where_} is a score whose `criteria` must be an ordered list"
                )));
            }
            if levels.len() > MAX_CHOICE_OPTIONS {
                return Err(QuestionError::new(format!(
                    "{where_} declares {} levels; max is {MAX_CHOICE_OPTIONS}",
                    levels.len()
                )));
            }
        }
        Kind::Noul => {
            if criteria != Json::Null {
                let map = criteria.as_object().ok_or_else(|| {
                    QuestionError::new(format!(
                        "{where_} is a yes/no question whose optional `criteria` must be a mapping"
                    ))
                })?;
                let names: Vec<&str> = map.keys().map(String::as_str).collect();
                if names.len() != 2 || !names.contains(&"true") || !names.contains(&"false") {
                    return Err(QuestionError::new(format!(
                        "{where_} is a yes/no question whose optional `criteria` must have exactly the keys 'true' and 'false'"
                    )));
                }
            }
        }
    }

    // The question must stand alone: an id in its own text tells the model to use something it never
    // sees.
    let haystack = format!(
        "{}\n{}",
        instructions,
        serde_json::to_string_pretty(&criteria).unwrap_or_default()
    );
    let pattern = Regex::new(&format!(r"\b{}\b", regex::escape(id)))
        .map_err(|error| QuestionError::new(format!("question '{id}': {error}")))?;
    if pattern.is_match(&haystack) {
        return Err(QuestionError::new(format!(
            "{where_} mentions its own id inside instructions or criteria; ids are not sent to the model, so this text is meaningless to it"
        )));
    }

    Ok(Question {
        kind,
        instructions,
        criteria,
        no_match_option,
        purpose,
    })
}
