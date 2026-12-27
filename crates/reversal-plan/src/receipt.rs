//! The durable record of one act: who did what, under which scope, and how it went.
//!
//! A receipt is a value here. This crate builds it and renders it; writing it to the log stays with
//! the caller, which appends the rendered bytes to its own file (activity.py, `receipt`, lines
//! 189-193). The field set is the reference's (activity.py, `Receipt`, lines 38-70), with two
//! changes that [gotcha 11](crate#gotchas) and [gotcha 5](crate#gotchas) name: `retention` is
//! optional caller data because the registry it is validated against is the estate's, and `failed`
//! is a list of pairs rather than a mapping because a step recorded twice can fail twice.

use std::fmt;

use crate::instant::Instant;
use crate::json::Json;

/// What was done.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    /// The steps of one recorded run were reversed.
    Rollback,
    /// A tenant's access paths were closed.
    Isolate,
    /// A tenant's access paths were reopened.
    Resume,
}

impl Action {
    /// The receipt's `action` value, which is the reference's own word for the act.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Rollback => "rollback",
            Self::Isolate => "isolate",
            Self::Resume => "isolate.resume",
        }
    }
}

impl fmt::Display for Action {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// How the act went.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// Every planned step was done.
    Ok,
    /// At least one step failed; the detail lists which, and why.
    Partial,
}

impl Outcome {
    /// The receipt's `result` value.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Ok => "ok",
            Self::Partial => "partial",
        }
    }
}

impl fmt::Display for Outcome {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// A retention class and the window it declares.
///
/// Supplied by the caller and never checked here: the reference validates both against a registry of
/// class names (activity.py, `Receipt.__post_init__`, lines 53-56), and that registry is the
/// deployment's vocabulary, not this crate's. A receipt carries the class it was given.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Retention {
    class: String,
    window: String,
}

impl Retention {
    /// A retention class and its window, exactly as the caller declares them.
    #[must_use]
    pub fn new(class: &str, window: &str) -> Self {
        Self {
            class: class.to_owned(),
            window: window.to_owned(),
        }
    }

    /// The class.
    #[must_use]
    pub fn class(&self) -> &str {
        &self.class
    }

    /// The window.
    #[must_use]
    pub fn window(&self) -> &str {
        &self.window
    }
}

/// One planned step that did not succeed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failure {
    step: String,
    reason: String,
}

impl Failure {
    /// A failure for this step, in the caller's words.
    #[must_use]
    pub fn new(step: &str, reason: &str) -> Self {
        Self {
            step: step.to_owned(),
            reason: reason.to_owned(),
        }
    }

    /// The step that failed.
    #[must_use]
    pub fn step(&self) -> &str {
        &self.step
    }

    /// What the caller's adapter said.
    #[must_use]
    pub fn reason(&self) -> &str {
        &self.reason
    }
}

/// What an act did, in the shape its action fixes.
///
/// The reference keeps this in a free-form `detail` mapping whose keys differ per action
/// (isolation.py, lines 89 and 181). Here the shape is total: an action that closes a path also
/// reopens one, and neither of those can be recorded against the other.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Detail {
    /// A reversal: the steps that were reversed, and those that were not.
    Reversal {
        /// The steps that were reversed, in reversal order.
        reversed: Vec<String>,
        /// The steps that failed, in reversal order.
        failed: Vec<Failure>,
    },
    /// An isolation: the paths that were closed, and those that were not.
    Isolation {
        /// The paths that were closed, in declared order.
        closed: Vec<String>,
        /// The paths that failed, plus `store` when the tenant record could not be written.
        failed: Vec<Failure>,
    },
    /// A resume: the paths that were reopened, and those that were not.
    Resume {
        /// The paths that were reopened, in reverse declared order.
        reopened: Vec<String>,
        /// The paths that failed, plus `store` when the tenant record could not be written.
        failed: Vec<Failure>,
    },
}

impl Detail {
    /// The action this detail belongs to, so the two cannot disagree.
    #[must_use]
    pub const fn action(&self) -> Action {
        match self {
            Self::Reversal { .. } => Action::Rollback,
            Self::Isolation { .. } => Action::Isolate,
            Self::Resume { .. } => Action::Resume,
        }
    }

    /// The steps or paths that failed, including a store failure.
    #[must_use]
    pub fn failed(&self) -> &[Failure] {
        match self {
            Self::Reversal { failed, .. }
            | Self::Isolation { failed, .. }
            | Self::Resume { failed, .. } => failed,
        }
    }
}

/// The parts of a receipt, gathered so the constructor stays one argument.
pub(crate) struct Parts {
    pub(crate) at: Instant,
    pub(crate) actor: String,
    pub(crate) activity_ref: String,
    pub(crate) result: Outcome,
    pub(crate) tenant: String,
    pub(crate) systems: Vec<String>,
    pub(crate) reason: Option<String>,
    pub(crate) detail: Detail,
    pub(crate) retention: Option<Retention>,
}

/// A durable record of one act.
#[derive(Debug, Clone, PartialEq)]
pub struct Receipt {
    at: Instant,
    actor: String,
    activity_ref: String,
    result: Outcome,
    tenant: String,
    systems: Vec<String>,
    reason: Option<String>,
    detail: Detail,
    retention: Option<Retention>,
}

impl Receipt {
    pub(crate) fn new(parts: Parts) -> Self {
        Self {
            at: parts.at,
            actor: parts.actor,
            activity_ref: parts.activity_ref,
            result: parts.result,
            tenant: parts.tenant,
            systems: parts.systems,
            reason: parts.reason,
            detail: parts.detail,
            retention: parts.retention,
        }
    }

    /// When the act happened, as the caller supplied it.
    #[must_use]
    pub const fn at(&self) -> Instant {
        self.at
    }

    /// Who did it.
    #[must_use]
    pub fn actor(&self) -> &str {
        &self.actor
    }

    /// What was done.
    #[must_use]
    pub const fn action(&self) -> Action {
        self.detail.action()
    }

    /// The run id or reference the act belongs to.
    ///
    /// A reversal names the run it reversed; an isolation names the caller's reference, or
    /// `isolate:<tenant>`, which is the reference's default (isolation.py, line 85).
    #[must_use]
    pub fn activity_ref(&self) -> &str {
        &self.activity_ref
    }

    /// How it went.
    #[must_use]
    pub const fn result(&self) -> Outcome {
        self.result
    }

    /// The tenant the act was about.
    #[must_use]
    pub fn tenant(&self) -> &str {
        &self.tenant
    }

    /// The steps or access paths the act was planned over, in the order it acted.
    #[must_use]
    pub fn systems(&self) -> &[String] {
        &self.systems
    }

    /// Why the act was taken, when the action requires a reason.
    #[must_use]
    pub fn reason(&self) -> Option<&str> {
        self.reason.as_deref()
    }

    /// What the act did.
    #[must_use]
    pub const fn detail(&self) -> &Detail {
        &self.detail
    }

    /// The retention class, when the caller supplied one.
    #[must_use]
    pub const fn retention(&self) -> Option<&Retention> {
        self.retention.as_ref()
    }

    /// The receipt as one line of JSON, rendered in a declared key order.
    ///
    /// Two receipts built from the same inputs render to the same bytes: the key order is fixed in
    /// this function, every list keeps the order it was built in, and nothing here reads a map, a
    /// clock or an environment. `retention` is the only key that can be absent, and it is absent
    /// only when the caller supplied none.
    #[must_use]
    pub fn render(&self) -> String {
        let mut fields = vec![
            ("at", Json::Number(self.at.seconds())),
            ("actor", Json::Text(self.actor.clone())),
            ("action", Json::Text(self.action().as_str().to_owned())),
            ("activityRef", Json::Text(self.activity_ref.clone())),
            ("result", Json::Text(self.result.as_str().to_owned())),
            (
                "scope",
                Json::Object(vec![
                    ("tenant", Json::Text(self.tenant.clone())),
                    ("systems", strings(&self.systems)),
                ]),
            ),
            (
                "reason",
                match &self.reason {
                    Some(reason) => Json::Text(reason.clone()),
                    None => Json::Null,
                },
            ),
            ("detail", self.detail_json()),
        ];
        if let Some(retention) = &self.retention {
            fields.push((
                "retention",
                Json::Object(vec![
                    ("class", Json::Text(retention.class().to_owned())),
                    ("window", Json::Text(retention.window().to_owned())),
                ]),
            ));
        }
        Json::Object(fields).render()
    }

    fn detail_json(&self) -> Json {
        match &self.detail {
            Detail::Reversal { reversed, failed } => Json::Object(vec![
                ("reversed", strings(reversed)),
                ("failed", failures(failed)),
            ]),
            Detail::Isolation { closed, failed } => Json::Object(vec![
                ("closed", strings(closed)),
                ("failed", failures(failed)),
            ]),
            Detail::Resume { reopened, failed } => Json::Object(vec![
                ("reopened", strings(reopened)),
                ("failed", failures(failed)),
            ]),
        }
    }
}

/// A list of strings as JSON.
fn strings(items: &[String]) -> Json {
    Json::Array(items.iter().map(|item| Json::Text(item.clone())).collect())
}

/// A list of failures as JSON: `{"step": ..., "reason": ...}`, in the order they happened.
fn failures(items: &[Failure]) -> Json {
    Json::Array(
        items
            .iter()
            .map(|failure| {
                Json::Object(vec![
                    ("step", Json::Text(failure.step().to_owned())),
                    ("reason", Json::Text(failure.reason().to_owned())),
                ])
            })
            .collect(),
    )
}
