//! The retention vocabulary, loaded as a table rather than compiled in.
//!
//! The registry says it plainly and this crate takes it at its word: *"one vocabulary, one authority"*. The
//! class names, the reason each one names, and the default window each supplies live in a document owned
//! outside this crate -- a contract a consumer vendors and validates against. A crate that carried the names
//! would be a second authority, and the second authority is the one that drifts.
//!
//! So the table is **data** ([`RetentionTable::from_value`] loads a registry document, and
//! [`RetentionTable::new`] builds one a class at a time), and this crate keeps only the rules that are worth
//! preserving:
//!
//! - A name is either a **registered class** or the **marker** that means "no class assigned". A third
//!   answer is refused ([`Error::UnknownRetention`]) -- an unregistered class is invalid even when it is
//!   well formed, exactly as an unregistered identifier prefix is.
//! - The marker is *not a class*. It is a holding area: retained, flagged, countable, and drained by
//!   assigning a class. Reading it as a synonym for the indefinite class is how an unclassified
//!   credential-bearing artifact ends up kept forever.
//! - **A class supplies a default window; the instance records the concrete one.** Construction applies the
//!   default and the manifest carries the result *even when the two are equal*, so a reader never has to
//!   know which version of the registry the producer was reading. A classed manifest with no window, or a
//!   marker with one, is a refusal in both directions.
//! - Nothing is retained by omission: a name that is absent is an error, never a default.
//!
//! ported: contracts/retention.registry.json

use std::collections::BTreeMap;

use canonical_json::Value;

use crate::Error;

/// One registered class: a reason for keeping, and the window it implies.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RetentionClass {
    /// The class name as the registry spells it, compared exactly.
    pub name: String,
    /// What the class means, for a reader of the manifest. May be empty when the registry carries no prose.
    pub means: String,
    /// The default window the class supplies. Applied to an instance at construction.
    pub default_window: String,
}

impl RetentionClass {
    /// A class with a name and a default window.
    #[must_use]
    pub fn new(name: impl Into<String>, default_window: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            means: String::new(),
            default_window: default_window.into(),
        }
    }

    /// Carry the registry's prose about what the class means.
    #[must_use]
    pub fn with_means(mut self, means: impl Into<String>) -> Self {
        self.means = means.into();
        self
    }
}

/// The marker that means no class has been assigned. Deliberately not a [`RetentionClass`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Marker {
    /// The marker's name as the registry spells it.
    pub name: String,
    /// What the registry says it means.
    pub means: String,
}

impl Marker {
    /// A marker with a name.
    #[must_use]
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            means: String::new(),
        }
    }

    /// Carry the registry's prose about the marker.
    #[must_use]
    pub fn with_means(mut self, means: impl Into<String>) -> Self {
        self.means = means.into();
        self
    }
}

/// What a name turned out to be.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Assignment<'a> {
    /// A registered class, with the window it supplies.
    Class(&'a RetentionClass),
    /// The marker: no class has been assigned.
    Unclassed(&'a Marker),
}

/// The vocabulary a deployment recognises: its registry, its classes, and its marker.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RetentionTable {
    registry: String,
    version: Option<String>,
    classes: BTreeMap<String, RetentionClass>,
    marker: Option<Marker>,
}

impl RetentionTable {
    /// An empty table for a named registry. Every name is unknown until a class is added, which is the safe
    /// direction: an empty vocabulary refuses rather than retains.
    #[must_use]
    pub fn new(registry: impl Into<String>) -> Self {
        Self {
            registry: registry.into(),
            version: None,
            classes: BTreeMap::new(),
            marker: None,
        }
    }

    /// Note which version of the registry this table was read from.
    #[must_use]
    pub fn with_version(mut self, version: impl Into<String>) -> Self {
        self.version = Some(version.into());
        self
    }

    /// Register a class. Registering a name twice replaces it; [`RetentionTable::from_value`] refuses a
    /// document that does so, because a registry with two answers for one name has no authority.
    #[must_use]
    pub fn with_class(mut self, class: RetentionClass) -> Self {
        self.classes.insert(class.name.clone(), class);
        self
    }

    /// Register the marker that means no class has been assigned.
    #[must_use]
    pub fn with_marker(mut self, marker: Marker) -> Self {
        self.marker = Some(marker);
        self
    }

    /// The registry id the table was read from.
    #[must_use]
    pub fn registry(&self) -> &str {
        &self.registry
    }

    /// The registry version the table was read from, when the document named one.
    #[must_use]
    pub fn version(&self) -> Option<&str> {
        self.version.as_deref()
    }

    /// Every registered class, in name order.
    pub fn classes(&self) -> impl Iterator<Item = &RetentionClass> {
        self.classes.values()
    }

    /// The marker, when the table has one.
    #[must_use]
    pub fn marker(&self) -> Option<&Marker> {
        self.marker.as_ref()
    }

    /// The class registered under a name.
    ///
    /// # Errors
    ///
    /// [`Error::UnknownRetention`] when no class carries the name. The marker is not a class and is not
    /// returned here: use [`RetentionTable::resolve`] to ask what a name is.
    pub fn class(&self, name: &str) -> Result<&RetentionClass, Error> {
        self.classes
            .get(name)
            .ok_or_else(|| Error::UnknownRetention(name.to_owned()))
    }

    /// What a name is: a registered class, or the marker.
    ///
    /// # Errors
    ///
    /// [`Error::UnknownRetention`] for anything else -- including the marker's name when the table registers
    /// no marker, because a table with no holding area cannot classify by omission either.
    pub fn resolve(&self, name: &str) -> Result<Assignment<'_>, Error> {
        if let Some(class) = self.classes.get(name) {
            return Ok(Assignment::Class(class));
        }
        match self.marker.as_ref() {
            Some(marker) if marker.name == name => Ok(Assignment::Unclassed(marker)),
            _ => Err(Error::UnknownRetention(name.to_owned())),
        }
    }

    /// Load a registry document.
    ///
    /// The registry is a living document with prose in it -- notes, invariants, decision records -- so keys
    /// this crate does not act on are ignored here. That is the opposite of [`crate::Manifest::from_value`],
    /// which refuses an unrecognised key, and for a stated reason: a manifest sits inside bytes a signature
    /// covers, so dropping a field on the way through makes it unverifiable; a registry is read for what it
    /// registers and is not itself signed.
    ///
    /// What *is* refused: a document that is not an object, no registry id, no classes at all (a table that
    /// registers nothing is a broken registry, not a permissive one), a class with no name or no default
    /// window, and the same class name twice.
    ///
    /// # Errors
    ///
    /// [`Error::SchemaViolation`] for any of the above.
    pub fn from_value(value: &Value) -> Result<Self, Error> {
        let Value::Object(map) = value else {
            return Err(Error::SchemaViolation(
                "the retention table is not an object".to_owned(),
            ));
        };
        let registry = match map.get("registry") {
            Some(Value::Text(text)) if !text.trim().is_empty() => text.clone(),
            Some(Value::Text(_)) => {
                return Err(Error::SchemaViolation(
                    "the retention table names an empty registry id".to_owned(),
                ));
            }
            Some(_) => {
                return Err(Error::SchemaViolation(
                    "the retention table's registry is not a string".to_owned(),
                ));
            }
            None => {
                return Err(Error::SchemaViolation(
                    "the retention table names no registry".to_owned(),
                ));
            }
        };
        let version = match map.get("version") {
            None | Some(Value::Null) => None,
            Some(Value::Text(text)) => Some(text.clone()),
            Some(_) => {
                return Err(Error::SchemaViolation(
                    "the retention table's version is not a string".to_owned(),
                ));
            }
        };
        let marker = match map.get("marker") {
            None | Some(Value::Null) => None,
            Some(Value::Object(entry)) => {
                let name = match entry.get("name") {
                    Some(Value::Text(text)) if !text.trim().is_empty() => text.clone(),
                    _ => {
                        return Err(Error::SchemaViolation(
                            "the retention marker has no name".to_owned(),
                        ));
                    }
                };
                let means = match entry.get("means") {
                    None => String::new(),
                    Some(Value::Text(text)) => text.clone(),
                    Some(_) => {
                        return Err(Error::SchemaViolation(
                            "the retention marker's means is not a string".to_owned(),
                        ));
                    }
                };
                Some(Marker { name, means })
            }
            Some(_) => {
                return Err(Error::SchemaViolation(
                    "the retention table's marker is not an object".to_owned(),
                ));
            }
        };
        let entries = match map.get("classes") {
            Some(Value::Array(items)) => items,
            Some(_) => {
                return Err(Error::SchemaViolation(
                    "the retention table's classes is not an array".to_owned(),
                ));
            }
            None => {
                return Err(Error::SchemaViolation(
                    "the retention table declares no classes".to_owned(),
                ));
            }
        };
        if entries.is_empty() {
            return Err(Error::SchemaViolation(
                "the retention table registers no classes".to_owned(),
            ));
        }
        let mut classes: BTreeMap<String, RetentionClass> = BTreeMap::new();
        for entry in entries {
            let Value::Object(class) = entry else {
                return Err(Error::SchemaViolation(
                    "a retention class is not an object".to_owned(),
                ));
            };
            let name = match class.get("class") {
                Some(Value::Text(text)) if !text.trim().is_empty() => text.clone(),
                _ => {
                    return Err(Error::SchemaViolation(
                        "a retention class has no name".to_owned(),
                    ));
                }
            };
            let default_window = match class.get("default_window") {
                Some(Value::Text(text)) if !text.trim().is_empty() => text.clone(),
                _ => {
                    return Err(Error::SchemaViolation(format!(
                        "retention class {name:?} supplies no default window"
                    )));
                }
            };
            let means = match class.get("means") {
                None => String::new(),
                Some(Value::Text(text)) => text.clone(),
                Some(_) => {
                    return Err(Error::SchemaViolation(format!(
                        "retention class {name:?} has a means that is not a string"
                    )));
                }
            };
            let registered = RetentionClass {
                name: name.clone(),
                means,
                default_window,
            };
            if classes.insert(name.clone(), registered).is_some() {
                return Err(Error::SchemaViolation(format!(
                    "retention class {name:?} is registered twice"
                )));
            }
        }
        Ok(Self {
            registry,
            version,
            classes,
            marker,
        })
    }
}

/// The retention a manifest records: a name, whether it is a class, and the concrete window.
///
/// The name and the window are both recorded. The class supplies the default and the instance carries the
/// result, even when the two are equal -- a reader must never have to know which registry version the
/// producer was reading.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Retention {
    name: String,
    classed: bool,
    window: Option<String>,
}

impl Retention {
    /// Assign a name to an artifact, applying the class's default window.
    ///
    /// A registered class becomes a classed retention with the class's default window. The marker becomes an
    /// unclassed retention with no window, which is the whole of what the marker means.
    ///
    /// # Errors
    ///
    /// [`Error::UnknownRetention`] for a name the table does not register.
    pub fn assign(table: &RetentionTable, name: &str) -> Result<Self, Error> {
        match table.resolve(name)? {
            Assignment::Class(class) => Ok(Self {
                name: class.name.clone(),
                classed: true,
                window: Some(class.default_window.clone()),
            }),
            Assignment::Unclassed(marker) => Ok(Self {
                name: marker.name.clone(),
                classed: false,
                window: None,
            }),
        }
    }

    /// Assign a registered class and record a window that departs from the class default.
    ///
    /// A deviation is legitimate -- the class supplies a default, the instance records the decision -- but it
    /// is recorded, never inferred, and it must be stated.
    ///
    /// # Errors
    ///
    /// [`Error::UnknownRetention`] for the marker or an unregistered name (neither is a class),
    /// [`Error::MissingRetentionWindow`] for an empty window.
    pub fn assign_with_window(
        table: &RetentionTable,
        name: &str,
        window: &str,
    ) -> Result<Self, Error> {
        if window.trim().is_empty() {
            return Err(Error::MissingRetentionWindow(name.to_owned()));
        }
        let class = table.class(name)?;
        Ok(Self {
            name: class.name.clone(),
            classed: true,
            window: Some(window.to_owned()),
        })
    }

    /// The name as the manifest records it.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Rebuild a retention from a parsed document: the name, and whatever window the document carried.
    ///
    /// Not public: a document's retention is a claim, and it is only a classed retention if it carries a
    /// window. Whether that claim holds is [`Retention::check`]'s question, asked against a table.
    pub(crate) fn from_parts(name: &str, window: Option<String>) -> Self {
        Self {
            name: name.to_owned(),
            classed: window.is_some(),
            window,
        }
    }

    /// The concrete window the instance records, when it has one.
    #[must_use]
    pub fn window(&self) -> Option<&str> {
        self.window.as_deref()
    }

    /// Whether a class was assigned, as opposed to the marker.
    #[must_use]
    pub fn is_classed(&self) -> bool {
        self.classed
    }

    /// Check the retention against the table it must be registered in.
    ///
    /// This is the check a *parsed* manifest goes through, and it is strict in four directions: the name must
    /// be registered, a classed retention must carry a window, an unclassed one must carry none, and the two
    /// must agree with what the table now says the name is. A manifest written under a registry that has
    /// since renamed a class is refused rather than reinterpreted.
    ///
    /// # Errors
    ///
    /// [`Error::UnknownRetention`], [`Error::MissingRetentionWindow`], [`Error::UnexpectedRetentionWindow`].
    pub fn check(&self, table: &RetentionTable) -> Result<(), Error> {
        match table.resolve(&self.name)? {
            Assignment::Class(_) => {
                if !self.classed {
                    return Err(Error::MissingRetentionWindow(self.name.clone()));
                }
                match self.window.as_deref() {
                    Some(window) if !window.trim().is_empty() => Ok(()),
                    _ => Err(Error::MissingRetentionWindow(self.name.clone())),
                }
            }
            Assignment::Unclassed(_) => {
                if self.classed || self.window.is_some() {
                    return Err(Error::UnexpectedRetentionWindow(self.name.clone()));
                }
                Ok(())
            }
        }
    }
}
