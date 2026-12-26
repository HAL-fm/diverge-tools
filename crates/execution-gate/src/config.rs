//! The validated configuration a gate is built from.
//!
//! Every field is private and the only ways to build a [`Config`] validate: that is what makes "an
//! invalid gate config is a startup error" a property of the type rather than a rule a caller has to
//! remember. There is no constructor that takes a mode or an allowlist without checking it, so a
//! [`Gate`](crate::Gate) cannot exist in a configuration it cannot describe.

use std::collections::BTreeSet;
use std::fmt;

use crate::mode::Mode;

/// The most output an execution carries back, unless a deployment narrows it.
pub const DEFAULT_MAX_OUTPUT_BYTES: usize = 8 * 1024;

/// A gate's configuration, valid by construction.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    mode: Mode,
    allowlist: BTreeSet<String>,
    max_output_bytes: usize,
}

impl Config {
    /// A configuration for `mode` with an allowlist of tool names.
    ///
    /// Entries are a set, not a sequence: a duplicate is the same entry and is not an error. The order
    /// the allowlist reports is sorted, so two configurations that say the same thing are equal and a
    /// record of one reads the same on every run.
    ///
    /// # Errors
    ///
    /// [`ConfigError::EmptyAllowlistEntry`] for an entry that is empty or whitespace only,
    /// [`ConfigError::UnnormalizedAllowlistEntry`] for an entry with padding around it (refused rather
    /// than trimmed, so the gate never has to guess which spelling the operator meant), and
    /// [`ConfigError::ExecuteWithoutAllowlist`] for execute mode with nothing allowlisted, which is a
    /// configuration that contradicts itself: the two conditions could never both hold.
    pub fn new<I, S>(mode: Mode, allowlist: I) -> Result<Self, ConfigError>
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        let mut tools = BTreeSet::new();
        for (index, entry) in allowlist.into_iter().enumerate() {
            let entry = entry.into();
            if entry.trim().is_empty() {
                return Err(ConfigError::EmptyAllowlistEntry { index });
            }
            if entry.trim() != entry {
                return Err(ConfigError::UnnormalizedAllowlistEntry { index, entry });
            }
            tools.insert(entry);
        }
        if mode.is_armed() && tools.is_empty() {
            return Err(ConfigError::ExecuteWithoutAllowlist);
        }
        Ok(Self {
            mode,
            allowlist: tools,
            max_output_bytes: DEFAULT_MAX_OUTPUT_BYTES,
        })
    }

    /// A configuration for execute mode, refusing an empty allowlist as contradictory.
    ///
    /// # Errors
    ///
    /// As [`Config::new`].
    pub fn execute<I, S>(allowlist: I) -> Result<Self, ConfigError>
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        Self::new(Mode::Execute, allowlist)
    }

    /// Read a configuration out of the text a deployment holds its settings in.
    ///
    /// # Errors
    ///
    /// [`ConfigError::MalformedMode`] from [`Mode::parse`], then as [`Config::new`].
    pub fn parse<I, S>(mode: &str, allowlist: I) -> Result<Self, ConfigError>
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        Self::new(Mode::parse(mode)?, allowlist)
    }

    /// The safe default: echo mode, nothing allowlisted, the default output cap.
    ///
    /// This is the configuration a gate has when nobody configured it, and it executes nothing.
    #[must_use]
    pub fn echo() -> Self {
        Self {
            mode: Mode::Echo,
            allowlist: BTreeSet::new(),
            max_output_bytes: DEFAULT_MAX_OUTPUT_BYTES,
        }
    }

    /// The mode this configuration arms.
    #[must_use]
    pub const fn mode(&self) -> Mode {
        self.mode
    }

    /// Whether `tool` is on the allowlist. A match is exact: no prefix, no case folding, no trimming.
    #[must_use]
    pub fn allows(&self, tool: &str) -> bool {
        self.allowlist.contains(tool)
    }

    /// The allowlisted tool names, sorted.
    pub fn allowlist(&self) -> impl Iterator<Item = &str> {
        self.allowlist.iter().map(String::as_str)
    }

    /// The most output bytes one execution carries back.
    #[must_use]
    pub const fn max_output_bytes(&self) -> usize {
        self.max_output_bytes
    }

    /// Carry back a different number of output bytes at most.
    ///
    /// A bound of zero is defined rather than refused: nothing is carried back, and the outcome still
    /// says how much the runner produced and that it was cut. Narrowing the bound is always safe, so
    /// this cannot make an otherwise valid configuration invalid.
    #[must_use]
    pub fn with_max_output_bytes(mut self, bytes: usize) -> Self {
        self.max_output_bytes = bytes;
        self
    }
}

impl Default for Config {
    fn default() -> Self {
        Self::echo()
    }
}

/// Why a configuration was refused at construction.
///
/// Every variant carries a stable [`code`](Self::code). A refusal here means the gate was never built,
/// which is a startup failure rather than a per-call answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConfigError {
    /// The mode text names neither mode, or is empty.
    MalformedMode {
        /// The text that was refused, as it arrived.
        text: String,
    },
    /// An allowlist entry is empty or whitespace only.
    EmptyAllowlistEntry {
        /// Its position in the list that was supplied.
        index: usize,
    },
    /// An allowlist entry carries whitespace around it. Refused rather than trimmed, because a padded
    /// entry is a typo in an arming list and matching it exactly would silently withhold forever.
    UnnormalizedAllowlistEntry {
        /// Its position in the list that was supplied.
        index: usize,
        /// The entry, as it arrived.
        entry: String,
    },
    /// Execute mode was asked for with nothing allowlisted: the two conditions could never both hold.
    ExecuteWithoutAllowlist,
}

impl ConfigError {
    /// A stable code for this refusal.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::MalformedMode { .. } => "malformed_mode",
            Self::EmptyAllowlistEntry { .. } => "empty_allowlist_entry",
            Self::UnnormalizedAllowlistEntry { .. } => "unnormalized_allowlist_entry",
            Self::ExecuteWithoutAllowlist => "execute_without_allowlist",
        }
    }
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MalformedMode { text } => write!(
                f,
                "mode {text:?} is neither {:?} nor {:?}",
                Mode::Echo.name(),
                Mode::Execute.name()
            ),
            Self::EmptyAllowlistEntry { index } => {
                write!(f, "allowlist entry {index} is empty or blank")
            }
            Self::UnnormalizedAllowlistEntry { index, entry } => write!(
                f,
                "allowlist entry {index} ({entry:?}) has whitespace around it"
            ),
            Self::ExecuteWithoutAllowlist => f.write_str(
                "execute mode was asked for with an empty allowlist, which can never execute anything",
            ),
        }
    }
}

impl std::error::Error for ConfigError {}
