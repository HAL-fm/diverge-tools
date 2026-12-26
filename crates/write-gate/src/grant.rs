//! A grant: one principal, the families it may write, where it may write them, and the branch
//! rules it may route through.

use crate::error::{ConfigError, require, unique};
use crate::scope::Scope;

/// What one grant authorises, as data.
///
/// A grant binds four things at once and is the "under which grant" half of the decision:
///
/// * **who** -- one principal, compared exactly;
/// * **which families** -- the family names it covers, matched against the family an identifier
///   resolved to, so a grant cannot reach a family it does not name;
/// * **where** -- one or more [`Scope`]s, matched on path segment boundaries;
/// * **via which branches** -- the branch rule names it may route through.
///
/// There is no wildcard for a family or a branch rule: a grant names what it covers, so what it
/// covers is a list a reviewer can read. A grant also cannot widen a rule: the rule must declare
/// the family writable through it as well, and the decision needs both.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Grant {
    id: String,
    principal: String,
    families: Vec<String>,
    branches: Vec<String>,
    scopes: Vec<Scope>,
}

impl Grant {
    /// A grant.
    ///
    /// # Errors
    /// [`ConfigError::EmptyField`] or [`ConfigError::Padded`] for a bad id, principal or scope,
    /// [`ConfigError::EmptyList`] for no family, no branch rule or no scope,
    /// [`ConfigError::DuplicateListEntry`] for a repeated family or rule, and
    /// [`ConfigError::InvalidName`] for a scope that is not a subtree.
    pub fn new(
        id: &str,
        principal: &str,
        families: &[&str],
        branches: &[&str],
        scopes: &[&str],
    ) -> Result<Self, ConfigError> {
        let id = require(id, "grant id")?;
        let principal = require(principal, "grant principal")?;
        if families.is_empty() {
            return Err(ConfigError::EmptyList {
                what: "grant families",
            });
        }
        let mut family_names = Vec::new();
        for family in families {
            family_names.push(require(family, "grant family")?.to_owned());
        }
        unique(&family_names, "grant family")?;
        if branches.is_empty() {
            return Err(ConfigError::EmptyList {
                what: "grant branch rules",
            });
        }
        let mut branch_names = Vec::new();
        for rule in branches {
            branch_names.push(require(rule, "grant branch rule")?.to_owned());
        }
        unique(&branch_names, "grant branch rule")?;
        if scopes.is_empty() {
            return Err(ConfigError::EmptyList {
                what: "grant scopes",
            });
        }
        let mut compiled = Vec::new();
        for scope in scopes {
            compiled.push(Scope::parse(scope)?);
        }
        for (index, scope) in compiled.iter().enumerate() {
            if compiled[..index]
                .iter()
                .any(|earlier| earlier.source() == scope.source())
            {
                return Err(ConfigError::DuplicateListEntry {
                    what: "grant scope",
                    entry: scope.source().to_owned(),
                });
            }
        }
        Ok(Self {
            id: id.to_owned(),
            principal: principal.to_owned(),
            families: family_names,
            branches: branch_names,
            scopes: compiled,
        })
    }

    /// The id a request claims this grant by.
    #[must_use]
    pub fn id(&self) -> &str {
        &self.id
    }

    /// The one principal this grant was issued to.
    #[must_use]
    pub fn principal(&self) -> &str {
        &self.principal
    }

    /// The family names this grant covers.
    pub fn families(&self) -> impl Iterator<Item = &str> {
        self.families.iter().map(String::as_str)
    }

    /// The branch rule names this grant may route through.
    pub fn branches(&self) -> impl Iterator<Item = &str> {
        self.branches.iter().map(String::as_str)
    }

    /// The subtrees this grant reaches.
    #[must_use]
    pub fn scopes(&self) -> &[Scope] {
        &self.scopes
    }

    /// Whether this grant covers an identifier family.
    #[must_use]
    pub fn covers_family(&self, family: &str) -> bool {
        self.families.iter().any(|declared| declared == family)
    }

    /// Whether this grant may route through a branch rule.
    #[must_use]
    pub fn covers_branch(&self, rule: &str) -> bool {
        self.branches.iter().any(|declared| declared == rule)
    }

    /// Whether any scope of this grant covers a path, on segment boundaries.
    #[must_use]
    pub fn covers_path(&self, path: &str) -> bool {
        self.scopes.iter().any(|scope| scope.covers(path))
    }
}
