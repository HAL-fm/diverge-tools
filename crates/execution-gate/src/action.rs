//! The planned action: a tool name the gate reads, and input it does not read at all.

/// A planned action.
///
/// The crate interprets `tool` (it is matched exactly against the allowlist) and carries `input` to the
/// [`Runner`](crate::Runner) without looking inside it. Nothing else in here reads either field, which
/// is why an action can be rendered back with no side effect of its own.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Action {
    /// The tool this action would exercise.
    pub tool: String,
    /// The request, opaque to this crate and meaningful only to the runner.
    pub input: String,
}

impl Action {
    /// An action naming `tool`, with `input` for the runner.
    #[must_use]
    pub fn new(tool: impl Into<String>, input: impl Into<String>) -> Self {
        Self {
            tool: tool.into(),
            input: input.into(),
        }
    }

    /// Whether the action names a tool at all. An action whose tool is empty or whitespace only is
    /// refused rather than looked up: it cannot be a member of any allowlist, since allowlist entries
    /// that blank are refused at construction.
    #[must_use]
    pub fn names_a_tool(&self) -> bool {
        !self.tool.trim().is_empty()
    }
}
