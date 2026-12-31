//! A gate over knowledge documents: what a document must declare, and what it may point at.
//!
//! The document text arrives as a string and the decision comes back as a value. Nothing here reads
//! a file, a clock, an environment variable or a socket, so the same document and the same declared
//! data give the same answer on every host.
//!
//! # The four jobs
//!
//! 1. **Frontmatter extraction and requirement.** A document opens with a `---` block or it is
//!    refused. The keys it must carry, and the type of each, arrive as a [`Schema`] - data, not
//!    vocabulary compiled into this crate. A required key that is absent is
//!    [`Error::MissingField`]; a value of the wrong type is [`Error::WrongType`]; a key the schema
//!    does not declare is [`Error::UnknownKey`]. There is no default for a key, anywhere.
//! 2. **Namespace isolation.** Every reference in the document - a link in the body or a field the
//!    schema declares as a [`Kind::Reference`] - must resolve inside the [`Namespace`] the caller
//!    declared, or be a fragment or a path inside the document's own repository. An absolute target
//!    outside the namespace is [`Error::NamespaceViolation`].
//! 3. **No relative cross-repository links.** A relative target is resolved against the document's
//!    [`Location`]; one that walks above the repository root is [`Error::CrossRepoLink`]. That is
//!    the way one repository quietly acquires authority over another, so it is refused rather than
//!    resolved to a path that happens to exist.
//! 4. **Type validation against the declared schema.** Fail closed: missing, empty, null, of the
//!    wrong shape, or spelled a way this crate does not accept is a coded refusal.
//!
//! The vocabulary is data throughout. This crate names no organisation, product, platform or role:
//! it ships an empty schema and no namespace, so it cannot accept a document until a caller declares
//! what a document is. The crate's own tests use `urn:example:docs:` and generic key names.
//!
//! # Refusal codes
//!
//! Every refusal carries a stable [`Error::code`]:
//!
//! | code | meaning |
//! |---|---|
//! | `missing_frontmatter` | the document does not open with a `---` block |
//! | `unterminated_frontmatter` | the block opens and is never closed |
//! | `malformed_frontmatter` | a line the accepted subset does not allow |
//! | `duplicate_key` | the block writes one key twice |
//! | `missing_field` | a required key is absent |
//! | `unknown_key` | the block carries a key the schema does not declare |
//! | `wrong_type` | a value is not the type the schema declared |
//! | `invalid_schema` | the schema itself is unusable |
//! | `invalid_namespace` | the namespace itself is unusable |
//! | `invalid_location` | the document's location is not a repository-relative file path |
//! | `empty_reference` | a link or a reference field points at nothing |
//! | `malformed_link` | a link target is not a POSIX target, or its destination is not closed |
//! | `namespace_violation` | an absolute reference is outside the declared namespace |
//! | `cross_repo_link` | a relative reference walks above the repository root |
//! | `raw_html` | a line carries a tag this crate cannot read inside, so it cannot clear what that tag might reference |
//!
//! # Example
//!
//! ```
//! use knowledge_gate::{Gate, KeyDecl, Kind, Location, Namespace, Schema};
//!
//! let schema = Schema::new(vec![
//!     KeyDecl::required("title", Kind::Text),
//!     KeyDecl::optional("cites", Kind::ReferenceList),
//! ])?;
//! let namespace = Namespace::single("urn:example:docs:")?;
//! let gate = Gate::new(&schema, &namespace);
//! let document = "---\ntitle: Retention\ncites:\n  - urn:example:docs:policy\n---\n\nSee [the index](/docs/index.md).\n";
//! let accepted = gate.check(&Location::new("docs/policy/retention.md")?, document)?;
//! assert_eq!(accepted.fields().text("title")?, "Retention");
//! assert_eq!(accepted.references().len(), 2);
//! # Ok::<(), knowledge_gate::Error>(())
//! ```

#![deny(missing_docs)]

use std::fmt;

pub mod frontmatter;
pub mod reference;
pub mod schema;

pub use frontmatter::{Entry, Frontmatter, Item, RawValue};
pub use reference::{Location, Namespace, Reference, ReferenceKind, Scope};
pub use schema::{FieldValue, Fields, KeyDecl, Kind, Schema};

/// The gate: a declared schema, a declared namespace, and a document to judge.
///
/// Both halves are borrowed, because they are the caller's data and not this crate's: a gate holds
/// no vocabulary of its own to fall back on.
#[derive(Debug, Clone, Copy)]
pub struct Gate<'a> {
    schema: &'a Schema,
    namespace: &'a Namespace,
}

impl<'a> Gate<'a> {
    /// A gate over a schema and a namespace.
    #[must_use]
    pub fn new(schema: &'a Schema, namespace: &'a Namespace) -> Self {
        Self { schema, namespace }
    }

    /// The schema this gate judges against.
    #[must_use]
    pub fn schema(&self) -> &'a Schema {
        self.schema
    }

    /// The namespace this gate confines references to.
    #[must_use]
    pub fn namespace(&self) -> &'a Namespace {
        self.namespace
    }

    /// Judge one document.
    ///
    /// The checks run in a fixed order and stop at the first refusal: the block is extracted, the
    /// block is validated against the schema, the reference fields are checked, then the body is
    /// scanned. A caller therefore gets the earliest structural reason a document is not acceptable,
    /// not a list whose order depends on a hash map.
    ///
    /// # Errors
    ///
    /// [`Error::MissingFrontmatter`], [`Error::UnterminatedFrontmatter`],
    /// [`Error::MalformedFrontmatter`], [`Error::DuplicateKey`], [`Error::MissingField`],
    /// [`Error::UnknownKey`], [`Error::WrongType`], [`Error::EmptyReference`],
    /// [`Error::MalformedLink`], [`Error::NamespaceViolation`] or [`Error::CrossRepoLink`].
    pub fn check(&self, location: &Location, text: &str) -> Result<Accepted, Error> {
        let frontmatter = frontmatter::extract(text)?;
        let fields = self.schema.validate(&frontmatter)?;
        let mut references: Vec<Reference> = Vec::new();
        for decl in self.schema.keys() {
            if !decl.kind.is_reference() {
                continue;
            }
            let Some(entry) = frontmatter.entry(&decl.name) else {
                continue;
            };
            match &entry.value {
                RawValue::Scalar(target) => references.push(Reference::check(
                    target,
                    ReferenceKind::Field,
                    entry.line,
                    self.namespace,
                    location,
                )?),
                RawValue::List(items) => {
                    for item in items {
                        references.push(Reference::check(
                            &item.value,
                            ReferenceKind::Field,
                            item.line,
                            self.namespace,
                            location,
                        )?);
                    }
                }
                // The schema refuses a reference field with no value before this point.
                RawValue::Absent => {}
            }
        }
        references.extend(reference::scan(
            &frontmatter.body,
            frontmatter.body_line,
            self.namespace,
            location,
        )?);
        references.sort_by(|left, right| {
            left.line
                .cmp(&right.line)
                .then_with(|| left.target.cmp(&right.target))
        });
        Ok(Accepted {
            frontmatter,
            fields,
            references,
        })
    }
}

/// A document the gate accepted: its block, its validated values, and every reference it makes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Accepted {
    frontmatter: Frontmatter,
    fields: Fields,
    references: Vec<Reference>,
}

impl Accepted {
    /// The frontmatter block as the document wrote it.
    #[must_use]
    pub fn frontmatter(&self) -> &Frontmatter {
        &self.frontmatter
    }

    /// The body, unchanged.
    #[must_use]
    pub fn body(&self) -> &str {
        &self.frontmatter.body
    }

    /// The values the schema accepted.
    #[must_use]
    pub fn fields(&self) -> &Fields {
        &self.fields
    }

    /// Every reference the document makes, sorted by line and then by target.
    #[must_use]
    pub fn references(&self) -> &[Reference] {
        &self.references
    }
}

/// Why a document, a schema, a namespace or a location was refused.
///
/// Every variant carries a stable [`code`](Self::code). A consumer routes on that string, and a code
/// that moves between releases is a routing table that silently stops working. A new refusal gets a
/// new code; none is renamed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// The document does not open with a frontmatter block.
    MissingFrontmatter,
    /// The block opens and never closes.
    UnterminatedFrontmatter {
        /// The line the block opened on.
        opened: usize,
    },
    /// A line the accepted subset does not allow.
    MalformedFrontmatter {
        /// The 1-based line.
        line: usize,
        /// What is wrong with it.
        detail: String,
    },
    /// The block writes one key twice, so it is ambiguous about the value.
    DuplicateKey {
        /// The key.
        key: String,
        /// The line the first one is on.
        first_line: usize,
        /// The line the second one is on.
        second_line: usize,
    },
    /// A required key is absent.
    MissingField {
        /// The key.
        key: String,
    },
    /// The block carries a key the schema does not declare.
    UnknownKey {
        /// The key.
        key: String,
        /// The line it is on.
        line: usize,
    },
    /// A value is not the type the schema declared for its key.
    WrongType {
        /// The key.
        key: String,
        /// The line the key is on, or nothing when the refusal comes from an accessor rather than
        /// from reading a document.
        line: Option<usize>,
        /// The type the schema declared.
        expected: &'static str,
        /// The shape the document wrote.
        found: String,
    },
    /// The schema itself is unusable.
    InvalidSchema {
        /// What is wrong with it.
        detail: String,
    },
    /// The namespace itself is unusable.
    InvalidNamespace {
        /// What is wrong with it.
        detail: String,
    },
    /// The document's location is not a repository-relative file path.
    InvalidLocation {
        /// What is wrong with it.
        detail: String,
    },
    /// A link or a reference field points at nothing.
    EmptyReference {
        /// The 1-based line.
        line: usize,
    },
    /// A link target is not a POSIX target, or its destination is not closed.
    MalformedLink {
        /// The 1-based line.
        line: usize,
        /// What is wrong with it.
        detail: String,
    },
    /// An absolute reference resolves outside the declared namespace.
    NamespaceViolation {
        /// The 1-based line.
        line: usize,
        /// The target.
        target: String,
        /// The prefixes the namespace declares, so the refusal says what was expected.
        declared: String,
    },
    /// A relative reference walks above the document's own repository root.
    CrossRepoLink {
        /// The 1-based line.
        line: usize,
        /// The target.
        target: String,
        /// The document's location, so the refusal says what it walked out of.
        location: String,
    },
    /// The body carries a raw HTML tag.
    ///
    /// A tag can hold an `href`, `src` or `srcset` that this crate does not read, so a body it cannot
    /// see inside is a body it cannot clear: the alternative to refusing is a reference that escapes
    /// every boundary above while looking, to a reader, like markup rather than a link.
    RawHtml {
        /// The 1-based line.
        line: usize,
        /// The tag, as it was written.
        tag: String,
    },
}

impl Error {
    /// A stable code for this refusal.
    ///
    /// It does not change between releases of a minor version.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::MissingFrontmatter => "missing_frontmatter",
            Self::UnterminatedFrontmatter { .. } => "unterminated_frontmatter",
            Self::MalformedFrontmatter { .. } => "malformed_frontmatter",
            Self::DuplicateKey { .. } => "duplicate_key",
            Self::MissingField { .. } => "missing_field",
            Self::UnknownKey { .. } => "unknown_key",
            Self::WrongType { .. } => "wrong_type",
            Self::InvalidSchema { .. } => "invalid_schema",
            Self::InvalidNamespace { .. } => "invalid_namespace",
            Self::InvalidLocation { .. } => "invalid_location",
            Self::EmptyReference { .. } => "empty_reference",
            Self::MalformedLink { .. } => "malformed_link",
            Self::NamespaceViolation { .. } => "namespace_violation",
            Self::CrossRepoLink { .. } => "cross_repo_link",
            Self::RawHtml { .. } => "raw_html",
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingFrontmatter => f.write_str(
                "the document does not open with a frontmatter block, and a knowledge document \
                 declares itself before it says anything",
            ),
            Self::UnterminatedFrontmatter { opened } => write!(
                f,
                "the frontmatter block opened on line {opened} is never closed by `---` or `...`, \
                 so where it ends is not known"
            ),
            Self::MalformedFrontmatter { line, detail } => {
                write!(f, "line {line} of the frontmatter is malformed: {detail}")
            }
            Self::DuplicateKey {
                key,
                first_line,
                second_line,
            } => write!(
                f,
                "key {key:?} is written twice, on lines {first_line} and {second_line}, so the \
                 block is ambiguous about its value"
            ),
            Self::MissingField { key } => {
                write!(f, "required key {key:?} is absent")
            }
            Self::UnknownKey { key, line } => write!(
                f,
                "key {key:?} on line {line} is not declared by the schema, so nothing checks it \
                 and it is refused rather than passed through"
            ),
            Self::WrongType {
                key,
                line,
                expected,
                found,
            } => match line {
                Some(line) => write!(
                    f,
                    "key {key:?} on line {line} is declared as {expected} and the document wrote \
                     {found}"
                ),
                None => write!(f, "key {key:?} is declared as {expected} and holds {found}"),
            },
            Self::InvalidSchema { detail } => write!(f, "the schema is unusable: {detail}"),
            Self::InvalidNamespace { detail } => {
                write!(f, "the namespace is unusable: {detail}")
            }
            Self::InvalidLocation { detail } => {
                write!(f, "the document location is unusable: {detail}")
            }
            Self::EmptyReference { line } => {
                write!(f, "the reference on line {line} points at nothing")
            }
            Self::MalformedLink { line, detail } => {
                write!(f, "the link on line {line} is malformed: {detail}")
            }
            Self::NamespaceViolation {
                line,
                target,
                declared,
            } => write!(
                f,
                "the reference {target:?} on line {line} is outside the declared namespace \
                 ({declared}), so it would reach something this document does not own"
            ),
            Self::CrossRepoLink {
                line,
                target,
                location,
            } => write!(
                f,
                "the relative reference {target:?} on line {line} walks above the repository root \
                 of {location:?}, and a link that leaves the repository is how one repository \
                 quietly acquires authority over another"
            ),
            Self::RawHtml { line, tag } => write!(
                f,
                "line {line} carries the raw HTML tag {tag:?}; a tag's href, src or srcset is a \
                 reference this gate cannot read, so markup is refused rather than passed through \
                 unchecked"
            ),
        }
    }
}

impl std::error::Error for Error {}
