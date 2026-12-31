//! `naming-profile` — identifier classification and the bring-your-own naming layer.
//!
//! Two things live here, and they are deliberately separate:
//!
//! * [`Registry`] is a **port** of the estate's identifier classifier (`Registry`, `classify`,
//!   `match_prefix`, `in_scope`, `dialect_error` in loom `scripts/validate_identifiers.py`). Its
//!   behaviour is graded against `scripts/ref-identifiers.py`, which carries that implementation
//!   unchanged, over the vectors in `tests/vectors/`.
//! * [`Profile`] is the layer that makes the same classifier usable by operators who do not share the
//!   estate's vocabulary: roles map to prefixes, and the default profile uses
//!   `diverge:<role>:<id>`.
//!
//! A public crate must not know what the estate calls its participants. It knows what a `participant`
//! is, and is told at start-up which prefix a participant carries. The estate's own profile is
//! generated from its registry (see [`Profile::from_registry`]) and never enters this repository.
//!
//! # The estate is a name, and it defaults to `diverge`
//!
//! Records default to `diverge:<role>:<id>`. Subject identifiers default to
//! `urn:diverge:<platform>:<kind>:<id>` — the estate name sits at the second index, the position
//! `hal` occupies in the estate's own identifiers — and [`Profile::default_profile_for_estate`] names
//! it, so a deployment mints under its own root instead of borrowing one.
//!
//! The name is a root, not an alias: a registry rooted at `urn:acme:` refuses `urn:diverge:…`, and
//! that is the point — an identifier should say whose estate it belongs to. To accept two roots while
//! a migration runs, register both prefixes; `class` then stops being unique, which is exactly the
//! case [`Profile::from_registry`] refuses to guess at and an explicit mapping handles.
//!
//! # The subject dialect check is configuration, and it fails closed
//!
//! The reference hard-codes one root when it validates the third segment of a subject identifier
//! against a registered vocabulary. That name belongs to the estate, so this port takes it from the
//! registry instead, and refuses a registry it cannot read unambiguously:
//!
//! * `subject_prefix` present but not a string, or naming a prefix the registry does not register:
//!   the load fails;
//! * `subject_prefix` absent while exactly one prefix declares a `platforms` vocabulary: that prefix
//!   is the subject root;
//! * `subject_prefix` absent while several prefixes declare `platforms`: the load fails, because a
//!   classifier cannot choose and choosing would silently check the wrong vocabulary;
//! * `subject_prefix` absent and no prefix declares `platforms`: there is no dialect vocabulary to
//!   check, so no dialect check runs.
//!
//! The estate keeps today's behaviour by declaring that root as `subject_prefix` in its registry.
//!
//! The reference matches with `re.match`, which anchors at the start only. Every pattern in the
//! registry happens to be wrapped in `^…$` already, but the port anchors explicitly so an unanchored
//! pattern means the same thing here as it does there. One difference survives that: Python's `$`
//! also matches before a trailing newline, while Rust's matches only at the end of the text, so the
//! port is stricter about a token that carries a trailing `\n` — strip input before classifying it.
//!
//! # Example
//!
//! ```
//! use naming_profile::{Profile, role_of};
//!
//! fn main() -> Result<(), Box<dyn std::error::Error>> {
//!     // The default profile maps generic roles to prefixes; it declares no estate vocabulary.
//!     let profile = Profile::default_profile();
//!     assert_eq!(profile.prefix_for("participant"), Some("diverge:participant:"));
//!
//!     // A profile renders as a role-only registry, so the classifier reads it as data.
//!     let registry = profile.to_role_registry()?;
//!     let verdict = registry.classify("diverge:participant:alpha");
//!     assert!(verdict.is_ok());
//!     assert_eq!(
//!         role_of(&registry, "diverge:participant:alpha").as_deref(),
//!         Some("participant")
//!     );
//!
//!     // A token no registered prefix covers is refused with the reference's code.
//!     assert_eq!(
//!         registry.classify("urn:other:thing:1:2").code(),
//!         Some("I6/UNREGISTERED")
//!     );
//!     Ok(())
//! }
//! ```

use regex::Regex;
use serde_json::Value as Json;
use std::collections::BTreeMap;

/// The prefix family the default profile uses for records: `diverge:<role>:<id>`.
pub const DEFAULT_NAMESPACE: &str = "diverge";

/// The estate name the default profile puts in the subject root: `urn:diverge:<platform>:<kind>:<id>`.
///
/// The estate name is the second index of a subject identifier — the position `hal` holds in the
/// estate's own identifiers — so a deployment names itself once and mints under that root.
pub const DEFAULT_ESTATE: &str = "diverge";

/// The role carried by the subject identifiers themselves, as distinct from records about a subject.
pub const SUBJECT_ROLE: &str = "subject";

/// The roles the default profile declares. Generic on purpose: no estate vocabulary.
pub const DEFAULT_ROLES: &[&str] = &[
    "participant",
    "event",
    "evidence",
    "criterion",
    "knowledge",
    "procedure",
    "step",
    "subject.placement",
    "subject.readiness",
    "subject.purpose",
];

/// What the classifier decided about one token.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    /// A registered prefix, and the token matches its declared form.
    Ok {
        /// The prefix that matched (the longest one, when they nest).
        prefix: String,
        /// The role the prefix carries, when one is declared.
        role: Option<String>,
    },
    /// Not an instance of an identifier: a bare prefix mention, or a namespace declaration.
    Info {
        /// `DECLARATION` in the reference.
        code: &'static str,
        /// Why it was treated as a declaration rather than an instance.
        detail: String,
    },
    /// A refusal. `code` is the reference's code, so a caller can key on it.
    Denied {
        /// `I6/PATTERN`, `I6/UNREGISTERED`, `I6/UNREGISTERED-DIALECT` or `PROHIBITED`.
        code: &'static str,
        /// The explanation, including the authority that owns the prefix where there is one.
        detail: String,
    },
}

impl Verdict {
    /// Whether this verdict permits the token.
    #[must_use]
    pub fn is_ok(&self) -> bool {
        matches!(self, Self::Ok { .. })
    }

    /// The reference's `code`, or `None` for a token it accepted as an instance.
    #[must_use]
    pub fn code(&self) -> Option<&'static str> {
        match self {
            Self::Ok { .. } => None,
            Self::Info { code, .. } | Self::Denied { code, .. } => Some(code),
        }
    }
}

/// A prefix the registry declares, compiled.
#[derive(Debug)]
pub struct Prefix {
    /// The literal prefix, e.g. `diverge:participant:`.
    pub prefix: String,
    /// The role this prefix carries, from the registry's `class`.
    pub role: Option<String>,
    /// The repository that owns the prefix.
    pub authority: Option<String>,
    /// `active`, `deprecated`, …
    pub status: String,
    pattern: Regex,
    declaration_pattern: Option<Regex>,
    kind_grammars: Vec<(String, Regex)>,
    platforms: Vec<String>,
}

/// A prefix the registry refuses outright.
#[derive(Debug, Clone)]
pub struct Prohibited {
    /// The offending prefix.
    pub prefix: String,
    /// Why it is refused.
    pub reason: String,
    /// What to use instead.
    pub replacement: Option<String>,
}

/// What went wrong loading a registry or profile.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error {
    message: String,
}

impl Error {
    fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for Error {}

/// A compiled registry: the classifier, with its vocabulary as data.
#[derive(Debug)]
pub struct Registry {
    /// Prefixes, longest first, so a nested prefix cannot be shadowed by its parent.
    pub prefixes: Vec<Prefix>,
    /// Prefixes refused regardless of registration.
    pub prohibited: Vec<Prohibited>,
    /// The prefix whose third segment is checked against a registered dialect vocabulary.
    ///
    /// `None` means the registry declares no subject prefix and no dialect check runs.
    pub subject_prefix: Option<String>,
}

impl Registry {
    /// Load a registry from its JSON form (the shape loom's `identifiers.registry.json` uses).
    ///
    /// # Errors
    /// A prefix without a `prefix` or `pattern`, or a pattern Rust's `regex` cannot compile.
    pub fn from_json(text: &str) -> Result<Self, Error> {
        let data: Json =
            serde_json::from_str(text).map_err(|e| Error::new(format!("registry: {e}")))?;
        Self::from_value(&data)
    }

    /// Load a registry from parsed JSON.
    ///
    /// # Errors
    /// As [`Registry::from_json`].
    pub fn from_value(data: &Json) -> Result<Self, Error> {
        let mut prefixes = Vec::new();
        for entry in data
            .get("prefixes")
            .and_then(Json::as_array)
            .into_iter()
            .flatten()
        {
            prefixes.push(prefix_from(entry)?);
        }
        // Longest first, stable — the reference sorts by -len(prefix) and relies on stability for
        // ties, which matters because the first match wins.
        prefixes.sort_by_key(|a| std::cmp::Reverse(a.prefix.len()));

        let mut prohibited = Vec::new();
        for entry in data
            .get("prohibited_prefixes")
            .and_then(Json::as_array)
            .into_iter()
            .flatten()
        {
            let prefix = string_field(entry, "prefix")
                .ok_or_else(|| Error::new("prohibited prefix without a `prefix`"))?;
            prohibited.push(Prohibited {
                prefix,
                reason: string_field(entry, "reason").unwrap_or_default(),
                replacement: string_field(entry, "replace_with"),
            });
        }
        let declared = match data.get("subject_prefix") {
            None | Some(Json::Null) => None,
            Some(Json::String(root)) => Some(root.clone()),
            Some(other) => {
                return Err(Error::new(format!(
                    "subject_prefix must be a string, found {other}"
                )));
            }
        };
        let platform_prefixes: Vec<&str> = prefixes
            .iter()
            .filter(|prefix| !prefix.platforms.is_empty())
            .map(|prefix| prefix.prefix.as_str())
            .collect();
        // Fail closed: a registry that could check a dialect vocabulary and silently would not is
        // worse than one that refuses to load. See the module docs.
        let subject_prefix = match declared {
            Some(root) => {
                if !prefixes.iter().any(|prefix| prefix.prefix == root) {
                    return Err(Error::new(format!(
                        "subject_prefix '{root}' does not match any registered prefix"
                    )));
                }
                Some(root)
            }
            None => match platform_prefixes.as_slice() {
                [] => None,
                [only] => Some((*only).to_owned()),
                many => {
                    return Err(Error::new(format!(
                        "subject_prefix is not declared and {} prefixes declare a dialect vocabulary \
                         ({many:?}); declare which one is the subject root",
                        many.len()
                    )));
                }
            },
        };
        Ok(Self {
            prefixes,
            prohibited,
            subject_prefix,
        })
    }

    /// Every literal prefix and prohibited prefix this registry watches.
    #[must_use]
    pub fn watch_list(&self) -> Vec<&str> {
        self.prefixes
            .iter()
            .map(|p| p.prefix.as_str())
            .chain(self.prohibited.iter().map(|p| p.prefix.as_str()))
            .collect()
    }

    /// Whether a token starts with a prefix worth classifying at all.
    ///
    /// The reference uses this to skip prose in a repository scan; a verifier uses it to decide
    /// whether a field is supposed to hold an identifier.
    #[must_use]
    pub fn in_scope(&self, token: &str) -> bool {
        self.prefixes.iter().any(|p| token.starts_with(&p.prefix))
            || self.prohibited.iter().any(|p| token.starts_with(&p.prefix))
    }

    /// The longest registered prefix the token starts with.
    #[must_use]
    pub fn match_prefix(&self, token: &str) -> Option<&Prefix> {
        self.prefixes.iter().find(|p| token.starts_with(&p.prefix))
    }

    /// Classify one token. This is the ported behaviour; see the module docs.
    #[must_use]
    pub fn classify(&self, token: &str) -> Verdict {
        for prefix in &self.prefixes {
            let bare = prefix.prefix.trim_end_matches(['/', ':']);
            if token == prefix.prefix || token == bare {
                return Verdict::Info {
                    code: "DECLARATION",
                    detail: format!(
                        "mentions the registered prefix '{}' (authority: {})",
                        prefix.prefix,
                        prefix.authority.as_deref().unwrap_or("unknown")
                    ),
                };
            }
            if let Some(root) = &prefix.declaration_pattern
                && root.is_match(token)
            {
                return Verdict::Info {
                    code: "DECLARATION",
                    detail: format!(
                        "declares a namespace root under '{}' (authority: {})",
                        prefix.prefix,
                        prefix.authority.as_deref().unwrap_or("unknown")
                    ),
                };
            }
        }

        if let Some(prefix) = self.match_prefix(token) {
            if prefix.pattern.is_match(token)
                || prefix
                    .kind_grammars
                    .iter()
                    .any(|(_, grammar)| grammar.is_match(token))
            {
                if let Some(denial) = self.dialect_denial(token) {
                    return denial;
                }
                return Verdict::Ok {
                    prefix: prefix.prefix.clone(),
                    role: prefix.role.clone(),
                };
            }
            let kinds: Vec<&str> = prefix
                .kind_grammars
                .iter()
                .map(|(kind, _)| kind.as_str())
                .collect();
            return Verdict::Denied {
                code: "I6/PATTERN",
                detail: format!(
                    "prefix '{}' is registered but the token does not match its declared pattern{} (authority: {})",
                    prefix.prefix,
                    if kinds.is_empty() {
                        String::new()
                    } else {
                        format!(" or any declared kind sub-grammar {kinds:?}")
                    },
                    prefix.authority.as_deref().unwrap_or("unknown")
                ),
            };
        }

        for bad in &self.prohibited {
            if token.starts_with(&bad.prefix) {
                return Verdict::Denied {
                    code: "PROHIBITED",
                    detail: format!(
                        "prohibited prefix '{}': {} -> use {}",
                        bad.prefix,
                        bad.reason,
                        bad.replacement.as_deref().unwrap_or("a registered form")
                    ),
                };
            }
        }

        Verdict::Denied {
            code: "I6/UNREGISTERED",
            detail: "prefix is not registered. Registration precedes use (I6).".to_owned(),
        }
    }

    /// The subject dialect check, for the prefix this registry declares as its subject root.
    fn dialect_denial(&self, token: &str) -> Option<Verdict> {
        let declared = self.subject_prefix.as_deref()?;
        let rest = token.strip_prefix(declared)?;
        let mut segments = rest.split(':');
        let dialect = segments.next()?;
        // Only a full identifier is checked: platform, kind and subject id present.
        if segments.count() < 2 {
            return None;
        }
        let subject = self.prefixes.iter().find(|p| p.prefix == declared)?;
        if subject.platforms.iter().any(|platform| platform == dialect) {
            return None;
        }
        Some(Verdict::Denied {
            code: "I6/UNREGISTERED-DIALECT",
            detail: format!(
                "platform dialect '{dialect}' is not in this registry's subject `platforms` \
                 vocabulary. Registration precedes use (I6)."
            ),
        })
    }
}

fn prefix_from(entry: &Json) -> Result<Prefix, Error> {
    let prefix = string_field(entry, "prefix")
        .ok_or_else(|| Error::new("prefix entry without a `prefix`"))?;
    let pattern = string_field(entry, "pattern")
        .ok_or_else(|| Error::new(format!("prefix {prefix} without a `pattern`")))?;
    let declaration_pattern = match string_field(entry, "declaration_pattern") {
        Some(root) => Some(anchor(&root).map_err(|e| Error::new(format!("{prefix}: {e}")))?),
        None => None,
    };
    let mut kind_grammars = Vec::new();
    for grammar in entry
        .get("kind_grammars")
        .and_then(Json::as_array)
        .into_iter()
        .flatten()
    {
        let kind = string_field(grammar, "kind")
            .ok_or_else(|| Error::new(format!("{prefix}: kind grammar without a `kind`")))?;
        let pattern = string_field(grammar, "pattern")
            .ok_or_else(|| Error::new(format!("{prefix}: kind {kind} without a `pattern`")))?;
        kind_grammars.push((
            kind.clone(),
            anchor(&pattern).map_err(|e| Error::new(format!("{prefix}/{kind}: {e}")))?,
        ));
    }
    let platforms = entry
        .get("platforms")
        .and_then(Json::as_array)
        .into_iter()
        .flatten()
        .filter_map(|platform| string_field(platform, "platform"))
        .collect();
    Ok(Prefix {
        prefix,
        role: string_field(entry, "class"),
        authority: string_field(entry, "authority_repo"),
        status: string_field(entry, "status").unwrap_or_else(|| "active".to_owned()),
        pattern: anchor(&pattern)?,
        declaration_pattern,
        kind_grammars,
        platforms,
    })
}

/// `re.match` anchors at the start only; wrap so an unanchored pattern means the same thing here.
fn anchor(pattern: &str) -> Result<Regex, Error> {
    Regex::new(&format!("^(?:{pattern})")).map_err(|e| Error::new(format!("pattern: {e}")))
}

fn string_field(value: &Json, key: &str) -> Option<String> {
    value.get(key).and_then(Json::as_str).map(str::to_owned)
}

/// An estate name occupies the second index of a subject root: `urn:<estate>:<platform>:<kind>:<id>`.
///
/// Lowercase alphanumerics and interior hyphens, up to 31 characters — a DNS-label-shaped name, so it
/// reads as an authority rather than as a sentence.
fn is_estate_name(name: &str) -> bool {
    let mut chars = name.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if !(first.is_ascii_lowercase() || first.is_ascii_digit()) {
        return false;
    }
    name.len() <= 31 && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

/// One role's binding to a prefix.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoleBinding {
    /// The literal prefix, e.g. `diverge:participant:`.
    pub prefix: String,
    /// Alternative names the operator accepts for a role in its own records.
    pub aliases: Vec<String>,
    /// The pattern the identifier must match.
    pub pattern: String,
}

/// Roles mapped to prefixes: the layer that keeps estate vocabulary out of the crate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Profile {
    /// Role name → binding.
    pub roles: BTreeMap<String, RoleBinding>,
}

impl Profile {
    /// The default profile: `diverge:<role>:<id>` for records, and `urn:diverge:<platform>:<kind>:<id>`
    /// for the subject identifiers themselves.
    #[must_use]
    pub fn default_profile() -> Self {
        Self::default_profile_named(DEFAULT_ESTATE)
    }

    /// The default profile with the estate named by the operator.
    ///
    /// `default_profile_for_estate("acme")` yields `urn:acme:<platform>:<kind>:<id>`, so an operator
    /// who is not `diverge` and does not want to be inherits a coherent shape rather than a borrowed
    /// name. The name is not an alias: a registry rooted at `urn:acme:` will not classify a token
    /// minted under another estate, and should not.
    ///
    /// # Errors
    /// A name that is not `[a-z0-9][a-z0-9-]{0,30}`.
    pub fn default_profile_for_estate(estate: &str) -> Result<Self, Error> {
        if !is_estate_name(estate) {
            return Err(Error::new(format!(
                "estate name '{estate}' must match [a-z0-9][a-z0-9-]{{0,30}}"
            )));
        }
        Ok(Self::default_profile_named(estate))
    }

    fn default_profile_named(estate: &str) -> Self {
        let mut roles: BTreeMap<String, RoleBinding> = DEFAULT_ROLES
            .iter()
            .map(|role| {
                let binding = RoleBinding {
                    prefix: format!("{DEFAULT_NAMESPACE}:{role}:"),
                    aliases: Vec::new(),
                    pattern: format!("^{DEFAULT_NAMESPACE}:{role}:[a-z0-9][a-z0-9._-]*$"),
                };
                ((*role).to_owned(), binding)
            })
            .collect();
        roles.insert(
            SUBJECT_ROLE.to_owned(),
            RoleBinding {
                prefix: format!("urn:{estate}:"),
                aliases: Vec::new(),
                // platform, kind, id — the shape the estate's own subject identifiers already have.
                pattern: format!(
                    "^urn:{estate}:[a-z0-9][a-z0-9.\\-]*:[a-z0-9\\-]+:[a-z0-9][a-z0-9._\\-]*$"
                ),
            },
        );
        Self { roles }
    }

    /// Derive a profile from a registry: each prefix's `class` becomes a role.
    ///
    /// This is how an estate keeps its own names without teaching the crate them — the estate's
    /// registry is its profile, generated at deploy time and never committed here.
    ///
    /// # Errors
    /// When two prefixes carry the same `class`. `class` groups identifiers for review; it is not a
    /// key, and the estate's own registry has two prefixes under `record`. A profile maps one role to
    /// one prefix, so an ambiguous class is refused rather than resolved by whichever prefix happened
    /// to be last: those registries use an explicit [`Profile`] mapping instead of derivation.
    pub fn from_registry(registry: &Registry) -> Result<Self, Error> {
        let mut roles: BTreeMap<String, RoleBinding> = BTreeMap::new();
        for prefix in &registry.prefixes {
            let Some(role) = prefix.role.clone() else {
                continue;
            };
            if let Some(existing) = roles.get(&role) {
                return Err(Error::new(format!(
                    "class '{role}' is carried by both '{}' and '{}'; a class that is not unique \
                     needs an explicit profile mapping rather than derivation",
                    existing.prefix, prefix.prefix
                )));
            }
            roles.insert(
                role,
                RoleBinding {
                    prefix: prefix.prefix.clone(),
                    aliases: Vec::new(),
                    pattern: prefix.pattern.as_str().to_owned(),
                },
            );
        }
        Ok(Self { roles })
    }

    /// The prefix a role carries.
    #[must_use]
    pub fn prefix_for(&self, role: &str) -> Option<&str> {
        self.roles.get(role).map(|binding| binding.prefix.as_str())
    }

    /// The role a role name or alias names.
    #[must_use]
    pub fn resolve_role(&self, name: &str) -> Option<&str> {
        self.roles
            .iter()
            .find(|(role, binding)| {
                role.as_str() == name || binding.aliases.iter().any(|a| a == name)
            })
            .map(|(role, _)| role.as_str())
    }

    /// Render this profile as a **role-only** registry: prefixes, their roles and their patterns.
    ///
    /// This is deliberately not a round trip. A [`RoleBinding`] carries a prefix, a pattern and
    /// aliases — it has nowhere to put a prohibited prefix, a namespace `declaration_pattern`, a
    /// `kind_grammars` vocabulary, a `platforms` dialect list, or a `subject_prefix`. So a registry
    /// rendered from a profile enforces strictly less than the registry it was derived from:
    /// `in_scope` covers the roles' own prefixes, `classify` refuses anything else as unregistered,
    /// and no dialect check runs. Use it to classify role-shaped identifiers, never as a substitute
    /// for the registry a verifier was configured with.
    ///
    /// # Errors
    /// A binding whose pattern does not compile.
    pub fn to_role_registry(&self) -> Result<Registry, Error> {
        let mut prefixes = Vec::new();
        for (role, binding) in &self.roles {
            let entry = serde_json::json!({
                "prefix": binding.prefix,
                "class": role,
                "pattern": binding.pattern,
                "status": "active",
            });
            prefixes.push(prefix_from(&entry)?);
        }
        prefixes.sort_by_key(|a| std::cmp::Reverse(a.prefix.len()));
        Ok(Registry {
            prefixes,
            prohibited: Vec::new(),
            subject_prefix: None,
        })
    }
}

/// Which role a token carries, through a profile's registry.
#[must_use]
pub fn role_of(registry: &Registry, token: &str) -> Option<String> {
    match registry.classify(token) {
        Verdict::Ok { role, .. } => role,
        _ => None,
    }
}
