//! The two modes the gate knows, and how one is read out of configuration text.

use std::fmt;

use crate::config::ConfigError;

/// What a gate is allowed to do.
///
/// [`Mode::Echo`] is the default, and it is the default *structurally*: [`Default`] is derived with
/// `Echo` marked, so no code path can produce an unarmed gate in execute mode. A gate in echo mode
/// renders what it would have done and never asks a [`Runner`](crate::Runner) to do it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Mode {
    /// Withhold: the action is renderable and has no side effect. The default.
    #[default]
    Echo,
    /// Armed: an allowlisted action may be handed to the runner.
    Execute,
}

impl Mode {
    /// The wire form.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Echo => "echo",
            Self::Execute => "execute",
        }
    }

    /// Read a mode from configuration text.
    ///
    /// Surrounding whitespace is not significant and case is ignored, because `Execute` and `execute`
    /// name the same mode and neither is ambiguous. Everything else is refused, including the empty
    /// string: an empty value is how a missing or blanked setting arrives, and a typo in the switch that
    /// arms execution is refused rather than guessed at. Absence of configuration is a different thing
    /// from a bad value, and absence is [`Config::default`](crate::Config::default) -- echo.
    ///
    /// An allowlist entry is read the other way round: padding around one is refused rather than
    /// trimmed (see [`Config::new`](crate::Config::new)), because an entry has to match a tool name
    /// exactly and trimming it would hide a typo behind a name that then matches nothing. One switch has
    /// nothing to be confused with; an entry does.
    ///
    /// # Errors
    ///
    /// [`ConfigError::MalformedMode`] when the text is empty, whitespace only, or names neither mode.
    pub fn parse(text: &str) -> Result<Self, ConfigError> {
        let trimmed = text.trim();
        if trimmed.eq_ignore_ascii_case(Self::Echo.name()) {
            return Ok(Self::Echo);
        }
        if trimmed.eq_ignore_ascii_case(Self::Execute.name()) {
            return Ok(Self::Execute);
        }
        Err(ConfigError::MalformedMode {
            text: text.to_owned(),
        })
    }

    /// Whether this mode is armed.
    ///
    /// Only [`Mode::Execute`] is. The method exists so a caller's own reporting does not spell the
    /// comparison itself, which is where the two-condition contract would drift.
    #[must_use]
    pub const fn is_armed(self) -> bool {
        matches!(self, Self::Execute)
    }
}

impl fmt::Display for Mode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}
