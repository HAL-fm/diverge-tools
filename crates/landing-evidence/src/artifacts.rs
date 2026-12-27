//! Which paths in a finished worktree are runtime state rather than work.
//!
//! A run leaves its own litter behind: the context file it was handed, run-scoped state, log files,
//! a bytecode cache, compiled bytecode, the test cache. None of it is the work, and a commit that
//! carries it is a commit a reviewer has to read past.
//!
//! The list is data, because the list is not one list: a landing, a checkpoint and the review gate
//! each leave out a slightly different set, and the differences are stated in the crate documentation
//! and in [`ArtifactRules::default`] and [`ArtifactRules::checkpoint_default`].
//!
//! # How one path is classified
//!
//! A path is an artifact when any of these holds, and no path is an artifact when the rule set is
//! empty:
//!
//! | rule | matches |
//! |---|---|
//! | a declared directory name | that name as any whole component of the path |
//! | a declared file name | the last component, at any depth |
//! | a declared name prefix | the start of the last component |
//! | a declared suffix | the end of the last component |
//!
//! Matching is on components and on the last component only, never on the middle of a name, so a
//! rule for `.log` does not swallow `catalogue.log.md` and a directory rule for a cache does not
//! swallow a file whose name contains the cache's name. An empty entry in a list is ignored rather
//! than matching every path -- a suffix of `""` would otherwise classify the whole tree as runtime
//! state, which is the one mistake in this file that could silently lose a commit.

/// The paths a landing or a checkpoint leaves out of a commit, as declared data.
///
/// [`Default`] is [`ArtifactRules::default_landing`], the widest of the three lists in the wider
/// system; [`ArtifactRules::checkpoint_default`] is the narrower one a checkpoint uses. Start from
/// one of those and add to it with the `with_` methods rather than from [`ArtifactRules::empty`], so
/// a deployment that adds a cache cannot accidentally drop the context file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArtifactRules {
    directories: Vec<String>,
    files: Vec<String>,
    name_prefixes: Vec<String>,
    suffixes: Vec<String>,
}

impl Default for ArtifactRules {
    /// [`ArtifactRules::default_landing`], because the safe default for a list that decides what a
    /// commit leaves out is the list that leaves the most out.
    fn default() -> Self {
        Self::default_landing()
    }
}

impl ArtifactRules {
    /// The landing default: everything a finished run leaves behind that is not work.
    ///
    /// The context file, run-scoped names, log files, bytecode cache directories, compiled bytecode,
    /// and the test cache directory. Compared with the reference this matches the context file, the
    /// run-name prefix and the test cache at any depth rather than only at the root of the tree, and
    /// it matches a bytecode cache as a component anywhere; a context file three directories down is
    /// the same runtime state as one at the root, and the review gate's pattern already matches at any
    /// depth.
    #[must_use]
    pub fn default_landing() -> Self {
        Self {
            directories: vec!["__pycache__".to_owned(), ".pytest_cache".to_owned()],
            files: vec!["CONTEXT.md".to_owned()],
            name_prefixes: vec![".agent-run-".to_owned()],
            suffixes: vec![".log".to_owned(), ".pyc".to_owned()],
        }
    }

    /// The checkpoint default: the context file and log files, and nothing else.
    ///
    /// A checkpoint exists so that a timeout costs a turn and not the edits, so it records as much as
    /// it can: the reference's checkpoint excludes the context file and run-scoped logs and commits
    /// everything else, bytecode caches included. This list keeps that shape and widens the log rule
    /// from run-scoped logs to every log file, because a log file is never an edit. It is narrower
    /// than [`ArtifactRules::default_landing`] in one direction -- a bytecode cache is committed by a
    /// checkpoint -- and that is the reference's behaviour, not an oversight.
    #[must_use]
    pub fn checkpoint_default() -> Self {
        Self {
            directories: Vec::new(),
            files: vec!["CONTEXT.md".to_owned()],
            name_prefixes: Vec::new(),
            suffixes: vec![".log".to_owned()],
        }
    }

    /// A rule set that classifies nothing: every path is work.
    ///
    /// Useful for a worktree that never had a run in it, and for a test that wants to see the plan
    /// without the artifact steps.
    #[must_use]
    pub fn empty() -> Self {
        Self {
            directories: Vec::new(),
            files: Vec::new(),
            name_prefixes: Vec::new(),
            suffixes: Vec::new(),
        }
    }

    /// Add directory names that classify as runtime state at any depth.
    #[must_use]
    pub fn with_directories(mut self, names: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.directories.extend(names.into_iter().map(Into::into));
        self
    }

    /// Add file names that classify as runtime state at any depth.
    #[must_use]
    pub fn with_files(mut self, names: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.files.extend(names.into_iter().map(Into::into));
        self
    }

    /// Add name prefixes that classify as runtime state at any depth.
    #[must_use]
    pub fn with_name_prefixes(
        mut self,
        prefixes: impl IntoIterator<Item = impl Into<String>>,
    ) -> Self {
        self.name_prefixes
            .extend(prefixes.into_iter().map(Into::into));
        self
    }

    /// Add suffixes that classify as runtime state at any depth.
    #[must_use]
    pub fn with_suffixes(mut self, suffixes: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.suffixes.extend(suffixes.into_iter().map(Into::into));
        self
    }

    /// The declared directory names.
    #[must_use]
    pub fn directories(&self) -> &[String] {
        &self.directories
    }

    /// The declared file names.
    #[must_use]
    pub fn files(&self) -> &[String] {
        &self.files
    }

    /// The declared name prefixes.
    #[must_use]
    pub fn name_prefixes(&self) -> &[String] {
        &self.name_prefixes
    }

    /// The declared suffixes.
    #[must_use]
    pub fn suffixes(&self) -> &[String] {
        &self.suffixes
    }

    /// Whether this path is runtime state rather than work.
    ///
    /// A leading `./` and a trailing `/` are both tolerated, because two version-control tools report
    /// the same path two ways and a rule that matched only one of them would leave half the litter in
    /// a commit.
    #[must_use]
    pub fn is_artifact(&self, path: &str) -> bool {
        let path = path.trim_end_matches('/');
        let name = path.rsplit('/').next().unwrap_or("");
        let in_declared_directory = path.split('/').any(|component| {
            !component.is_empty() && self.directories.iter().any(|d| d == component)
        });

        in_declared_directory
            || self
                .files
                .iter()
                .any(|file| !file.is_empty() && file == name)
            || self
                .name_prefixes
                .iter()
                .any(|prefix| !prefix.is_empty() && name.starts_with(prefix.as_str()))
            || self
                .suffixes
                .iter()
                .any(|suffix| !suffix.is_empty() && name.ends_with(suffix.as_str()))
    }
}
