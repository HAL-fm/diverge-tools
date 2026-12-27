//! The run mode a record names, checked against the two modes that exist.

use crate::refusal::{Code, Refusal};

/// Which mode was in force when the proposal was recorded.
///
/// The reference records whatever string it was handed (`process`, line 126), so a record can name
/// a mode that no code path implements and cannot be audited against one. This type accepts exactly
/// the two modes the reference's executor declares (`MODES`, executor.py line 33) and refuses
/// anything else, which is gotcha 6.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum RunMode {
    /// Nothing is executed: every call is an echo of the command that would have run.
    EchoOnly,
    /// Execution is armed; whether a particular tool may run is the gate's decision, not this one.
    Execute,
}

impl RunMode {
    /// The wire form, as the reference spells it.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            RunMode::EchoOnly => "echo-only",
            RunMode::Execute => "execute",
        }
    }

    /// Read a mode, refusing anything that is not one of the two.
    pub fn parse(text: &str) -> Result<Self, Refusal> {
        match text {
            "echo-only" => Ok(RunMode::EchoOnly),
            "execute" => Ok(RunMode::Execute),
            other => Err(Refusal::new(
                Code::UnknownRunMode,
                format!("run mode {other:?} is not one of echo-only, execute"),
            )),
        }
    }

    /// Every mode a record can name, in wire order.
    #[must_use]
    pub fn all() -> [RunMode; 2] {
        [RunMode::EchoOnly, RunMode::Execute]
    }
}

impl Default for RunMode {
    /// Echo-only: the mode in which nothing is executed.
    fn default() -> Self {
        RunMode::EchoOnly
    }
}

impl std::fmt::Display for RunMode {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(self.as_str())
    }
}
