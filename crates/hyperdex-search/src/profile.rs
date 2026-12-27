//! The vocabulary a deployment supplies, and its neutral default.
//!
//! Every word, prefix and table this crate consults lives here as data: the key root, the default
//! domain, the stop-word list, the subject-urn prefix and its kind table, the folder table that
//! names a domain from a path, the node event kind, the command prefix and the command words.
//!
//! [`Profile::default`] is neutral and follows the workspace naming contract (`diverge:<role>:<id>`
//! for the node event kind, `urn:diverge:<kind>:<id>` for a subject urn) and uses `entry` as the
//! key root, so a corpus key reads `entry::spec::lease`. An estate's own root, its own urn prefix
//! and its own folder table arrive through the `with_*` builders at start-up; none of them is
//! compiled in.

use std::collections::{BTreeMap, BTreeSet};

/// The words a query drops before it is scored.
///
/// The list is the reference's (`bot` L64, `STOP`) and is supplied here as the neutral default
/// only; a deployment replaces it with [`Profile::with_stop_words`].
pub const DEFAULT_STOP_WORDS: [&str; 43] = [
    "the", "a", "an", "is", "are", "was", "were", "be", "to", "of", "in", "on", "for", "and", "or",
    "does", "do", "did", "what", "which", "who", "why", "how", "that", "this", "it", "with", "as",
    "at", "by", "from", "not", "no", "i", "you", "we", "my", "our", "can", "could", "should",
    "would", "please",
];

/// The key root the crate shapes keys under when no profile says otherwise.
pub const DEFAULT_KEY_ROOT: &str = "entry";

/// The domain a document is ingested under when no folder table entry names one.
pub const DEFAULT_DOMAIN: &str = "doc";

/// The urn prefix a subject identifier carries when no profile says otherwise.
pub const DEFAULT_URN_PREFIX: &str = "urn:diverge";

/// The node event kind whose contents form a corpus entry, when no profile says otherwise.
pub const DEFAULT_NODE_KIND: &str = "diverge:node:entry";

/// The command prefix a caller's transport delivers, when no profile says otherwise.
pub const DEFAULT_COMMAND_PREFIX: &str = "!find";

/// The command words the crate answers, and the words it delegates.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Commands {
    /// Words that ask for the help text.
    pub help: Vec<String>,
    /// The word that lists every entry.
    pub index: String,
    /// The word that names one entry.
    pub show: String,
    /// The word that shows outbound links and backlinks.
    pub links: String,
    /// Words the crate refuses to answer because the answer needs a store or a message history.
    ///
    /// The reference answered these from a live corpus cache, a transport and a message history.
    /// Here the crate returns [`crate::AnswerError::Reserved`] and the caller routes the command.
    pub reserved: Vec<String>,
}

impl Default for Commands {
    fn default() -> Self {
        Self {
            help: vec!["help".to_string(), "?".to_string()],
            index: "index".to_string(),
            show: "show".to_string(),
            links: "links".to_string(),
            reserved: vec![
                "attest".to_string(),
                "log".to_string(),
                "providers".to_string(),
            ],
        }
    }
}

/// The caller's vocabulary: every string this crate would otherwise hardcode.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Profile {
    key_root: String,
    default_domain: String,
    stop_words: BTreeSet<String>,
    urn_prefix: String,
    urn_kinds: BTreeMap<String, String>,
    folder_domains: BTreeMap<String, String>,
    node_kind: String,
    command_prefix: String,
    commands: Commands,
}

impl Default for Profile {
    fn default() -> Self {
        let stop_words = DEFAULT_STOP_WORDS
            .iter()
            .map(|w| (*w).to_string())
            .collect();
        let urn_kinds = [
            ("task", "story"),
            ("epic", "story"),
            ("spec", "spec"),
            ("research", "research"),
            ("doc", "doc"),
        ]
        .iter()
        .map(|(kind, domain)| ((*kind).to_string(), (*domain).to_string()))
        .collect();
        let folder_domains = [("docs", "doc"), ("notes", "note"), ("specs", "spec")]
            .iter()
            .map(|(folder, domain)| ((*folder).to_string(), (*domain).to_string()))
            .collect();
        Self {
            key_root: DEFAULT_KEY_ROOT.to_string(),
            default_domain: DEFAULT_DOMAIN.to_string(),
            stop_words,
            urn_prefix: DEFAULT_URN_PREFIX.to_string(),
            urn_kinds,
            folder_domains,
            node_kind: DEFAULT_NODE_KIND.to_string(),
            command_prefix: DEFAULT_COMMAND_PREFIX.to_string(),
            commands: Commands::default(),
        }
    }
}

impl Profile {
    /// The profile with a different key root.
    ///
    /// A key is `<root>::<domain>::<slug>`, so a root of `entry` shapes `entry::spec::lease`.
    #[must_use]
    pub fn with_key_root(mut self, root: impl Into<String>) -> Self {
        self.key_root = root.into();
        self
    }

    /// The profile with a different default domain, used when no folder names one.
    #[must_use]
    pub fn with_default_domain(mut self, domain: impl Into<String>) -> Self {
        self.default_domain = domain.into();
        self
    }

    /// The profile with a different stop-word list, replacing the default entirely.
    #[must_use]
    pub fn with_stop_words(mut self, words: impl IntoIterator<Item = String>) -> Self {
        self.stop_words = words.into_iter().collect();
        self
    }

    /// The profile with a different subject-urn prefix.
    #[must_use]
    pub fn with_urn_prefix(mut self, prefix: impl Into<String>) -> Self {
        self.urn_prefix = prefix.into();
        self
    }

    /// The profile with one more urn kind, mapped to the domain its entries live in.
    #[must_use]
    pub fn with_urn_kind(mut self, kind: impl Into<String>, domain: impl Into<String>) -> Self {
        self.urn_kinds.insert(kind.into(), domain.into());
        self
    }

    /// The profile with one more folder, mapped to the domain documents in it are ingested under.
    #[must_use]
    pub fn with_folder_domain(
        mut self,
        folder: impl Into<String>,
        domain: impl Into<String>,
    ) -> Self {
        self.folder_domains.insert(folder.into(), domain.into());
        self
    }

    /// The profile with a different node event kind.
    #[must_use]
    pub fn with_node_kind(mut self, kind: impl Into<String>) -> Self {
        self.node_kind = kind.into();
        self
    }

    /// The profile with a different command prefix.
    #[must_use]
    pub fn with_command_prefix(mut self, prefix: impl Into<String>) -> Self {
        self.command_prefix = prefix.into();
        self
    }

    /// The profile with a different command table.
    #[must_use]
    pub fn with_commands(mut self, commands: Commands) -> Self {
        self.commands = commands;
        self
    }

    /// The key root a corpus key starts with.
    pub fn key_root(&self) -> &str {
        &self.key_root
    }

    /// The domain a document falls back to when no folder names one.
    pub fn default_domain(&self) -> &str {
        &self.default_domain
    }

    /// The stop words a query drops.
    pub fn stop_words(&self) -> &BTreeSet<String> {
        &self.stop_words
    }

    /// Whether one token is a stop word.
    pub fn is_stop_word(&self, token: &str) -> bool {
        self.stop_words.contains(token)
    }

    /// The prefix a subject urn starts with.
    pub fn urn_prefix(&self) -> &str {
        &self.urn_prefix
    }

    /// The urn kind table, mapping a kind to the domain its entries live in.
    pub fn urn_kinds(&self) -> &BTreeMap<String, String> {
        &self.urn_kinds
    }

    /// The domain a urn kind maps to, when it maps to one.
    pub fn urn_domain(&self, kind: &str) -> Option<&str> {
        self.urn_kinds.get(kind).map(String::as_str)
    }

    /// The folder table, mapping a path component to a domain.
    pub fn folder_domains(&self) -> &BTreeMap<String, String> {
        &self.folder_domains
    }

    /// The domain one path component names, when it names one.
    pub fn folder_domain(&self, folder: &str) -> Option<&str> {
        self.folder_domains.get(folder).map(String::as_str)
    }

    /// The node event kind whose contents form a corpus entry.
    pub fn node_kind(&self) -> &str {
        &self.node_kind
    }

    /// The command prefix a transport delivers.
    pub fn command_prefix(&self) -> &str {
        &self.command_prefix
    }

    /// The command words.
    pub fn commands(&self) -> &Commands {
        &self.commands
    }

    /// The full key for one domain and slug: `<root>::<domain>::<slug>`.
    pub fn key_for(&self, domain: &str, slug: &str) -> String {
        format!("{root}::{domain}::{slug}", root = self.key_root)
    }

    /// The prefix every key in one domain starts with: `<root>::<domain>::`.
    pub fn key_prefix_for(&self, domain: &str) -> String {
        format!("{root}::{domain}::", root = self.key_root)
    }
}
