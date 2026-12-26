//! A whole policy as data, and the pure decision it makes.

use std::collections::BTreeMap;
use std::fmt;

use crate::branch::BranchRule;
use crate::error::ConfigError;
use crate::family::Family;
use crate::grant::Grant;
use crate::request::WriteRequest;
use crate::verdict::{Refusal, Route, Verdict};

/// A whole write policy, as an operator supplies it.
///
/// Every field is the operator's data. The crate reads it and decides with it; it never names a
/// family, a branch, an organ or a platform of its own, so two deployments with different
/// vocabularies are the same code with different data.
///
/// An empty policy is refused rather than accepted: a policy that declares no family or no branch
/// rule refuses everything by construction, and an operator who meant to permit nothing should say
/// so with a policy that says it, not with one that was never filled in.
#[derive(Debug, Clone, Default)]
pub struct PolicyData {
    /// The identifier families a write may name.
    pub families: Vec<Family>,
    /// The branch rules a write may route through.
    pub branches: Vec<BranchRule>,
    /// The grants that bind a principal to families, scopes and branch rules.
    ///
    /// An empty list is a deny-all policy and is accepted: it is a coherent declaration, unlike an
    /// empty list of families or branch rules.
    pub grants: Vec<Grant>,
    /// The token a write to a protected branch has to carry.
    ///
    /// Required as soon as any branch rule is protected, because a protection nobody can satisfy is
    /// a route that can never be taken, and a policy that declares one is not the policy its author
    /// meant.
    pub review_token: Option<String>,
}

/// A write policy: data, validated once, decided purely.
///
/// [`Policy::new`] validates every reference in the data, so a `Policy` that exists is a policy
/// whose families, branch rules and grants all resolve. Every lookup in [`Policy::evaluate`] can
/// therefore fail only for a reason about the request, and a missing name is a refusal rather than
/// a fallback.
pub struct Policy {
    families: Vec<Family>,
    branches: Vec<BranchRule>,
    grants: BTreeMap<String, Grant>,
    review_token: Option<String>,
}

impl Policy {
    /// Build a policy, refusing anything that does not resolve.
    ///
    /// # Errors
    /// [`ConfigError::EmptyPolicy`] for no family or no branch rule,
    /// [`ConfigError::DuplicateFamily`], [`ConfigError::DuplicateBranchRule`] and
    /// [`ConfigError::DuplicateGrant`] for a name declared twice,
    /// [`ConfigError::UnknownFamilyReference`] and [`ConfigError::UnknownBranchReference`] for a
    /// reference that does not resolve, [`ConfigError::OverlappingBranchRules`] for two rules that
    /// would match the same branch, and [`ConfigError::ProtectedWithoutToken`] for a protected rule
    /// with no token to satisfy it. A token that is empty or padded is
    /// [`ConfigError::EmptyField`] or [`ConfigError::Padded`].
    pub fn new(data: PolicyData) -> Result<Self, ConfigError> {
        if data.families.is_empty() || data.branches.is_empty() {
            return Err(ConfigError::EmptyPolicy);
        }
        for (index, family) in data.families.iter().enumerate() {
            if data.families[..index]
                .iter()
                .any(|earlier| earlier.prefix() == family.prefix())
            {
                return Err(ConfigError::DuplicateFamily {
                    prefix: family.prefix().to_owned(),
                });
            }
        }
        for (index, rule) in data.branches.iter().enumerate() {
            if data.branches[..index]
                .iter()
                .any(|earlier| earlier.name() == rule.name())
            {
                return Err(ConfigError::DuplicateBranchRule {
                    name: rule.name().to_owned(),
                });
            }
        }
        for (index, first) in data.branches.iter().enumerate() {
            for second in &data.branches[index + 1..] {
                for literal in second.literal_names() {
                    if first.matches(literal) {
                        return Err(ConfigError::OverlappingBranchRules {
                            first: first.name().to_owned(),
                            second: second.name().to_owned(),
                            branch: literal.to_owned(),
                        });
                    }
                }
                if let Some(shared) = first
                    .patterns()
                    .find(|pattern| second.patterns().any(|other| other == *pattern))
                {
                    return Err(ConfigError::OverlappingBranchRules {
                        first: first.name().to_owned(),
                        second: second.name().to_owned(),
                        branch: shared.to_owned(),
                    });
                }
            }
        }
        for rule in &data.branches {
            for family in rule.writable() {
                if !data
                    .families
                    .iter()
                    .any(|declared| declared.name() == family)
                {
                    return Err(ConfigError::UnknownFamilyReference {
                        owner: rule.name().to_owned(),
                        family: family.to_owned(),
                    });
                }
            }
        }
        let mut grants: BTreeMap<String, Grant> = BTreeMap::new();
        for grant in data.grants {
            for family in grant.families() {
                if !data
                    .families
                    .iter()
                    .any(|declared| declared.name() == family)
                {
                    return Err(ConfigError::UnknownFamilyReference {
                        owner: grant.id().to_owned(),
                        family: family.to_owned(),
                    });
                }
            }
            for rule in grant.branches() {
                if !data.branches.iter().any(|declared| declared.name() == rule) {
                    return Err(ConfigError::UnknownBranchReference {
                        grant: grant.id().to_owned(),
                        rule: rule.to_owned(),
                    });
                }
            }
            let id = grant.id().to_owned();
            if grants.insert(id.clone(), grant).is_some() {
                return Err(ConfigError::DuplicateGrant { id });
            }
        }
        let review_token = match data.review_token {
            None => None,
            Some(token) => {
                crate::error::require(&token, "review token")?;
                Some(token)
            }
        };
        for rule in &data.branches {
            if rule.is_protected() && review_token.is_none() {
                return Err(ConfigError::ProtectedWithoutToken {
                    rule: rule.name().to_owned(),
                });
            }
        }
        Ok(Self {
            families: data.families,
            branches: data.branches,
            grants,
            review_token,
        })
    }

    /// The families this policy declares, in declaration order.
    #[must_use]
    pub fn families(&self) -> &[Family] {
        &self.families
    }

    /// The branch rules this policy declares, in declaration order.
    #[must_use]
    pub fn branches(&self) -> &[BranchRule] {
        &self.branches
    }

    /// The grants this policy carries, in id order.
    pub fn grants(&self) -> impl Iterator<Item = &Grant> {
        self.grants.values()
    }

    /// Whether the policy carries a review token at all.
    #[must_use]
    pub fn requires_review_token(&self) -> bool {
        self.review_token.is_some()
    }

    /// The family an identifier is an instance of: the longest declared prefix that covers it.
    ///
    /// Longest first, so a nested root does not swallow the role beneath it. Two prefixes of the
    /// same length cannot both cover one identifier without being the same prefix, and duplicates
    /// are refused at construction, so the answer is unique.
    #[must_use]
    pub fn family_for(&self, identifier: &str) -> Option<&Family> {
        self.families
            .iter()
            .filter(|family| family.contains(identifier))
            .max_by_key(|family| family.prefix().len())
    }

    /// The branch rule a branch name routes through: the first rule that declares it.
    ///
    /// Rules that would both match a name are refused at construction, so "first" is never a
    /// choice between two answers.
    #[must_use]
    pub fn branch_for(&self, branch: &str) -> Option<&BranchRule> {
        self.branches.iter().find(|rule| rule.matches(branch))
    }

    /// The grant with this id, when the policy carries it.
    #[must_use]
    pub fn grant(&self, id: &str) -> Option<&Grant> {
        self.grants.get(id)
    }

    /// Decide one write.
    ///
    /// The checks run in a fixed order, and each one is a refusal rather than a fallback:
    ///
    /// 1. every field the request names is non-empty ([`Refusal::EmptyField`]);
    /// 2. the branch resolves to a declared rule ([`Refusal::UnknownBranch`]);
    /// 3. the identifier resolves to a declared family ([`Refusal::UnknownFamily`]);
    /// 4. the claimed grant exists ([`Refusal::UnknownGrant`]);
    /// 5. the grant was issued to the requesting principal ([`Refusal::PrincipalNotGrantee`]);
    /// 6. the grant names the family ([`Refusal::FamilyNotGranted`]);
    /// 7. the grant names the branch rule ([`Refusal::BranchNotGranted`]);
    /// 8. the branch rule declares the family writable ([`Refusal::FamilyNotWritable`]);
    /// 9. the path sits inside one of the grant's scopes ([`Refusal::PathOutOfScope`]);
    /// 10. a protected rule's review token is present and equal ([`Refusal::ReviewTokenMissing`],
    ///     [`Refusal::ReviewTokenInvalid`]).
    ///
    /// The token is checked last, after every other binding holds, so a valid token never stands in
    /// for a grant, a family or a branch a policy did not declare.
    #[must_use]
    pub fn evaluate(&self, request: &WriteRequest<'_>) -> Verdict {
        for (field, value) in [
            ("principal", request.principal),
            ("grant", request.grant),
            ("identifier", request.identifier),
            ("branch", request.branch),
            ("path", request.path),
        ] {
            if value.trim().is_empty() {
                return Verdict::Refused(Refusal::EmptyField { field });
            }
        }
        let Some(rule) = self.branch_for(request.branch) else {
            return Verdict::Refused(Refusal::UnknownBranch {
                branch: request.branch.to_owned(),
            });
        };
        let Some(family) = self.family_for(request.identifier) else {
            return Verdict::Refused(Refusal::UnknownFamily {
                identifier: request.identifier.to_owned(),
            });
        };
        let Some(grant) = self.grant(request.grant) else {
            return Verdict::Refused(Refusal::UnknownGrant {
                grant: request.grant.to_owned(),
            });
        };
        if grant.principal() != request.principal {
            return Verdict::Refused(Refusal::PrincipalNotGrantee {
                principal: request.principal.to_owned(),
                grantee: grant.principal().to_owned(),
            });
        }
        if !grant.covers_family(family.name()) {
            return Verdict::Refused(Refusal::FamilyNotGranted {
                family: family.name().to_owned(),
                grant: grant.id().to_owned(),
            });
        }
        if !grant.covers_branch(rule.name()) {
            return Verdict::Refused(Refusal::BranchNotGranted {
                rule: rule.name().to_owned(),
                grant: grant.id().to_owned(),
            });
        }
        if !rule.permits_family(family.name()) {
            return Verdict::Refused(Refusal::FamilyNotWritable {
                family: family.name().to_owned(),
                rule: rule.name().to_owned(),
            });
        }
        if !grant.covers_path(request.path) {
            return Verdict::Refused(Refusal::PathOutOfScope {
                path: request.path.to_owned(),
                grant: grant.id().to_owned(),
            });
        }
        if rule.is_protected() {
            match (request.review_token, self.review_token.as_deref()) {
                (None, _) => {
                    return Verdict::Refused(Refusal::ReviewTokenMissing {
                        rule: rule.name().to_owned(),
                    });
                }
                (Some(presented), Some(required)) if presented == required => {}
                (Some(_), _) => {
                    return Verdict::Refused(Refusal::ReviewTokenInvalid {
                        rule: rule.name().to_owned(),
                    });
                }
            }
        }
        Verdict::Allowed(Route {
            family: family.name().to_owned(),
            grant: grant.id().to_owned(),
            branch_rule: rule.name().to_owned(),
            branch: request.branch.to_owned(),
            path: request.path.to_owned(),
            protected: rule.is_protected(),
        })
    }

    /// Whether one write is permitted. The same decision as [`Policy::evaluate`], without the route.
    #[must_use]
    pub fn allows(&self, request: &WriteRequest<'_>) -> bool {
        self.evaluate(request).allowed()
    }
}

impl fmt::Debug for Policy {
    /// Debug output with the review token redacted.
    ///
    /// A decision record is a place a token would otherwise end up in a log, so the token is
    /// reported as present or absent and never printed.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Policy")
            .field("families", &self.families)
            .field("branches", &self.branches)
            .field("grants", &self.grants)
            .field(
                "review_token",
                &self.review_token.as_ref().map(|_| "<redacted>"),
            )
            .finish()
    }
}
