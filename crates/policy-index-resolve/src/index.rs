//! The index, and the two questions asked of it: which source, and which document.
//!
//! Building is a pure function of the documents the caller supplies. There is no process-wide
//! cache, no directory to re-read and no environment variable that silently changes what the next
//! call sees: the same documents and fallback id produce the same index, every time, in every
//! process.

use std::collections::BTreeMap;
use std::fmt;

use crate::document::{PolicyDocument, ignored_reason};
use crate::error::Refusal;
use crate::finding::Finding;

/// One policy in the index: the id it declares, the source it came from, and its document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PolicyEntry {
    id: String,
    source: String,
    document: PolicyDocument,
}

impl PolicyEntry {
    /// The id the document declares.
    #[must_use]
    pub fn id(&self) -> &str {
        &self.id
    }

    /// The source name the document arrived under.
    #[must_use]
    pub fn source(&self) -> &str {
        &self.source
    }

    /// The parsed document.
    #[must_use]
    pub const fn document(&self) -> &PolicyDocument {
        &self.document
    }
}

/// An index of policies by the id each one declares.
///
/// The entries are ordered by id, byte-wise, which for text is a total order and not a locale's.
/// The findings are ordered by their own fields. Neither order depends on the order the documents
/// arrived in.
#[derive(Debug, Clone)]
pub struct PolicyIndex {
    fallback: String,
    entries: BTreeMap<String, PolicyEntry>,
    findings: Vec<Finding>,
}

/// Build an index from parsed documents, designating `fallback` as the policy to use for an id
/// nobody declares.
///
/// Every document is read in sorted source order, so a fault is selected from a total order and a
/// duplicate names its two sources the same way whichever order they arrived in. An ambiguous
/// index - two declarations of one id, a document with no id, a document with an id that is not
/// text - is a hard error: no entry is returned at all. A source that is skipped or whose filename
/// does not match its id is a [`Finding`], because the index is still usable and the caller still
/// has to know.
///
/// # Errors
///
/// The least [`Refusal`] by [`Refusal::least`]. See [`Refusal`] for the codes.
pub fn build(documents: &[PolicyDocument], fallback: &str) -> Result<PolicyIndex, Refusal> {
    let mut faults = Vec::new();
    let mut findings = Vec::new();
    let mut entries: BTreeMap<String, PolicyEntry> = BTreeMap::new();

    if fallback.is_empty() {
        faults.push(Refusal::FallbackUnnamed);
    }

    let mut ordered = documents.iter().collect::<Vec<_>>();
    ordered.sort_by(|left, right| left.source().cmp(right.source()));

    for pair in ordered.windows(2) {
        let (left, right) = match pair {
            [left, right] => (left, right),
            _ => continue,
        };
        if left.source() == right.source() {
            faults.push(Refusal::DuplicateSource {
                source: right.source().to_owned(),
            });
        }
    }

    for document in ordered {
        let source = document.source();
        if source.is_empty() {
            faults.push(Refusal::UnnamedSource);
            continue;
        }
        if let Some(reason) = ignored_reason(source) {
            findings.push(Finding::IgnoredSource {
                source: source.to_owned(),
                reason,
            });
            continue;
        }
        let id = match document.declared_id() {
            Ok(id) => id,
            Err(fault) => {
                faults.push(fault);
                continue;
            }
        };
        if source != format!("{id}.yaml") {
            findings.push(Finding::FilenameMismatch {
                source: source.to_owned(),
                id: id.to_owned(),
            });
        }
        match entries.get(id) {
            Some(existing) => faults.push(Refusal::DuplicateId {
                id: id.to_owned(),
                first: existing.source().to_owned(),
                second: source.to_owned(),
            }),
            None => {
                entries.insert(
                    id.to_owned(),
                    PolicyEntry {
                        id: id.to_owned(),
                        source: source.to_owned(),
                        document: document.clone(),
                    },
                );
            }
        }
    }

    if let Some(fault) = Refusal::least(faults) {
        return Err(fault);
    }
    findings.sort();
    Ok(PolicyIndex {
        fallback: fallback.to_owned(),
        entries,
        findings,
    })
}

impl PolicyIndex {
    /// The designated fallback id.
    #[must_use]
    pub fn fallback(&self) -> &str {
        &self.fallback
    }

    /// The entries, ordered by declared id.
    pub fn entries(&self) -> impl Iterator<Item = &PolicyEntry> {
        self.entries.values()
    }

    /// The declared ids, ordered byte-wise.
    #[must_use]
    pub fn ids(&self) -> Vec<&str> {
        self.entries.keys().map(String::as_str).collect()
    }

    /// The entry declaring `id`, when one does.
    ///
    /// This is the exact lookup: no fallback, and no normalisation of the text. A caller that wants
    /// the fallback applies asks [`resolve`](Self::resolve).
    #[must_use]
    pub fn get(&self, id: &str) -> Option<&PolicyEntry> {
        self.entries.get(id)
    }

    /// How many policies the index holds.
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether the index holds no policy at all.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// What the index noticed while it was built, ordered by content.
    #[must_use]
    pub fn findings(&self) -> &[Finding] {
        &self.findings
    }

    /// Resolve `requested` to the policy in force.
    ///
    /// A declared id resolves to its own source with `resolved = true`. An id nobody declares
    /// resolves to the fallback with `resolved = false`; the returned [`Resolution`] carries the
    /// requested id, the fallback id and the flag, because the fallback's document carries its own
    /// declared id and a caller reading only the document cannot tell that a fallback happened.
    ///
    /// # Errors
    ///
    /// [`Refusal::NoPolicyAndNoFallback`] when the id is undeclared and the fallback is missing
    /// too. The fallback is not a default policy: if nobody declares it, there is no policy.
    pub fn resolve(&self, requested: &str) -> Result<Resolution, Refusal> {
        if let Some(policy) = self.entries.get(requested) {
            return Ok(self.resolution(requested, policy, true));
        }
        match self.entries.get(&self.fallback) {
            Some(policy) => Ok(self.resolution(requested, policy, false)),
            None => Err(Refusal::NoPolicyAndNoFallback {
                requested: requested.to_owned(),
                fallback: self.fallback.clone(),
            }),
        }
    }

    /// Load the policy for `requested`, refusing the fallback when `strict`.
    ///
    /// `strict` is a parameter, not a module state: the same index answers both modes, and a
    /// caller cannot leave a process-wide strict flag set for the next call. A strict load of an
    /// undeclared id is [`Refusal::StrictFallback`]; a non-strict one returns the fallback with
    /// `resolved = false`.
    ///
    /// # Errors
    ///
    /// [`Refusal::NoPolicyAndNoFallback`], or [`Refusal::StrictFallback`] when the only answer
    /// would have been a fallback.
    pub fn load(&self, requested: &str, strict: bool) -> Result<Resolution, Refusal> {
        let resolution = self.resolve(requested)?;
        if strict && !resolution.resolved() {
            return Err(Refusal::StrictFallback {
                requested: requested.to_owned(),
                fallback: self.fallback.clone(),
            });
        }
        Ok(resolution)
    }

    fn resolution(&self, requested: &str, policy: &PolicyEntry, resolved: bool) -> Resolution {
        Resolution {
            requested: requested.to_owned(),
            fallback: self.fallback.clone(),
            resolved,
            policy: policy.clone(),
        }
    }
}

/// The policy in force for one request, with the two facts the document cannot carry.
///
/// `resolved` is true when a policy declares the requested id and false when the fallback answered.
/// `requested` is the id that was asked for, which is necessarily different from the document's own
/// declared id in the fallback case. Both travel beside the document so a decision record can say
/// which policy was actually in force, rather than reporting the fallback's id as if it had been
/// requested.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Resolution {
    requested: String,
    fallback: String,
    resolved: bool,
    policy: PolicyEntry,
}

impl Resolution {
    /// The id that was requested.
    #[must_use]
    pub fn requested(&self) -> &str {
        &self.requested
    }

    /// Whether a policy declared the requested id, rather than the fallback answering.
    #[must_use]
    pub const fn resolved(&self) -> bool {
        self.resolved
    }

    /// The designated fallback id, whether or not it answered.
    #[must_use]
    pub fn fallback(&self) -> &str {
        &self.fallback
    }

    /// The id the policy in force declares.
    #[must_use]
    pub fn id(&self) -> &str {
        self.policy.id()
    }

    /// The source the policy in force came from.
    #[must_use]
    pub fn source(&self) -> &str {
        self.policy.source()
    }

    /// The policy in force.
    #[must_use]
    pub const fn policy(&self) -> &PolicyEntry {
        &self.policy
    }

    /// The document in force.
    #[must_use]
    pub const fn document(&self) -> &PolicyDocument {
        self.policy.document()
    }

    /// The document in force, taken out of the resolution.
    #[must_use]
    pub fn into_document(self) -> PolicyDocument {
        self.policy.document
    }
}

impl fmt::Display for Resolution {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "requested {:?} resolved to {:?} (declared id {:?}, resolved: {})",
            self.requested, self.policy.source, self.policy.id, self.resolved
        )
    }
}
