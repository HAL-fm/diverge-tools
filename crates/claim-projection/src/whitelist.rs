//! The whitelist: the names an output is allowed to carry, declared as data.
//!
//! A [`Whitelist`] is a set of groups, and within each group the attributes that may appear. Nothing
//! in this crate knows a group or an attribute; a deployment declares its own, and until it does the
//! projection has no opinion about what an output should hold.
//!
//! The whitelist is the iterable the projection walks. That is the whole of the mechanism behind
//! "never copied in the first place": the loop that builds the output is a loop over the declared
//! qualifiers, so an attribute no group declared is not reached, compared, blanked or removed. It is
//! never read.
//!
//! # Fail closed
//!
//! A declaration that cannot be read unambiguously is refused rather than repaired:
//!
//! - a whitelist that declares no groups is [`Refusal::InvalidWhitelist`], because it would project
//!   nothing and a projection that always comes back empty is a configuration mistake wearing the
//!   output's clothes;
//! - a group that declares no attributes is refused for the same reason, one level down;
//! - a group declared twice is refused, because the whitelist would not say which declaration
//!   applies;
//! - an attribute declared twice under one group is refused, because one name appears in the
//!   declaration twice and a reader cannot tell which one was meant.
//!
//! There is no wildcard, no "all attributes of this group" and no default group. A caller that wants
//! a name in the output writes the name.

use std::collections::{BTreeMap, BTreeSet};

use crate::Refusal;
use crate::claim::Qualifier;
use crate::segment::{AttributeName, Group};

/// One group a whitelist declares, and the attributes within it that may appear.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GroupDeclaration {
    group: Group,
    attributes: Vec<AttributeName>,
}

impl GroupDeclaration {
    /// A declaration of one group's attributes.
    #[must_use]
    pub const fn new(group: Group, attributes: Vec<AttributeName>) -> Self {
        Self { group, attributes }
    }

    /// The group declared.
    #[must_use]
    pub const fn group(&self) -> &Group {
        &self.group
    }

    /// The attributes declared, in declaration order.
    #[must_use]
    pub fn attributes(&self) -> &[AttributeName] {
        &self.attributes
    }
}

/// The names an output may carry.
///
/// Validation happens once, in [`Whitelist::new`], so every accessor and every projection works from
/// a declaration that has already been read without ambiguity.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Whitelist {
    groups: BTreeMap<Group, BTreeSet<AttributeName>>,
    declared: usize,
}

impl Whitelist {
    /// Read a whitelist, refusing a declaration that cannot be read unambiguously.
    ///
    /// # Errors
    ///
    /// [`Refusal::InvalidWhitelist`] naming the problem: no groups declared, a group declared with
    /// no attributes, a group declared twice, or one attribute declared twice under one group.
    pub fn new(groups: Vec<GroupDeclaration>) -> Result<Self, Refusal> {
        if groups.is_empty() {
            return Err(Refusal::InvalidWhitelist {
                detail: "a whitelist declares no groups, so every projection it produced would be \
                         empty"
                    .to_owned(),
            });
        }
        let mut declared: BTreeMap<Group, BTreeSet<AttributeName>> = BTreeMap::new();
        let mut count = 0_usize;
        for declaration in groups {
            if declaration.attributes.is_empty() {
                return Err(Refusal::InvalidWhitelist {
                    detail: format!(
                        "group {:?} declares no attributes, so it grants nothing and hides a \
                         mistake",
                        declaration.group
                    ),
                });
            }
            if declared.contains_key(&declaration.group) {
                return Err(Refusal::InvalidWhitelist {
                    detail: format!(
                        "group {:?} is declared twice, so the whitelist does not say which \
                         declaration applies",
                        declaration.group
                    ),
                });
            }
            let mut attributes: BTreeSet<AttributeName> = BTreeSet::new();
            for attribute in declaration.attributes {
                if !attributes.insert(attribute.clone()) {
                    return Err(Refusal::InvalidWhitelist {
                        detail: format!(
                            "attribute {:?} is declared twice under group {:?}",
                            attribute, declaration.group
                        ),
                    });
                }
                count += 1;
            }
            declared.insert(declaration.group, attributes);
        }
        Ok(Self {
            groups: declared,
            declared: count,
        })
    }

    /// Whether the whitelist declares this attribute of this group.
    #[must_use]
    pub fn allows(&self, group: &Group, attribute: &AttributeName) -> bool {
        self.groups
            .get(group)
            .is_some_and(|attributes| attributes.contains(attribute))
    }

    /// Every qualifier the whitelist declares, groups and attributes both in sorted order.
    ///
    /// This is the only iterable the projection walks, and its order is the order of the output.
    pub fn qualifiers(&self) -> impl Iterator<Item = Qualifier> + '_ {
        self.groups.iter().flat_map(|(group, attributes)| {
            attributes
                .iter()
                .map(move |attribute| Qualifier::new(group.clone(), attribute.clone()))
        })
    }

    /// The groups the whitelist declares, sorted.
    pub fn groups(&self) -> impl Iterator<Item = &Group> {
        self.groups.keys()
    }

    /// The attributes declared under a group, when the whitelist declares that group.
    #[must_use]
    pub fn attributes(&self, group: &Group) -> Option<&BTreeSet<AttributeName>> {
        self.groups.get(group)
    }

    /// How many qualifiers the whitelist declares.
    #[must_use]
    pub fn len(&self) -> usize {
        self.declared
    }

    /// Whether the whitelist declares nothing. Always false: [`Whitelist::new`] refuses an empty
    /// declaration.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.declared == 0
    }
}
