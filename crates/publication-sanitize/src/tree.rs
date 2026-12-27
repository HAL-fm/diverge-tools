//! The tree, as data.
//!
//! A publication is decided on a map of path to text, so a test needs no filesystem, an operator can
//! replay a decision from a fixture, and the crate holds no ambient authority over anything. The
//! ordering of the map is the path order, which is where the crate's determinism starts.

use std::collections::BTreeMap;

use crate::path::TreePath;
use crate::refusal::Refusal;

/// A tree of text files, keyed and ordered by path.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Tree {
    files: BTreeMap<TreePath, String>,
}

impl Tree {
    /// An empty tree.
    #[must_use]
    pub fn new() -> Self {
        Self {
            files: BTreeMap::new(),
        }
    }

    /// A tree from `(path, text)` pairs.
    ///
    /// The pairs may arrive in any order: the map orders them, so two callers who present the same
    /// files differently get the same [`Tree`], the same report and the same findings.
    ///
    /// # Errors
    ///
    /// [`Refusal::BadPath`] for the first pair, in the order presented, whose path is not a path this
    /// crate carries.
    pub fn from_files<I, P, C>(entries: I) -> Result<Self, Refusal>
    where
        I: IntoIterator<Item = (P, C)>,
        P: AsRef<str>,
        C: Into<String>,
    {
        let mut tree = Self::new();
        for (path, content) in entries {
            tree.insert_file(path.as_ref(), content)?;
        }
        Ok(tree)
    }

    /// Add a file, replacing any file already at that path.
    pub fn insert(&mut self, path: TreePath, content: impl Into<String>) {
        self.files.insert(path, content.into());
    }

    /// Add a file from text, validating the path.
    ///
    /// # Errors
    ///
    /// [`Refusal::BadPath`] when the path is not one this crate carries.
    pub fn insert_file(&mut self, path: &str, content: impl Into<String>) -> Result<(), Refusal> {
        self.insert(TreePath::parse(path)?, content);
        Ok(())
    }

    /// Add a file and hand back whatever was there before.
    pub fn replace(&mut self, path: TreePath, content: impl Into<String>) -> Option<String> {
        self.files.insert(path, content.into())
    }

    /// The text at a path.
    #[must_use]
    pub fn get(&self, path: &TreePath) -> Option<&str> {
        self.files.get(path).map(String::as_str)
    }

    /// Every path, in order.
    pub fn paths(&self) -> impl Iterator<Item = &TreePath> {
        self.files.keys()
    }

    /// Whether this tree holds the entry itself or a file below it.
    #[must_use]
    pub fn covers(&self, entry: &TreePath) -> bool {
        self.files.keys().any(|path| path.is_within(entry))
    }

    /// How many files the tree holds.
    #[must_use]
    pub fn len(&self) -> usize {
        self.files.len()
    }

    /// Whether the tree holds no files.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }
}

/// Where a private tree comes from.
///
/// The decision never needs this trait: [`crate::stage`], [`crate::rewrite`] and [`crate::verify`]
/// all take a [`Tree`]. It exists only so that a caller reading a tree off a disk, a store or an
/// archive can hand the result in without this crate growing a filesystem, a clock or a socket. A
/// source that cannot produce a tree refuses; it does not return an empty one, because an empty tree
/// reads as "nothing to publish" and a failure reads as a failure.
pub trait TreeSource {
    /// Load the tree.
    ///
    /// # Errors
    ///
    /// Whatever the source could not read, as a refusal it can name.
    fn load(&self) -> Result<Tree, Refusal>;
}

/// A tree already in memory is its own source. This is the implementation the tests use, and the only
/// one this crate ships.
impl TreeSource for Tree {
    fn load(&self) -> Result<Tree, Refusal> {
        Ok(self.clone())
    }
}
