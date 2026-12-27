//! The declaration: desired state per system, the procedure registry, and the findings a broken
//! declaration earns.
//!
//! A manifest is checked once, by [`Manifest::validate`], and the answer is a list of [`Finding`]s
//! rather than a list of sentences: a caller routes on [`Finding::code`], a log line carries
//! [`Finding`]'s message, and the subject of the finding is its own field, so "which system" is a
//! value and not a substring. A declaration that validates clean is the only one worth converging,
//! which is why [`Manifest::admit`] answers the whole list and refuses with it.
//!
//! # What validation checks, in both directions
//!
//! The reference this crate ports validated a declaration against itself, and every rule is kept:
//!
//! * a desired entry's key and the system it declares must agree;
//! * the procedure a desired entry names must exist in the registry;
//! * a declared field name must not be blank;
//! * a procedure's registry key and the name it declares must agree;
//! * every procedure named in a chain must exist in the registry;
//! * a declared announcement must carry an event name that is not blank.
//!
//! A dangle here is a surprise at convergence time, so it is caught at declaration. Nothing is
//! implied and nothing is repaired: a manifest that names a procedure the registry does not hold is
//! refused, not read as a leaf.

use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use crate::{Refusal, require};

/// The external identifiers one system reported, keyed by the field name a declaration uses.
///
/// Text, because that is what a declaration's predicate can decide about without learning a
/// platform's types: a field is satisfied when the system reported it at a value that is not empty.
pub type Identifiers = BTreeMap<String, String>;

/// The three operations a procedure declaration may name.
///
/// Typed rather than stringly, so a misspelled operation cannot reach a manifest: [`Operation::parse`]
/// is the one text entry point and it refuses anything else.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Operation {
    /// Bring the system into the declared state.
    Provision,
    /// Reverse the system's declared state.
    Teardown,
    /// Read the system without changing it.
    Observe,
}

impl Operation {
    /// The three operations, in the order this crate documents them.
    pub const ALL: [Self; 3] = [Self::Provision, Self::Teardown, Self::Observe];

    /// The operation spelled `text`.
    ///
    /// # Errors
    ///
    /// [`Refusal::UnknownOperation`] when `text` is not one of `provision`, `teardown` or `observe`.
    pub fn parse(text: &str) -> Result<Self, Refusal> {
        match text {
            "provision" => Ok(Self::Provision),
            "teardown" => Ok(Self::Teardown),
            "observe" => Ok(Self::Observe),
            other => Err(Refusal::UnknownOperation(other.to_owned())),
        }
    }

    /// The contract spelling, for a record or a log line.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Provision => "provision",
            Self::Teardown => "teardown",
            Self::Observe => "observe",
        }
    }
}

impl fmt::Display for Operation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// The lifecycle state a procedure declares it provably lands in.
///
/// Four states, ported from the reference's declared end-states. `ok` is the only success this
/// crate's three-valued kernel can observe; the others are declarations a caller can rely on when a
/// procedure does not reach it. See [`Transition::converged`](crate::Transition::converged) for what
/// a declaration naming another success state comes to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum EndState {
    /// The declared success.
    Ok,
    /// The declared failure.
    Failed,
    /// The procedure deliberately did nothing.
    Skipped,
    /// The procedure has not run.
    Pending,
}

impl EndState {
    /// The state spelled `text`.
    ///
    /// # Errors
    ///
    /// [`Refusal::EmptyField`] when `text` is blank, or [`Refusal::UnknownOperation`] when it is not
    /// one of `ok`, `failed`, `skipped` or `pending`.
    pub fn parse(text: &str) -> Result<Self, Refusal> {
        match text {
            "ok" => Ok(Self::Ok),
            "failed" => Ok(Self::Failed),
            "skipped" => Ok(Self::Skipped),
            "pending" => Ok(Self::Pending),
            other => {
                require("end state", other)?;
                Err(Refusal::UnknownOperation(other.to_owned()))
            }
        }
    }

    /// The contract spelling, for a record or a log line.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Ok => "ok",
            Self::Failed => "failed",
            Self::Skipped => "skipped",
            Self::Pending => "pending",
        }
    }
}

impl fmt::Display for EndState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// A side-effect a procedure declares it emits when it reaches its success state.
///
/// A declaration, not an action: the crate carries the event a procedure says it announces and
/// never emits anything. A procedure that lists an announcement is a procedure whose success the
/// caller's emitter is expected to publish, which is why the event name is required and the schema
/// hint is not.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Announcement {
    event: String,
    schema: Option<String>,
}

impl Announcement {
    /// An announcement of the event named `event`, with no schema hint.
    ///
    /// # Errors
    ///
    /// [`Refusal::EmptyField`] when the event is empty or whitespace only.
    pub fn new(event: impl Into<String>) -> Result<Self, Refusal> {
        let event = event.into();
        require("announcement event", &event)?;
        Ok(Self {
            event,
            schema: None,
        })
    }

    /// An announcement declared from text without checking the event name.
    ///
    /// The unchecked constructor, for a declaration read out of a document: a document can carry a
    /// blank event, and the honest answer is a [`Finding`] from
    /// [`Manifest::validate`] rather than a refusal at parse time, because the manifest is what
    /// knows the registry the announcement belongs to. [`Announcement::new`] stays the checked
    /// constructor for a caller building a declaration in code.
    #[must_use]
    pub fn declared(event: impl Into<String>) -> Self {
        Self {
            event: event.into(),
            schema: None,
        }
    }

    /// The same announcement, carrying a schema or version hint.
    ///
    /// # Errors
    ///
    /// [`Refusal::EmptyField`] when the hint is empty or whitespace only: a hint that says nothing
    /// is not a hint.
    pub fn with_schema(mut self, schema: impl Into<String>) -> Result<Self, Refusal> {
        let schema = schema.into();
        require("announcement schema", &schema)?;
        self.schema = Some(schema);
        Ok(self)
    }

    /// The announced event name.
    #[must_use]
    pub fn event(&self) -> &str {
        &self.event
    }

    /// The schema or version hint, when one was declared.
    #[must_use]
    pub fn schema(&self) -> Option<&str> {
        self.schema.as_deref()
    }
}

impl fmt::Display for Announcement {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.schema {
            Some(schema) => write!(f, "{}@{schema}", self.event),
            None => f.write_str(&self.event),
        }
    }
}

/// One declared procedure: what realises it, what success and failure it declares, what it chains
/// to, and what it announces.
///
/// The fields are private, every builder consumes `self`, and there is no setter, so the declaration
/// a caller holds is the declaration that was checked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Procedure {
    name: String,
    operation: Operation,
    success: EndState,
    failure: EndState,
    chain: Vec<String>,
    announces: Vec<Announcement>,
}

impl Procedure {
    /// A procedure named `name` realised by `operation`, declaring `ok` success and `failed`
    /// failure, with no chain and no announcements.
    ///
    /// # Errors
    ///
    /// [`Refusal::EmptyField`] when the name is empty or whitespace only.
    pub fn new(name: impl Into<String>, operation: Operation) -> Result<Self, Refusal> {
        let name = name.into();
        require("procedure name", &name)?;
        Ok(Self {
            name,
            operation,
            success: EndState::Ok,
            failure: EndState::Failed,
            chain: Vec::new(),
            announces: Vec::new(),
        })
    }

    /// A procedure declared from text, which is how a manifest arrives from a file.
    ///
    /// # Errors
    ///
    /// Whatever [`Procedure::new`] refuses, or [`Refusal::UnknownOperation`] when `operation` is not
    /// one of the three declared operations.
    pub fn declared(name: impl Into<String>, operation: &str) -> Result<Self, Refusal> {
        Self::new(name, Operation::parse(operation)?)
    }

    /// The same procedure, declaring a different success state.
    #[must_use]
    pub fn with_success(mut self, success: EndState) -> Self {
        self.success = success;
        self
    }

    /// The same procedure, declaring a different failure state.
    #[must_use]
    pub fn with_failure(mut self, failure: EndState) -> Self {
        self.failure = failure;
        self
    }

    /// The same procedure, chaining to `targets` in the order the iterator yields them.
    ///
    /// A chain target is a name, not an embedded procedure: resolution happens against the registry
    /// in [`Manifest::validate`], so a declaration can carry a target that does not resolve and be
    /// told so. Duplicates are kept as declared; the announcement collection deduplicates by event.
    #[must_use]
    pub fn with_chain<I, S>(mut self, targets: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.chain = targets.into_iter().map(Into::into).collect();
        self
    }

    /// The same procedure, announcing `announcements` in the order the iterator yields them.
    #[must_use]
    pub fn with_announcements<I>(mut self, announcements: I) -> Self
    where
        I: IntoIterator<Item = Announcement>,
    {
        self.announces = announcements.into_iter().collect();
        self
    }

    /// The procedure's canonical name.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The operation that realises it.
    #[must_use]
    pub fn operation(&self) -> Operation {
        self.operation
    }

    /// The declared success state.
    #[must_use]
    pub fn success(&self) -> EndState {
        self.success
    }

    /// The declared failure state.
    #[must_use]
    pub fn failure(&self) -> EndState {
        self.failure
    }

    /// The chained procedures, in declared order.
    #[must_use]
    pub fn chain(&self) -> &[String] {
        &self.chain
    }

    /// The announcements, in declared order.
    #[must_use]
    pub fn announcements(&self) -> &[Announcement] {
        &self.announces
    }
}

/// The end-state one system must reach, stated as a plain-data predicate.
///
/// `fields` is the set of identifier keys the system must carry to count as converged, and
/// `procedure` is a backward reference into the registry. Both are declarations; nothing here holds
/// an observed value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DesiredState {
    system: String,
    fields: Vec<String>,
    procedure: Option<String>,
}

impl DesiredState {
    /// The desired state of the system named `system`, with no required fields and no procedure.
    ///
    /// # Errors
    ///
    /// [`Refusal::EmptyField`] when the name is empty or whitespace only.
    pub fn new(system: impl Into<String>) -> Result<Self, Refusal> {
        let system = system.into();
        require("system name", &system)?;
        Ok(Self {
            system,
            fields: Vec::new(),
            procedure: None,
        })
    }

    /// The same state, requiring `fields` in the order the iterator yields them.
    #[must_use]
    pub fn with_fields<I, S>(mut self, fields: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.fields = fields.into_iter().map(Into::into).collect();
        self
    }

    /// The same state, naming the procedure that converges it.
    #[must_use]
    pub fn with_procedure(mut self, procedure: impl Into<String>) -> Self {
        self.procedure = Some(procedure.into());
        self
    }

    /// The system this state declares.
    #[must_use]
    pub fn system(&self) -> &str {
        &self.system
    }

    /// The identifier keys the system must carry, in declared order.
    #[must_use]
    pub fn fields(&self) -> &[String] {
        &self.fields
    }

    /// The procedure that converges this system, when one is declared.
    #[must_use]
    pub fn procedure(&self) -> Option<&str> {
        self.procedure.as_deref()
    }

    /// The declared fields `identifiers` does not satisfy, in declared order.
    ///
    /// A field is satisfied when it is present at a value that is not empty. A field that is absent,
    /// empty or whitespace only is reported here, which is what a failed verdict carries so a caller
    /// can say which field stopped the system converging.
    #[must_use]
    pub fn unsatisfied_fields(&self, identifiers: &Identifiers) -> Vec<String> {
        self.fields
            .iter()
            .filter(|field| {
                identifiers
                    .get(field.as_str())
                    .is_none_or(|value| value.trim().is_empty())
            })
            .cloned()
            .collect()
    }

    /// Whether `identifiers` satisfies every declared field.
    ///
    /// A declaration with no fields is trivially satisfied: it asks for nothing, so anything
    /// satisfies it. That is an answer, not a mistake - a system with no identifiers to check still
    /// has to be observed to be converged.
    #[must_use]
    pub fn satisfied_by(&self, identifiers: &Identifiers) -> bool {
        self.unsatisfied_fields(identifiers).is_empty()
    }
}

/// The kind of problem a declaration carries.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FindingCode {
    /// A desired entry's key and the system it declares disagree.
    SystemKeyMismatch,
    /// A desired entry names a procedure the registry does not hold.
    UndeclaredProcedure,
    /// A declared field name is empty or whitespace only.
    EmptyFieldName,
    /// A procedure's registry key and the name it declares disagree.
    ProcedureKeyMismatch,
    /// A procedure chains to a name the registry does not hold.
    UndeclaredChainTarget,
    /// A declared announcement carries an empty event name.
    EmptyAnnouncement,
    /// A system is declared more than once.
    DuplicateSystem,
    /// A procedure is declared more than once.
    DuplicateProcedure,
}

impl FindingCode {
    /// A stable code for this finding.
    ///
    /// A consumer routes on this string and a log line carries it. It does not change between
    /// releases of a minor version.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::SystemKeyMismatch => "system_key_mismatch",
            Self::UndeclaredProcedure => "undeclared_procedure",
            Self::EmptyFieldName => "empty_field_name",
            Self::ProcedureKeyMismatch => "procedure_key_mismatch",
            Self::UndeclaredChainTarget => "undeclared_chain_target",
            Self::EmptyAnnouncement => "empty_announcement",
            Self::DuplicateSystem => "duplicate_system",
            Self::DuplicateProcedure => "duplicate_procedure",
        }
    }
}

impl fmt::Display for FindingCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// One problem a declaration carries: a code, the thing it is about, and a message.
///
/// Findings sort ascending by subject, then code, then detail, and that order is the crate's
/// finding order: it is what makes a list of findings and the one finding a refusal selects
/// independent of the order the declaration was built in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finding {
    subject: String,
    code: FindingCode,
    detail: String,
}

impl Finding {
    /// A finding of `code` about `subject`, with a message.
    #[must_use]
    pub fn new(code: FindingCode, subject: impl Into<String>, detail: impl Into<String>) -> Self {
        Self {
            subject: subject.into(),
            code,
            detail: detail.into(),
        }
    }

    /// The thing the finding is about: a system name or a procedure name.
    #[must_use]
    pub fn subject(&self) -> &str {
        &self.subject
    }

    /// What kind of problem it is.
    #[must_use]
    pub fn code(&self) -> FindingCode {
        self.code
    }

    /// The finding's stable code string.
    #[must_use]
    pub fn code_str(&self) -> &'static str {
        self.code.as_str()
    }

    /// The message a person reads.
    #[must_use]
    pub fn detail(&self) -> &str {
        &self.detail
    }
}

impl Ord for Finding {
    fn cmp(&self, other: &Self) -> Ordering {
        self.subject
            .cmp(&other.subject)
            .then_with(|| self.code.as_str().cmp(other.code.as_str()))
            .then_with(|| self.detail.cmp(&other.detail))
    }
}

impl PartialOrd for Finding {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl fmt::Display for Finding {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.detail)
    }
}

/// One announcement as the manifest declares it, with the procedure that declared it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeclaredAnnouncement {
    procedure: String,
    announcement: Announcement,
}

impl DeclaredAnnouncement {
    /// The procedure that declared this announcement.
    #[must_use]
    pub fn procedure(&self) -> &str {
        &self.procedure
    }

    /// The announced event name.
    #[must_use]
    pub fn event(&self) -> &str {
        self.announcement.event()
    }

    /// The schema or version hint, when one was declared.
    #[must_use]
    pub fn schema(&self) -> Option<&str> {
        self.announcement.schema()
    }

    /// The declaration itself.
    #[must_use]
    pub fn announcement(&self) -> &Announcement {
        &self.announcement
    }
}

impl fmt::Display for DeclaredAnnouncement {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.procedure, self.announcement)
    }
}

/// A declaration: desired state per system, and the procedure registry.
///
/// Both maps are ordered, so a traversal is stable; [`Manifest::validate`] sorts its findings on top
/// of that so the answer does not depend on the order entries were inserted in.
///
/// There is no default manifest and no system list. A caller declares the systems it runs; this
/// crate has no opinion about what they are called.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Manifest {
    desired: BTreeMap<String, DesiredState>,
    procedures: BTreeMap<String, Procedure>,
    /// Keys declared more than once.
    ///
    /// A map keeps the last declaration and forgets the first, so a duplicate would otherwise be
    /// invisible: the manifest validated would silently be a different manifest from the one written.
    /// The keys are kept aside and reported, which is what makes admission fail closed on a
    /// duplicate instead of quietly admitting whichever came second.
    duplicate_systems: BTreeSet<String>,
    duplicate_procedures: BTreeSet<String>,
}

impl Manifest {
    /// An empty declaration: no system, no procedure.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// A declaration built from declarations, keyed by the system each one names and the name each
    /// procedure carries.
    ///
    /// This is the honest keying, and it is why a manifest built this way cannot carry a key
    /// mismatch. [`Manifest::insert_desired`] and [`Manifest::insert_procedure`] key explicitly, for
    /// a manifest read from a document whose keys are not derived from the declarations.
    #[must_use]
    pub fn from_declarations(
        desired: impl IntoIterator<Item = DesiredState>,
        procedures: impl IntoIterator<Item = Procedure>,
    ) -> Self {
        let mut manifest = Self::new();
        for state in desired {
            let key = state.system().to_owned();
            manifest.insert_desired(key, state);
        }
        for procedure in procedures {
            let key = procedure.name().to_owned();
            manifest.insert_procedure(key, procedure);
        }
        manifest
    }

    /// Declare `state` under the key `key`, answering the state it replaced.
    ///
    /// A replacement is recorded as a duplicate and reported by [`Self::validate`], so a manifest
    /// built from a document that names the same system twice is refused rather than admitted as
    /// whichever declaration happened to be written last.
    pub fn insert_desired(
        &mut self,
        key: impl Into<String>,
        state: DesiredState,
    ) -> Option<DesiredState> {
        let key = key.into();
        let replaced = self.desired.insert(key.clone(), state);
        if replaced.is_some() {
            self.duplicate_systems.insert(key);
        }
        replaced
    }

    /// Register `procedure` under the key `key`, answering the procedure it replaced.
    ///
    /// A replacement is recorded as a duplicate for the same reason as [`Self::insert_desired`].
    pub fn insert_procedure(
        &mut self,
        key: impl Into<String>,
        procedure: Procedure,
    ) -> Option<Procedure> {
        let key = key.into();
        let replaced = self.procedures.insert(key.clone(), procedure);
        if replaced.is_some() {
            self.duplicate_procedures.insert(key);
        }
        replaced
    }

    /// Amend `state` under a key that is already declared.
    ///
    /// Declaring a key twice is a finding; amending one is not. A caller holding a manifest and
    /// changing part of it means the second, so this does not record a duplicate. It answers the
    /// state it replaced, and `None` when the key was not declared - which is an insert by another
    /// name, and deliberately gives no duplicate signal either, because the key was never declared
    /// twice.
    pub fn replace_desired(
        &mut self,
        key: impl Into<String>,
        state: DesiredState,
    ) -> Option<DesiredState> {
        self.desired.insert(key.into(), state)
    }

    /// Amend `procedure` under a key that is already declared, on the same terms as
    /// [`Self::replace_desired`].
    pub fn replace_procedure(
        &mut self,
        key: impl Into<String>,
        procedure: Procedure,
    ) -> Option<Procedure> {
        self.procedures.insert(key.into(), procedure)
    }

    /// The desired state per system.
    #[must_use]
    pub fn desired(&self) -> &BTreeMap<String, DesiredState> {
        &self.desired
    }

    /// The procedure registry.
    #[must_use]
    pub fn procedures(&self) -> &BTreeMap<String, Procedure> {
        &self.procedures
    }

    /// The declared system names, ascending.
    pub fn systems(&self) -> impl DoubleEndedIterator<Item = &str> {
        self.desired.keys().map(String::as_str)
    }

    /// Every finding the declaration earns, sorted by subject, then code, then detail.
    ///
    /// An empty answer means the declaration is sound: every procedure reference resolves in both
    /// directions, no field name is blank, and no announcement is nameless. The list is a set with a
    /// stated order, so the same declaration answers the same list however it was assembled.
    #[must_use]
    pub fn validate(&self) -> Vec<Finding> {
        let mut findings = Vec::new();

        // Declared twice is a declaration this manifest cannot honour: the map kept one of them and
        // the other is gone, so there is no reading of the document under which both are satisfied.
        for key in &self.duplicate_systems {
            findings.push(Finding::new(
                FindingCode::DuplicateSystem,
                key.as_str(),
                format!("system {key:?} is declared more than once"),
            ));
        }
        for key in &self.duplicate_procedures {
            findings.push(Finding::new(
                FindingCode::DuplicateProcedure,
                key.as_str(),
                format!("procedure {key:?} is declared more than once"),
            ));
        }

        for (key, state) in &self.desired {
            if state.system() != key {
                findings.push(Finding::new(
                    FindingCode::SystemKeyMismatch,
                    key.as_str(),
                    format!(
                        "key {key:?} does not name the declared system {:?}",
                        state.system()
                    ),
                ));
            }
            if let Some(procedure) = state.procedure()
                && !self.procedures.contains_key(procedure)
            {
                findings.push(Finding::new(
                    FindingCode::UndeclaredProcedure,
                    key.as_str(),
                    format!("{key}: procedure {procedure:?} is not in the registry"),
                ));
            }
            for field in state.fields() {
                if field.trim().is_empty() {
                    findings.push(Finding::new(
                        FindingCode::EmptyFieldName,
                        key.as_str(),
                        format!("{key}: a declared field name is blank"),
                    ));
                }
            }
        }

        for (key, procedure) in &self.procedures {
            if procedure.name() != key {
                findings.push(Finding::new(
                    FindingCode::ProcedureKeyMismatch,
                    key.as_str(),
                    format!(
                        "procedure key {key:?} does not name the declared procedure {:?}",
                        procedure.name()
                    ),
                ));
            }
            for target in procedure.chain() {
                if !self.procedures.contains_key(target) {
                    findings.push(Finding::new(
                        FindingCode::UndeclaredChainTarget,
                        key.as_str(),
                        format!("procedure {key}: chain target {target:?} is not in the registry"),
                    ));
                }
            }
            for announcement in procedure.announcements() {
                if announcement.event().trim().is_empty() {
                    findings.push(Finding::new(
                        FindingCode::EmptyAnnouncement,
                        key.as_str(),
                        format!("procedure {key}: a declared announcement event is blank"),
                    ));
                }
            }
        }

        findings.sort();
        findings
    }

    /// The finding a caller reads when the declaration is refused: the least one under the finding
    /// order, or `None` when the declaration is sound.
    ///
    /// This is the refusal selection. When a declaration carries several problems, the one a caller
    /// is told about first is decided by the finding order, so it is the same problem whatever order
    /// the declaration was built in.
    #[must_use]
    pub fn refusal(&self) -> Option<Finding> {
        self.validate().into_iter().next()
    }

    /// Admit the declaration, or refuse it with every finding it carries.
    ///
    /// # Errors
    ///
    /// [`Refusal::InvalidManifest`] carrying the sorted findings when the declaration is not sound.
    pub fn admit(&self) -> Result<(), Refusal> {
        let findings = self.validate();
        if findings.is_empty() {
            Ok(())
        } else {
            Err(Refusal::InvalidManifest { findings })
        }
    }

    /// Whether the declaration is sound.
    #[must_use]
    pub fn is_valid(&self) -> bool {
        self.validate().is_empty()
    }

    /// Every announcement the manifest declares, ordered by procedure name and then by the order
    /// each procedure declared them in, deduplicated on the declaration itself.
    ///
    /// This is the declared set: what the manifest says should be announced, regardless of what has
    /// run. What a run actually collected is [`ProvisionReport::announcements`](crate::ProvisionReport::announcements),
    /// which is a subset - a transition that did not reach its declared success announces nothing.
    #[must_use]
    pub fn announcements(&self) -> Vec<DeclaredAnnouncement> {
        let mut seen: BTreeSet<(String, Option<String>)> = BTreeSet::new();
        let mut collected = Vec::new();
        for (name, procedure) in &self.procedures {
            for announcement in procedure.announcements() {
                let key = (
                    announcement.event().to_owned(),
                    announcement.schema().map(str::to_owned),
                );
                if seen.insert(key) {
                    collected.push(DeclaredAnnouncement {
                        procedure: name.clone(),
                        announcement: announcement.clone(),
                    });
                }
            }
        }
        collected
    }
}
