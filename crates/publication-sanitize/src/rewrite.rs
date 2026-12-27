//! The rewrite pass, and the report of what it would change.
//!
//! Rules are applied in the order they were declared, each over the whole text, exactly as the
//! reference's `re.sub` loop did. The report is an artifact in its own right: a reviewer reads what a
//! publish would change before it changes it, per rule and per file.

use std::collections::BTreeMap;

use crate::allow::StageSummary;
use crate::path::TreePath;
use crate::refusal::Refusal;
use crate::rules::RuleSet;
use crate::tree::Tree;

/// One file the rewrite changed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Touched {
    /// The path, in the tree the rewrite produced.
    pub path: TreePath,
    /// How many substitutions landed in it.
    pub substitutions: usize,
}

/// What a rewrite did, counted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RewriteSummary {
    /// Substitutions across every file.
    pub substitutions: usize,
    /// Files that changed.
    pub files_changed: usize,
    /// Substitutions per rule, keyed `kind:pattern`. Rules that never fired are absent.
    pub by_rule: BTreeMap<String, usize>,
    /// The files that changed, in path order.
    pub touched: Vec<Touched>,
}

impl RewriteSummary {
    /// The one-line account of the pass, in the reference's wording.
    #[must_use]
    pub fn summary(&self) -> String {
        format!(
            "sanitized {} file(s), {} substitution(s) across {} rule(s)",
            self.files_changed,
            self.substitutions,
            self.by_rule.len()
        )
    }
}

/// What a whole publication run produced, counted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    /// The allow-list's contribution: what shipped and what stayed behind.
    pub stage: StageSummary,
    /// The rewrite's contribution: what changed, per rule and per file.
    pub rewrite: RewriteSummary,
}

impl Report {
    /// The one-line account of the rewrite, in the reference's wording.
    #[must_use]
    pub fn summary(&self) -> String {
        self.rewrite.summary()
    }
}

/// Apply every rule, in order, to every file.
///
/// The output tree has the same paths as the input: a rewrite changes text, never the shape of the
/// tree, so a rule cannot make a file appear or disappear.
///
/// # Errors
///
/// [`Refusal::UnsupportedVersion`], [`Refusal::NoForbiddenPatterns`] or
/// [`Refusal::ForbiddenWithoutStandIn`] from the rule set, or [`Refusal::UnboundGroup`] for a rule
/// assembled outside [`crate::Rule::new`].
pub fn rewrite(tree: &Tree, rules: &RuleSet) -> Result<(Tree, RewriteSummary), Refusal> {
    rules.validate()?;

    let mut out = Tree::new();
    let mut by_rule: BTreeMap<String, usize> = BTreeMap::new();
    let mut touched: Vec<Touched> = Vec::new();
    let mut substitutions = 0;

    for path in tree.paths() {
        let Some(text) = tree.get(path) else {
            continue;
        };
        let mut current = text.to_owned();
        let mut file_hits = 0;
        for rule in rules.rules() {
            let (next, count) = rule.apply(&current)?;
            if count > 0 {
                *by_rule.entry(rule.key()).or_insert(0) += count;
                file_hits += count;
            }
            current = next;
        }
        if file_hits > 0 {
            touched.push(Touched {
                path: path.clone(),
                substitutions: file_hits,
            });
            substitutions += file_hits;
        }
        out.insert(path.clone(), current);
    }

    Ok((
        out,
        RewriteSummary {
            substitutions,
            files_changed: touched.len(),
            by_rule,
            touched,
        },
    ))
}
