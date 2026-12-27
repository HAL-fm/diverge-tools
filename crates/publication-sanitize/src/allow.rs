//! The allow-list, and the build that honours it.
//!
//! Publication is a subtraction problem only if someone remembers to subtract. An allow-list turns it
//! into an addition problem: a file that is not named does not ship, however private or embarrassing
//! it turns out to be, and a file added to the private tree after the list was written cannot leak by
//! accident because nothing copies it.
//!
//! That is why [`stage`] never copies a file and then filters it. It resolves the allow-list into the
//! *set of output paths* first, refuses anything ambiguous about that set, and only then reads the
//! content for the paths that set names. A private file that nothing names is not read at all; it is
//! recorded in [`Staged::withheld`] with the reason, which is the evidence that the exclusion happened
//! by design rather than by a filter that forgot a case.

use std::collections::BTreeMap;

use crate::path::TreePath;
use crate::refusal::Refusal;
use crate::rules::SUPPORTED_VERSION;
use crate::tree::Tree;

/// What an allow-list is: the paths that may ship, the paths that may not, and the paths that ship
/// under another name.
///
/// `include` names files and directories; `exclude` removes a file or a directory from what `include`
/// expanded to; `replace` publishes one private file at a different public path. A replacement's
/// source is read whether or not it is listed, because a replacement names both ends explicitly: that
/// is how an internal document is swapped for one written for a reader who has never seen the
/// private tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AllowList {
    version: u32,
    include: Vec<TreePath>,
    replacements: Vec<(TreePath, TreePath)>,
    exclude: Vec<TreePath>,
}

impl Default for AllowList {
    fn default() -> Self {
        Self::new()
    }
}

impl AllowList {
    /// An empty allow-list. It publishes nothing until [`AllowList::include`] names something.
    #[must_use]
    pub fn new() -> Self {
        Self {
            version: SUPPORTED_VERSION,
            include: Vec::new(),
            replacements: Vec::new(),
            exclude: Vec::new(),
        }
    }

    /// Declare the version this allow-list was written for.
    ///
    /// # Errors
    ///
    /// [`Refusal::UnsupportedVersion`] for anything but [`SUPPORTED_VERSION`].
    pub fn with_version(mut self, version: u32) -> Result<Self, Refusal> {
        if version != SUPPORTED_VERSION {
            return Err(Refusal::UnsupportedVersion {
                document: "allow-list",
                version,
            });
        }
        self.version = version;
        Ok(self)
    }

    /// Name a file or a directory that may ship.
    ///
    /// # Errors
    ///
    /// [`Refusal::BadPath`].
    pub fn include(mut self, entry: &str) -> Result<Self, Refusal> {
        self.include.push(TreePath::parse(entry)?);
        Ok(self)
    }

    /// Name a file or a directory that may not ship.
    ///
    /// # Errors
    ///
    /// [`Refusal::BadPath`].
    pub fn exclude(mut self, entry: &str) -> Result<Self, Refusal> {
        self.exclude.push(TreePath::parse(entry)?);
        Ok(self)
    }

    /// Publish the private file at `source` under the public path `target`.
    ///
    /// # Errors
    ///
    /// [`Refusal::BadPath`].
    pub fn replace(mut self, target: &str, source: &str) -> Result<Self, Refusal> {
        self.replacements
            .push((TreePath::parse(target)?, TreePath::parse(source)?));
        Ok(self)
    }

    /// Check that this allow-list can publish something.
    ///
    /// # Errors
    ///
    /// [`Refusal::UnsupportedVersion`] or [`Refusal::EmptyAllowList`].
    pub fn validate(&self) -> Result<(), Refusal> {
        if self.version != SUPPORTED_VERSION {
            return Err(Refusal::UnsupportedVersion {
                document: "allow-list",
                version: self.version,
            });
        }
        if self.include.is_empty() {
            return Err(Refusal::EmptyAllowList);
        }
        Ok(())
    }

    /// The declared version.
    #[must_use]
    pub fn version(&self) -> u32 {
        self.version
    }

    /// The entries that may ship, in the order they were declared.
    #[must_use]
    pub fn includes(&self) -> &[TreePath] {
        &self.include
    }

    /// The entries that may not ship, in the order they were declared.
    #[must_use]
    pub fn exclusions(&self) -> &[TreePath] {
        &self.exclude
    }

    /// The replacements, as `(target, source)`.
    #[must_use]
    pub fn replacements(&self) -> &[(TreePath, TreePath)] {
        &self.replacements
    }

    /// Whether an entry names this path or a directory containing it.
    #[must_use]
    pub fn is_listed(&self, path: &TreePath) -> bool {
        self.include.iter().any(|entry| path.is_within(entry))
    }

    /// Whether an exclusion names this path or a directory containing it.
    #[must_use]
    pub fn is_excluded(&self, path: &TreePath) -> bool {
        self.exclude.iter().any(|entry| path.is_within(entry))
    }

    /// Whether some replacement reads this path.
    #[must_use]
    pub fn is_replacement_source(&self, path: &TreePath) -> bool {
        self.replacements.iter().any(|(_, source)| source == path)
    }
}

/// Why a private file did not ship.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum WithheldReason {
    /// The allow-list does not name the file.
    NotListed,
    /// An exclusion names the file or a directory containing it.
    Excluded,
}

impl WithheldReason {
    /// A stable name for the reason.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::NotListed => "not-listed",
            Self::Excluded => "excluded",
        }
    }
}

/// A private file that did not ship, and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Withheld {
    /// The private path.
    pub path: TreePath,
    /// Why it stayed behind.
    pub reason: WithheldReason,
}

/// The built tree, and the private files it left behind.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Staged {
    tree: Tree,
    withheld: Vec<Withheld>,
}

impl Staged {
    /// The files that will be published.
    #[must_use]
    pub fn tree(&self) -> &Tree {
        &self.tree
    }

    /// The private files that stayed behind, in path order.
    #[must_use]
    pub fn withheld(&self) -> &[Withheld] {
        &self.withheld
    }

    /// Take the built tree.
    #[must_use]
    pub fn into_tree(self) -> Tree {
        self.tree
    }

    /// The counts a report carries for this stage.
    #[must_use]
    pub fn summary(&self) -> StageSummary {
        StageSummary {
            files: self.tree.len(),
            withheld: self.withheld.len(),
        }
    }
}

/// What a stage produced, counted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StageSummary {
    /// Files in the built tree.
    pub files: usize,
    /// Private files that did not ship.
    pub withheld: usize,
}

/// Build the public tree from an allow-list.
///
/// The set of output paths is resolved before any content is read, so an output path claimed twice
/// is refused rather than settled by whichever copy ran last.
///
/// # Errors
///
/// [`Refusal::EmptyAllowList`] or [`Refusal::UnsupportedVersion`] from the allow-list;
/// [`Refusal::EmptyTree`] for a private tree with no files; [`Refusal::MissingInput`] for the first
/// entry, in path order, that names nothing; [`Refusal::ExcludedTarget`] for the first replacement, in
/// path order, whose target is excluded; [`Refusal::DuplicateTarget`] for the first contested output
/// path, in path order; [`Refusal::EmptyPublication`] when the allow-list was honoured and produced
/// nothing.
pub fn stage(private: &Tree, allow: &AllowList) -> Result<Staged, Refusal> {
    allow.validate()?;
    if private.is_empty() {
        return Err(Refusal::EmptyTree { purpose: "stage" });
    }

    // Every named entry must exist. An allow-list that has quietly stopped matching anything is a
    // publication that has quietly stopped including a chapter, so it is refused rather than honoured.
    let mut missing: Vec<TreePath> = Vec::new();
    for entry in allow.includes() {
        if !private.covers(entry) {
            missing.push(entry.clone());
        }
    }
    for (_, source) in allow.replacements() {
        if private.get(source).is_none() {
            missing.push(source.clone());
        }
    }
    missing.sort();
    missing.dedup();
    if let Some(first) = missing.first() {
        return Err(Refusal::MissingInput {
            path: first.to_string(),
        });
    }

    // Resolve the output set: each output path, and the private path it is read from.
    let mut output: BTreeMap<TreePath, TreePath> = BTreeMap::new();
    let mut collisions: Vec<TreePath> = Vec::new();
    let mut excluded_targets: Vec<TreePath> = Vec::new();
    for (target, source) in allow.replacements() {
        if allow.is_excluded(target) {
            excluded_targets.push(target.clone());
            continue;
        }
        if output.insert(target.clone(), source.clone()).is_some() {
            collisions.push(target.clone());
        }
    }

    let mut withheld: Vec<Withheld> = Vec::new();
    for path in private.paths() {
        if allow.is_excluded(path) {
            withheld.push(Withheld {
                path: path.clone(),
                reason: WithheldReason::Excluded,
            });
            continue;
        }
        if allow.is_listed(path) {
            if output.insert(path.clone(), path.clone()).is_some() {
                collisions.push(path.clone());
            }
        } else if !allow.is_replacement_source(path) {
            withheld.push(Withheld {
                path: path.clone(),
                reason: WithheldReason::NotListed,
            });
        }
    }

    // The first refusal a caller sees does not depend on the order the allow-list or the tree was
    // presented in: every candidate list is sorted, and the smallest is the one reported.
    excluded_targets.sort();
    excluded_targets.dedup();
    if let Some(first) = excluded_targets.first() {
        return Err(Refusal::ExcludedTarget {
            path: first.to_string(),
        });
    }
    collisions.sort();
    collisions.dedup();
    if let Some(first) = collisions.first() {
        return Err(Refusal::DuplicateTarget {
            path: first.to_string(),
        });
    }

    let mut tree = Tree::new();
    for (target, source) in &output {
        let content = private.get(source).ok_or_else(|| Refusal::MissingInput {
            path: source.to_string(),
        })?;
        tree.insert(target.clone(), content.to_owned());
    }

    if tree.is_empty() {
        return Err(Refusal::EmptyPublication);
    }
    Ok(Staged { tree, withheld })
}
