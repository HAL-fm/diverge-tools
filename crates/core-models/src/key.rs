//! The composite key: what a state key names, parsed from text and matched against patterns.

use crate::error::{Code, Error};
use crate::pattern;
use crate::value::format_float;

/// The parts a key is parsed into.
///
/// `CompositeKey` (models.py L19-114) carries a domain, a resource type and an optional instance.
/// The reference parses all three out of one string, in two notations, and the parsing rules are
/// not the obvious ones: see [`CompositeKey::parse`] for the two measured surprises.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CompositeKey {
    domain: String,
    resource_type: String,
    instance: Option<String>,
}

/// A value a caller assigns to the instance, before it becomes key text.
///
/// The reference's instance validator (`_validate_instance_id`, models.py L51-59) accepts anything:
/// a string is stripped and lowercased, and anything else is passed through `str()` and then
/// lowercased, so `5` becomes `5`, `True` becomes `true` and `1.5` becomes `1.5`. In Rust that
/// coercion has to be asked for, which is what this enum is.
#[derive(Debug, Clone, PartialEq)]
pub enum Instance {
    /// Text, stripped and lowercased; blank text becomes no instance at all.
    Text(String),
    /// An integer, written as its decimal form.
    Integer(i64),
    /// A boolean, written as `true` or `false`.
    Boolean(bool),
    /// A float, written as Python's `repr` writes it (`1.5`, `2.0`, `1e+30`).
    Float(f64),
}

impl Instance {
    /// The instance as key text.
    #[must_use]
    pub fn as_key_text(&self) -> String {
        match self {
            Self::Text(text) => text.trim().to_lowercase(),
            Self::Integer(value) => value.to_string().to_lowercase(),
            Self::Boolean(true) => "true".to_string(),
            Self::Boolean(false) => "false".to_string(),
            Self::Float(value) => format_float(*value).to_lowercase(),
        }
    }
}

impl From<&str> for Instance {
    fn from(value: &str) -> Self {
        Self::Text(value.to_string())
    }
}

impl From<String> for Instance {
    fn from(value: String) -> Self {
        Self::Text(value)
    }
}

impl CompositeKey {
    /// Build a key from parts.
    ///
    /// The domain and the resource type must be non-blank text and are stripped and lowercased; a
    /// blank one is refused with the reference's message (`_validate_non_empty`, models.py L44-49).
    /// A blank instance becomes no instance.
    pub fn new(
        domain: &str,
        resource_type: &str,
        instance: Option<Instance>,
    ) -> Result<Self, Error> {
        let domain = normalise_segment(domain)?;
        let resource_type = normalise_segment(resource_type)?;
        let instance = match instance {
            None => None,
            Some(instance) => {
                let text = instance.as_key_text();
                if text.is_empty() { None } else { Some(text) }
            }
        };
        Ok(Self {
            domain,
            resource_type,
            instance,
        })
    }

    /// Parse a state key.
    ///
    /// The reference's rule (`from_str`, models.py L62-93) has two measured surprises, both kept:
    ///
    /// 1. **The delimiter is chosen by the whole string.** If `::` appears anywhere, the string is
    ///    split on `::` only, so `a::b:c` is the domain `a` and the resource type `b:c`, while
    ///    `a:b::c` is the domain `a:b` and the resource type `c` (gotcha 2).
    /// 2. **Empty parts are dropped and the trailing parts are joined with `-`** (gotcha 1). So
    ///    `a::b::` is the key `a::b`, `a::b::c::d` has the instance `c-d`, and `a::b::c::d` and
    ///    `a::b::c-d` are the *same key*. That join is the reference's, and it makes the key text
    ///    lossy on purpose: the two different strings render one key, which is a collision a caller
    ///    who needs to tell them apart has to see. [`CompositeKey::parse_with_parts`] returns the
    ///    parts as a list for exactly that reason.
    pub fn parse(text: &str) -> Result<Self, Error> {
        Self::parse_with_parts(text).map(|(key, _)| key)
    }

    /// Parse a state key and return the trailing parts beside it, so a caller can tell a collapsed
    /// key (`c` and `d` joined into `c-d`) from one that was written that way.
    ///
    /// The list is empty for a two-part key, which has no instance.
    pub fn parse_with_parts(text: &str) -> Result<(Self, Vec<String>), Error> {
        if text.is_empty() {
            return Err(Error::new(
                Code::EmptyKey,
                "Composite key string cannot be empty",
            ));
        }
        let parts: Vec<&str> = if text.contains("::") {
            text.split("::")
                .map(str::trim)
                .filter(|part| !part.is_empty())
                .collect()
        } else if text.contains(':') {
            text.split(':')
                .map(str::trim)
                .filter(|part| !part.is_empty())
                .collect()
        } else {
            return Err(Error::new(
                Code::InvalidKeyFormat,
                format!(
                    "Invalid composite key format '{text}'. Must contain ':' or '::' delimiters."
                ),
            ));
        };

        match parts.len() {
            0 | 1 => Err(Error::new(
                Code::MissingKeyParts,
                format!("Invalid composite key '{text}'. Needs at least domain and resource_type."),
            )),
            _ => {
                let (Some(domain), Some(resource_type)) =
                    (parts.first().copied(), parts.get(1).copied())
                else {
                    return Err(Error::new(
                        Code::MissingKeyParts,
                        format!(
                            "Invalid composite key '{text}'. Needs at least domain and resource_type."
                        ),
                    ));
                };
                let trailing: Vec<String> = parts
                    .iter()
                    .skip(2)
                    .map(|part| (*part).to_string())
                    .collect();
                if trailing.is_empty() {
                    return Ok((Self::new(domain, resource_type, None)?, Vec::new()));
                }
                let instance = trailing.join("-");
                let key = Self::new(domain, resource_type, Some(Instance::Text(instance)))?;
                Ok((key, trailing))
            }
        }
    }

    /// The domain.
    #[must_use]
    pub fn domain(&self) -> &str {
        &self.domain
    }

    /// The resource type.
    #[must_use]
    pub fn resource_type(&self) -> &str {
        &self.resource_type
    }

    /// The instance, if the key names one.
    #[must_use]
    pub fn instance(&self) -> Option<&str> {
        self.instance.as_deref()
    }

    /// The key as a state key, with the delimiter given (`::` in the reference's default,
    /// `to_state_key`, models.py L95-99).
    #[must_use]
    pub fn to_state_key(&self, delimiter: &str) -> String {
        match &self.instance {
            Some(instance) => format!(
                "{}{delimiter}{}{delimiter}{instance}",
                self.domain, self.resource_type
            ),
            None => format!("{}{delimiter}{}", self.domain, self.resource_type),
        }
    }

    /// The colon form of the key: what a pattern is matched against and what a caller reads.
    #[must_use]
    pub fn to_colon_key(&self) -> String {
        self.to_state_key(":")
    }

    /// The two-part form of the key, with no instance.
    #[must_use]
    pub fn domain_resource(&self) -> String {
        format!("{}:{}", self.domain, self.resource_type)
    }

    /// Whether the key matches a shell-style pattern (`matches`, models.py L101-111).
    ///
    /// Two rules that look like bugs and are the reference's behaviour:
    ///
    /// - The pattern's `::` is folded to `:` before matching, so `k8s::deployment::*` is the same
    ///   pattern as `k8s:deployment:*`.
    /// - The key is tried **twice**: once with its instance and once as `domain:resource_type`. So
    ///   the two-part pattern `k8s:deployment` matches the three-part key `k8s:deployment:prod-api`
    ///   (gotcha 3), while the two-part *key* does not match `k8s:deployment:*`, which asks for a
    ///   third segment that is not there.
    #[must_use]
    pub fn matches(&self, pattern: &str) -> bool {
        let folded = pattern.replace("::", ":");
        pattern::matches(&folded, &self.to_colon_key())
            || pattern::matches(&folded, &self.domain_resource())
    }
}

impl std::fmt::Display for CompositeKey {
    /// The `::` form, as the reference's `__str__` (models.py L113-114) renders it.
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.to_state_key("::"))
    }
}

/// Strip and lowercase a domain or a resource type, refusing a blank one with the reference's
/// message. A non-string part cannot reach here in Rust, which is the one validation the type
/// system does for free.
fn normalise_segment(value: &str) -> Result<String, Error> {
    let stripped = value.trim();
    if stripped.is_empty() {
        return Err(Error::new(
            Code::BlankKeySegment,
            "Key segments must be non-empty strings",
        ));
    }
    Ok(stripped.to_lowercase())
}
