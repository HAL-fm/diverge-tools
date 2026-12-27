//! The no-follow invariant as an allow-list: a declared read passes, everything else is refused.
//!
//! A watched target is never followed, subscribed to or written to. The reference enforced that
//! with a denylist of four action names - follow, send a follow activity, subscribe a webhook, add a
//! contact - and allowed everything else, so `post`, `like`, `reply`, `follow ` with a trailing
//! space, `FOLLOW` before the detail it folded, or any name nobody had thought of yet passed
//! straight through. A denylist is a list of the mistakes somebody already made.
//!
//! This module inverts it. [`Action`] declares the two actions that are reads, and [`check`] refuses
//! every other name with a stable [`Refusal::code`]. There is no fourth list to keep current: an
//! action this crate has not declared is not a read, and a read is the only thing a shadow target
//! permits.
//!
//! # The declared actions
//!
//! | name | what it does |
//! |---|---|
//! | `read-public` | a caller's fetcher reads a public payload from the target's own endpoint |
//! | `ingest` | this crate maps payloads a caller already read into records |
//!
//! Both are reads. Both are the whole of what a target is for.
//!
//! # Case, whitespace, and why the rule is stated here
//!
//! A name is compared after ASCII lower-casing and nothing else. `Ingest` and `INGEST` are the
//! action `ingest`; ` ingest` and `ingest ` are not, because surrounding whitespace is part of a
//! name and this crate does not trim one to make it match. Trimming is how a denylist is defeated,
//! so it is the *undeclared* path that catches the padded spelling: it is refused, not repaired.
//!
//! # Refusal codes
//!
//! | code | meaning |
//! |---|---|
//! | `empty_action` | the action name is empty or nothing but whitespace |
//! | `action_not_declared` | the name is not one of the declared reads |
//!
//! A refusal is a value, not an exception: a caller decides whether to log it, return it, or stop.

use std::fmt;

/// An action a caller may take against a target.
///
/// The enum is the allow-list, so a caller that can only construct a declared [`Action`] cannot even
/// name a write. [`check`] is for the boundary where the action arrives as text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Action {
    /// Read a public payload from the target's own endpoint. No follow edge, no subscription.
    ReadPublic,
    /// Map payloads the caller already read into records. Reads its argument and returns a value.
    Ingest,
}

impl Action {
    /// Every declared action, in the order this crate lists them.
    pub const ALL: [Self; 2] = [Self::ReadPublic, Self::Ingest];

    /// The action's name, as [`check`] accepts it.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::ReadPublic => "read-public",
            Self::Ingest => "ingest",
        }
    }

    /// The action a name declares, or `None`.
    ///
    /// The name is ASCII case-folded before it is compared and is otherwise taken as written:
    /// surrounding whitespace is significant, so ` ingest` is not `ingest`.
    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|action| action.name().eq_ignore_ascii_case(name))
    }

    /// Whether this action writes to the target. Always `false`: no variant writes.
    #[must_use]
    pub const fn is_write(self) -> bool {
        false
    }
}

impl fmt::Display for Action {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.name())
    }
}

/// A refusal: the action name that was offered, and the stable code that says why it was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refusal {
    action: String,
    code: &'static str,
}

impl Refusal {
    /// The name that was refused, as it was offered.
    #[must_use]
    pub fn action(&self) -> &str {
        &self.action
    }

    /// The stable code: `empty_action` or `action_not_declared`.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        self.code
    }
}

impl fmt::Display for Refusal {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "{}: '{}' is not a declared read action; a watched target is never followed, \
             subscribed to or written to",
            self.code, self.action
        )
    }
}

impl std::error::Error for Refusal {}

/// Check one action name against the allow-list.
///
/// # Errors
///
/// [`Refusal`] for every name that is not a declared read, with `empty_action` for an empty name and
/// `action_not_declared` for anything else, including a write, a near miss and a padded spelling.
pub fn check(name: &str) -> Result<Action, Refusal> {
    if let Some(action) = Action::parse(name) {
        return Ok(action);
    }
    let code = if name.trim().is_empty() {
        "empty_action"
    } else {
        "action_not_declared"
    };
    Err(Refusal {
        action: name.to_owned(),
        code,
    })
}
