//! What a subject declared about itself, as data.
//!
//! A declaration is a contract: one subject, the units it says are running, and the TCP ports it
//! says are listening. This crate holds the declaration form and validates it; it never loads one.
//! A file, a repository, an API - those are the caller's, and the parsed result arrives here as
//! values (deviation from the reference, which read its own file format: see the crate docs).
//!
//! Everything a declaration can refuse is refused at construction, so a `Declaration` that exists is
//! one whose names are identifiers, whose ports are ports, and whose lists hold no duplicate. That
//! matters downstream: a duplicate would produce two findings with one fingerprint, and a
//! fingerprint that names two things is no longer an identity.
//!
//! Units are ordered by name and listeners by port, inside `new`, so a declaration's own order never
//! depends on the order the caller listed them in.

use std::fmt;

use crate::{Refusal, select};

/// The longest identifier this crate accepts, for a subject, a unit, a process or a state.
pub const MAX_IDENTIFIER_LEN: usize = 128;

/// Why `text` is not an identifier, or [`None`] when it is.
///
/// One rule for every identifier in this crate, so there is one thing to remember and one thing to
/// test: not empty, not longer than [`MAX_IDENTIFIER_LEN`] bytes, printable non-space ASCII, and no
/// leading or trailing `/`.
pub(crate) fn identifier_problem(text: &str) -> Option<&'static str> {
    if text.is_empty() {
        Some("it is empty")
    } else if text.len() > MAX_IDENTIFIER_LEN {
        Some("it is longer than 128 bytes")
    } else if !text.bytes().all(|byte| (0x21..=0x7e).contains(&byte)) {
        Some("it holds a space, a control character or a non-ASCII byte")
    } else if text.starts_with('/') || text.ends_with('/') {
        Some("it begins or ends with '/'")
    } else {
        None
    }
}

/// The identifier of the subject a declaration is about.
///
/// Compared byte for byte and never normalised: two identifiers that differ by a case are two
/// subjects, because folding them together would let one subject's measurement answer for another.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Subject(String);

impl Subject {
    /// Read a subject identifier.
    ///
    /// # Errors
    ///
    /// [`Refusal::MalformedSubject`] when the text is not an identifier.
    pub fn parse(text: &str) -> Result<Self, Refusal> {
        match identifier_problem(text) {
            Some(problem) => Err(Refusal::MalformedSubject {
                found: text.to_owned(),
                problem,
            }),
            None => Ok(Self(text.to_owned())),
        }
    }

    /// The identifier as it is spelled.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Subject {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// A TCP port a declaration says is listening.
///
/// Port zero is refused: it is not a port a process can listen on, so a declaration that names one
/// is a typo rather than a claim.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Port(u16);

impl Port {
    /// A port number.
    ///
    /// # Errors
    ///
    /// [`Refusal::MalformedPort`] for zero.
    pub const fn new(port: u16) -> Result<Self, Refusal> {
        if port == 0 {
            Err(Refusal::MalformedPort { found: port })
        } else {
            Ok(Self(port))
        }
    }

    /// The number.
    #[must_use]
    pub const fn as_u16(self) -> u16 {
        self.0
    }

    /// The port as a socket names it: `tcp/8080`.
    #[must_use]
    pub fn socket(self) -> String {
        format!("tcp/{}", self.0)
    }
}

impl fmt::Display for Port {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// One unit a subject says is running.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct UnitDeclaration {
    name: String,
    required: bool,
}

impl UnitDeclaration {
    /// A declared unit, required or not.
    ///
    /// # Errors
    ///
    /// [`Refusal::MalformedUnit`] when the name is not an identifier.
    pub fn new(name: &str, required: bool) -> Result<Self, Refusal> {
        match identifier_problem(name) {
            Some(problem) => Err(Refusal::MalformedUnit {
                found: name.to_owned(),
                problem,
            }),
            None => Ok(Self {
                name: name.to_owned(),
                required,
            }),
        }
    }

    /// A unit whose absence is a high finding.
    ///
    /// # Errors
    ///
    /// [`Refusal::MalformedUnit`] when the name is not an identifier.
    pub fn required(name: &str) -> Result<Self, Refusal> {
        Self::new(name, true)
    }

    /// A unit whose absence is reported and never escalated.
    ///
    /// # Errors
    ///
    /// [`Refusal::MalformedUnit`] when the name is not an identifier.
    pub fn optional(name: &str) -> Result<Self, Refusal> {
        Self::new(name, false)
    }

    /// The name as it is spelled.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Whether its absence is a high finding.
    #[must_use]
    pub const fn is_required(&self) -> bool {
        self.required
    }
}

impl fmt::Display for UnitDeclaration {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.required {
            write!(f, "{} (required)", self.name)
        } else {
            write!(f, "{} (optional)", self.name)
        }
    }
}

/// One TCP port a subject says is listening, and the process it believes listens there.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ListenerDeclaration {
    port: Port,
    process: Option<String>,
}

impl ListenerDeclaration {
    /// A declared listener.
    ///
    /// # Errors
    ///
    /// [`Refusal::MalformedPort`] for port zero, [`Refusal::MalformedProcess`] when the process name
    /// is not an identifier.
    pub fn new(port: u16, process: Option<&str>) -> Result<Self, Refusal> {
        let port = Port::new(port)?;
        let process = match process {
            None => None,
            Some(text) => match identifier_problem(text) {
                Some(problem) => {
                    return Err(Refusal::MalformedProcess {
                        found: text.to_owned(),
                        problem,
                    });
                }
                None => Some(text.to_owned()),
            },
        };
        Ok(Self { port, process })
    }

    /// The port.
    #[must_use]
    pub const fn port(&self) -> Port {
        self.port
    }

    /// The process the subject believes listens there, if it named one.
    #[must_use]
    pub fn process(&self) -> Option<&str> {
        self.process.as_deref()
    }

    /// The process name as a finding names it: the declared one, or `unnamed`.
    #[must_use]
    pub fn process_or_unnamed(&self) -> &str {
        self.process.as_deref().unwrap_or("unnamed")
    }
}

impl fmt::Display for ListenerDeclaration {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} by {}", self.port.socket(), self.process_or_unnamed())
    }
}

/// Everything one subject declared.
///
/// Constructed through [`Declaration::new`], which sorts both lists and refuses a declaration that
/// declares nothing: an empty declaration cannot be met, only passed over, and passing over a
/// contract is exactly what this crate exists to stop.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Declaration {
    subject: Subject,
    units: Vec<UnitDeclaration>,
    listeners: Vec<ListenerDeclaration>,
}

impl Declaration {
    /// A declaration for one subject.
    ///
    /// # Errors
    ///
    /// [`Refusal::MalformedSubject`] when the subject is not an identifier,
    /// [`Refusal::EmptyDeclaration`] when it declares no units and no listeners,
    /// [`Refusal::DuplicateUnit`] for two declarations of one unit, and
    /// [`Refusal::DuplicateListener`] for two declarations of one port.
    pub fn new(
        subject: &str,
        units: Vec<UnitDeclaration>,
        listeners: Vec<ListenerDeclaration>,
    ) -> Result<Self, Refusal> {
        let subject = Subject::parse(subject)?;
        let mut units = units;
        let mut listeners = listeners;
        units.sort();
        listeners.sort();

        let mut faults = Vec::new();
        if units.is_empty() && listeners.is_empty() {
            faults.push(Refusal::EmptyDeclaration {
                subject: subject.as_str().to_owned(),
            });
        }
        for pair in units.windows(2) {
            if let [left, right] = pair
                && left.name() == right.name()
            {
                faults.push(Refusal::DuplicateUnit {
                    subject: subject.as_str().to_owned(),
                    unit: left.name().to_owned(),
                });
            }
        }
        for pair in listeners.windows(2) {
            if let [left, right] = pair
                && left.port() == right.port()
            {
                faults.push(Refusal::DuplicateListener {
                    subject: subject.as_str().to_owned(),
                    port: left.port().as_u16(),
                });
            }
        }
        if let Some(fault) = select(faults) {
            return Err(fault);
        }
        Ok(Self {
            subject,
            units,
            listeners,
        })
    }

    /// The subject.
    #[must_use]
    pub const fn subject(&self) -> &Subject {
        &self.subject
    }

    /// The declared units, ordered by name.
    #[must_use]
    pub fn units(&self) -> &[UnitDeclaration] {
        &self.units
    }

    /// The declared listeners, ordered by port.
    #[must_use]
    pub fn listeners(&self) -> &[ListenerDeclaration] {
        &self.listeners
    }
}

impl fmt::Display for Declaration {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}: {} unit(s), {} listener(s)",
            self.subject,
            self.units.len(),
            self.listeners.len()
        )
    }
}

/// The set of declarations a check is made against.
///
/// Held in subject order, so iteration and lookup depend on the subjects and not on the order the
/// caller built the list in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Declarations {
    rows: Vec<Declaration>,
}

impl Declarations {
    /// A declaration set.
    ///
    /// # Errors
    ///
    /// [`Refusal::DuplicateDeclaration`] when one subject is declared twice, which would leave its
    /// units and listeners ambiguous.
    pub fn new(rows: Vec<Declaration>) -> Result<Self, Refusal> {
        let mut rows = rows;
        rows.sort_by(|left, right| left.subject().cmp(right.subject()));
        let duplicate = rows.windows(2).find_map(|pair| {
            if let [left, right] = pair
                && left.subject() == right.subject()
            {
                Some(Refusal::DuplicateDeclaration {
                    subject: left.subject().as_str().to_owned(),
                })
            } else {
                None
            }
        });
        match duplicate {
            Some(fault) => Err(fault),
            None => Ok(Self { rows }),
        }
    }

    /// The declarations, in subject order.
    #[must_use]
    pub fn rows(&self) -> &[Declaration] {
        &self.rows
    }

    /// The declaration for one subject, if there is one.
    #[must_use]
    pub fn get(&self, subject: &str) -> Option<&Declaration> {
        self.rows
            .binary_search_by(|row| row.subject().as_str().cmp(subject))
            .ok()
            .and_then(|index| self.rows.get(index))
    }

    /// How many subjects are declared.
    #[must_use]
    pub fn len(&self) -> usize {
        self.rows.len()
    }

    /// Whether nothing is declared at all.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }
}

impl fmt::Display for Declarations {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} declared subject(s)", self.rows.len())
    }
}
