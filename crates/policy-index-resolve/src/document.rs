//! One policy document as it arrived: a source name and a parsed value tree.
//!
//! Reading the declared id is the only thing this crate does with a document's contents, and it
//! does it without indexing, slicing or unwrapping: a root of the wrong shape is a typed refusal
//! that names the source, never an exception or a panic.

use crate::error::Refusal;
use crate::value::Value;

/// A parsed policy document and the name of the source it came from.
///
/// The source name is what a refusal and a finding quote, so a reviewer can find the file, registry
/// entry or API object that produced the document. The crate never opens it: reading is the
/// caller's job, and the name is data here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PolicyDocument {
    source: String,
    root: Value,
}

impl PolicyDocument {
    /// A document named `source` whose parsed root is `root`.
    pub fn new(source: impl Into<String>, root: Value) -> Self {
        Self {
            source: source.into(),
            root,
        }
    }

    /// A document that parsed to nothing, which is what an empty file is.
    pub fn empty(source: impl Into<String>) -> Self {
        Self::new(source, Value::mapping(Vec::<(String, Value)>::new()))
    }

    /// The source name this document arrived under.
    #[must_use]
    pub fn source(&self) -> &str {
        &self.source
    }

    /// The parsed root.
    #[must_use]
    pub const fn root(&self) -> &Value {
        &self.root
    }

    /// The id this document declares, or why it declares none this crate can index.
    ///
    /// A root that is falsy (null, `false`, `0`, empty text, an empty sequence or an empty mapping)
    /// is read as an empty document, matching the reference's `or {}`, so it declares no id. Any
    /// other root that is not a mapping is [`Refusal::DocumentNotMapping`], which is the typed
    /// answer to the shapes the reference raised `AttributeError` on.
    ///
    /// The value is read with [`Value::get`], so a `tenant_id` written twice inside one document is
    /// its last value.
    pub(crate) fn declared_id(&self) -> Result<&str, Refusal> {
        if !matches!(self.root, Value::Mapping(_)) && !self.root.is_falsy() {
            return Err(Refusal::DocumentNotMapping {
                source: self.source.clone(),
            });
        }
        match self.root.get("tenant_id") {
            None => Err(Refusal::IdMissing {
                source: self.source.clone(),
            }),
            Some(Value::Text(text)) if text.is_empty() => Err(Refusal::IdEmpty {
                source: self.source.clone(),
            }),
            Some(Value::Text(text)) => Ok(text.as_str()),
            Some(other) => Err(Refusal::IdNotText {
                source: self.source.clone(),
                found: other.type_name(),
            }),
        }
    }
}

/// Why a source name was not read as a policy.
///
/// The reference selected sources by one glob: top-level files whose name ends in `.yaml`. This
/// crate receives names instead of discovering them, so it applies that same name rule and reports
/// every name it ignored. A skipped source that silently vanished could turn a real policy into a
/// fallback, which is exactly the invisible routing change the index exists to prevent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum IgnoredReason {
    /// The name carries a directory component, and the reference did not recurse.
    NotTopLevel,
    /// The name does not end in exactly `.yaml`; `.yml` and `.YAML` were skipped.
    NotYaml,
}

impl IgnoredReason {
    /// A stable code for this reason.
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::NotTopLevel => "source_not_top_level",
            Self::NotYaml => "source_not_yaml",
        }
    }
}

impl std::fmt::Display for IgnoredReason {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotTopLevel => {
                f.write_str("it is below the top level, and the index does not recurse")
            }
            Self::NotYaml => {
                f.write_str("it does not end in .yaml, which is the only extension read")
            }
        }
    }
}

/// Why `source` is not read as a policy, when it is not.
///
/// Both separators are refused so a name that is a path on either host cannot pass as a top-level
/// policy. The order is fixed - path first - so a name that is both nested and wrongly extended
/// reports one reason, and reports the same one every time.
pub(crate) fn ignored_reason(source: &str) -> Option<IgnoredReason> {
    if source.contains('/') || source.contains('\\') {
        return Some(IgnoredReason::NotTopLevel);
    }
    if !source.ends_with(".yaml") {
        return Some(IgnoredReason::NotYaml);
    }
    None
}
