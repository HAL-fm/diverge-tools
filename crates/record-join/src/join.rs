//! The join: read three dialects, attribute every record to a subject, and say what is missing.
//!
//! The projection is a function of its inputs and nothing else. It reads the three sources in a
//! fixed order, sorts what it read, and builds one [`SubjectView`] per subject identifier that any
//! record named. Three properties fall out of that order and are worth stating, because they are
//! what makes the view checkable:
//!
//! * **A subject nobody named does not exist in the view.** A view is not a place to invent
//!   subjects any more than it is a place to invent sections.
//! * **A section with no record is [`Reason::Absent`].** It is not a default, not a `false` and not
//!   an omission from the output.
//! * **A section with two records is [`Reason::Ambiguous`].** The projection will not pick one:
//!   picking would make the view depend on which record arrived first.
//!
//! A record whose subject identifier the naming profile refuses cannot be attributed, and it is not
//! dropped either. It is listed in [`Projection::unattributed`] with the refusal, sorted, so the
//! view never quietly loses something it could not place.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use crate::dialect::{PlacementRecord, PurposeRecord, ReadinessRecord};
use crate::source::RecordSources;
use crate::{
    Dialect, Error, Placement, Purpose, Readiness, ReadinessState, Reason, Rules, Section,
    Unresolved, VIEW_SCHEMA, escape, time,
};

/// What the join needs from a raw dialect record: its identifier, and the one translation.
pub(crate) trait DialectRecord: Ord {
    /// The projection's own shape for this dialect.
    type Normalised;

    /// The record's identifier, as the dialect wrote it.
    fn id(&self) -> &str;

    /// Translate into the projection's own shape.
    fn normalise(&self, rules: &Rules) -> Result<Self::Normalised, Error>;
}

impl DialectRecord for PlacementRecord {
    type Normalised = Placement;

    fn id(&self) -> &str {
        &self.id
    }

    fn normalise(&self, rules: &Rules) -> Result<Placement, Error> {
        PlacementRecord::normalise(self, rules)
    }
}

impl DialectRecord for ReadinessRecord {
    type Normalised = Readiness;

    fn id(&self) -> &str {
        &self.id
    }

    fn normalise(&self, rules: &Rules) -> Result<Readiness, Error> {
        ReadinessRecord::normalise(self, rules)
    }
}

impl DialectRecord for PurposeRecord {
    type Normalised = Purpose;

    fn id(&self) -> &str {
        &self.id
    }

    fn normalise(&self, rules: &Rules) -> Result<Purpose, Error> {
        PurposeRecord::normalise(self, rules)
    }
}

/// One subject's three sections, joined by subject identifier.
///
/// The sections are held apart rather than flattened for exactly one reason: a flattened view loses
/// which fact came from nowhere. `readiness` answering [`Section::Unresolved`] is a statement about
/// the records; `Section::Resolved` with state [`ReadinessState::NotReady`] is a statement about the
/// subject.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SubjectView {
    /// The subject identifier every section in this view agreed on.
    pub subject: String,
    /// Where the subject sits.
    pub placement: Section<Placement>,
    /// Whether the subject may proceed.
    pub readiness: Section<Readiness>,
    /// Why the subject exists.
    pub purpose: Section<Purpose>,
}

impl SubjectView {
    /// Every section that has no value, in dialect order.
    ///
    /// Derived from the three sections rather than stored beside them, so there is no second copy of
    /// the answer to disagree with.
    pub fn unresolved(&self) -> impl Iterator<Item = &Unresolved> {
        [
            self.placement.unresolved(),
            self.readiness.unresolved(),
            self.purpose.unresolved(),
        ]
        .into_iter()
        .flatten()
    }

    /// How many sections have no value.
    #[must_use]
    pub fn unresolved_count(&self) -> usize {
        self.unresolved().count()
    }

    /// Whether every section has a value.
    #[must_use]
    pub fn is_complete(&self) -> bool {
        self.unresolved().next().is_none()
    }

    /// The recorded readiness state, when there is a readiness record.
    ///
    /// `None` means **no readiness record was found**, which is not [`ReadinessState::NotReady`].
    /// A caller deciding whether to proceed must handle the two separately; that is the whole reason
    /// this method returns an `Option` instead of a `bool`.
    #[must_use]
    pub fn readiness_state(&self) -> Option<ReadinessState> {
        self.readiness.value().map(|readiness| readiness.state)
    }
}

/// A record the projection could not attribute to a subject.
///
/// It names the dialect, the record and the subject token as written, and keeps the refusal. A view
/// that listed nothing here and silently dropped the record would be the failure this crate exists
/// to prevent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unattributed {
    /// The dialect the record arrived through.
    pub dialect: Dialect,
    /// The record's identifier, as the dialect wrote it.
    pub record: String,
    /// The subject token the record named.
    pub subject: String,
    /// Why the token is not a subject of this deployment.
    pub refusal: Error,
}

impl Unattributed {
    /// The refusal's stable code.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        self.refusal.code()
    }
}

/// One read-only view of every subject the three dialects describe.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Projection {
    as_of: String,
    subjects: Vec<SubjectView>,
    unattributed: Vec<Unattributed>,
}

impl Projection {
    /// Read the three sources and join them.
    ///
    /// `as_of` is the instant the view is taken for, supplied by the caller because this crate owns
    /// no clock. It is checked for shape and carried in the view; it is not compared with the records'
    /// own instants, because comparing them needs a calendar this crate does not own.
    ///
    /// Reading is the only thing this method does: it cannot write to a source, and it cannot fail
    /// part-way through with a half-built view, because nothing is returned until every source has
    /// been read.
    ///
    /// # Errors
    ///
    /// [`Error::InvalidTimestamp`] when `as_of` is not RFC 3339 (checked before any source is read),
    /// or [`Error::Source`] when a source cannot be read.
    pub fn read(sources: &impl RecordSources, rules: &Rules, as_of: &str) -> Result<Self, Error> {
        time::check("as_of", as_of)?;
        let mut collector = Collector {
            rules,
            placements: BTreeMap::new(),
            readiness: BTreeMap::new(),
            purposes: BTreeMap::new(),
            unattributed: Vec::new(),
        };
        for record in sources.placements()? {
            collector.attribute_placement(record);
        }
        for record in sources.readiness()? {
            collector.attribute_readiness(record);
        }
        for record in sources.purposes()? {
            collector.attribute_purpose(record);
        }
        Ok(collector.finish(as_of))
    }

    /// The instant the view was taken for, as supplied by the caller.
    #[must_use]
    pub fn as_of(&self) -> &str {
        &self.as_of
    }

    /// Every subject, in identifier order.
    #[must_use]
    pub fn subjects(&self) -> &[SubjectView] {
        &self.subjects
    }

    /// One subject's view.
    #[must_use]
    pub fn view(&self, subject: &str) -> Option<&SubjectView> {
        self.subjects
            .binary_search_by(|view| view.subject.as_str().cmp(subject))
            .ok()
            .map(|index| &self.subjects[index])
    }

    /// Every record the projection could not attribute, in a stable order.
    #[must_use]
    pub fn unattributed(&self) -> &[Unattributed] {
        &self.unattributed
    }

    /// How many subjects the view holds.
    #[must_use]
    pub fn subject_count(&self) -> usize {
        self.subjects.len()
    }

    /// How many subjects have at least one unresolved section.
    #[must_use]
    pub fn incomplete_count(&self) -> usize {
        self.subjects
            .iter()
            .filter(|view| !view.is_complete())
            .count()
    }

    /// How many sections across the whole view have no value.
    #[must_use]
    pub fn unresolved_count(&self) -> usize {
        self.subjects
            .iter()
            .map(SubjectView::unresolved_count)
            .sum()
    }

    /// Whether the view holds nothing at all.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.subjects.is_empty() && self.unattributed.is_empty()
    }

    /// Render the view as one fact per line, in a canonical order.
    ///
    /// Two projections of the same records render to the same bytes whatever order the records were
    /// supplied in, which is what a determinism test asserts and what makes a diff of two views a
    /// diff of two facts. Free text is escaped so a fact never spans a line, and the whole rendering
    /// is ASCII.
    #[must_use]
    pub fn render(&self) -> String {
        let mut out = String::new();
        let _ = writeln!(out, "{VIEW_SCHEMA}");
        let _ = writeln!(out, "as-of {}", escape(&self.as_of));
        for view in &self.subjects {
            let _ = writeln!(out, "subject {}", escape(&view.subject));
            render_section(&mut out, "placement", &view.placement, |placement| {
                format!(
                    "{} site={} host={} state={} at={}",
                    escape(&placement.record),
                    escape(&placement.site),
                    placement
                        .host
                        .as_deref()
                        .map_or_else(|| "none".to_owned(), escape),
                    placement.state,
                    escape(&placement.recorded_at)
                )
            });
            render_section(&mut out, "readiness", &view.readiness, |readiness| {
                format!(
                    "{} state={} checked={} criteria={}",
                    escape(&readiness.record),
                    readiness.state,
                    escape(&readiness.checked_at),
                    readiness
                        .criteria
                        .iter()
                        .map(|criterion| escape(criterion))
                        .collect::<Vec<_>>()
                        .join(",")
                )
            });
            render_section(&mut out, "purpose", &view.purpose, |purpose| {
                format!(
                    "{} statement={} by={} at={}",
                    escape(&purpose.record),
                    escape(&purpose.statement),
                    purpose
                        .declared_by
                        .as_deref()
                        .map_or_else(|| "none".to_owned(), escape),
                    escape(&purpose.declared_at)
                )
            });
        }
        for record in &self.unattributed {
            let _ = writeln!(
                out,
                "unattributed {} {} subject={} {}: {}",
                record.dialect,
                escape(&record.record),
                escape(&record.subject),
                record.refusal.code(),
                escape(&record.refusal.to_string())
            );
        }
        let _ = writeln!(
            out,
            "subjects {} incomplete {} unresolved {} unattributed {}",
            self.subjects.len(),
            self.incomplete_count(),
            self.unresolved_count(),
            self.unattributed.len()
        );
        out
    }
}

/// Render one section, resolved or not, on one line.
fn render_section<T>(
    out: &mut String,
    name: &str,
    section: &Section<T>,
    body: impl Fn(&T) -> String,
) {
    match section {
        Section::Resolved(value) => {
            let _ = writeln!(out, "  {name} resolved {}", body(value));
        }
        Section::Unresolved(unresolved) => match &unresolved.reason {
            Reason::Absent => {
                let _ = writeln!(out, "  {name} unresolved absent");
            }
            Reason::Ambiguous { records } => {
                let _ = writeln!(
                    out,
                    "  {name} unresolved ambiguous records={}",
                    records
                        .iter()
                        .map(|record| escape(record))
                        .collect::<Vec<_>>()
                        .join(",")
                );
            }
            Reason::Unreadable { record, refusal } => {
                let _ = writeln!(
                    out,
                    "  {name} unresolved unreadable {} {}: {}",
                    escape(record),
                    refusal.code(),
                    escape(&refusal.to_string())
                );
            }
        },
    }
}

/// Records grouped by the subject they name, before the sections are decided.
struct Collector<'a> {
    rules: &'a Rules,
    placements: BTreeMap<String, Vec<PlacementRecord>>,
    readiness: BTreeMap<String, Vec<ReadinessRecord>>,
    purposes: BTreeMap<String, Vec<PurposeRecord>>,
    unattributed: Vec<Unattributed>,
}

impl Collector<'_> {
    fn attribute_placement(&mut self, record: PlacementRecord) {
        match self.rules.subject(&record.subject) {
            Ok(()) => self
                .placements
                .entry(record.subject.clone())
                .or_default()
                .push(record),
            Err(refusal) => self.unattributed.push(Unattributed {
                dialect: Dialect::Placement,
                record: record.id,
                subject: record.subject,
                refusal,
            }),
        }
    }

    fn attribute_readiness(&mut self, record: ReadinessRecord) {
        match self.rules.subject(&record.subject) {
            Ok(()) => self
                .readiness
                .entry(record.subject.clone())
                .or_default()
                .push(record),
            Err(refusal) => self.unattributed.push(Unattributed {
                dialect: Dialect::Readiness,
                record: record.id,
                subject: record.subject,
                refusal,
            }),
        }
    }

    fn attribute_purpose(&mut self, record: PurposeRecord) {
        match self.rules.subject(&record.subject) {
            Ok(()) => self
                .purposes
                .entry(record.subject.clone())
                .or_default()
                .push(record),
            Err(refusal) => self.unattributed.push(Unattributed {
                dialect: Dialect::Purpose,
                record: record.id,
                subject: record.subject,
                refusal,
            }),
        }
    }

    fn finish(self, as_of: &str) -> Projection {
        let Collector {
            rules,
            mut placements,
            mut readiness,
            mut purposes,
            mut unattributed,
        } = self;
        let mut subjects: BTreeSet<String> = BTreeSet::new();
        subjects.extend(placements.keys().cloned());
        subjects.extend(readiness.keys().cloned());
        subjects.extend(purposes.keys().cloned());
        let views: Vec<SubjectView> = subjects
            .into_iter()
            .map(|subject| SubjectView {
                placement: join_section(
                    Dialect::Placement,
                    placements.remove(&subject).unwrap_or_default(),
                    rules,
                ),
                readiness: join_section(
                    Dialect::Readiness,
                    readiness.remove(&subject).unwrap_or_default(),
                    rules,
                ),
                purpose: join_section(
                    Dialect::Purpose,
                    purposes.remove(&subject).unwrap_or_default(),
                    rules,
                ),
                subject,
            })
            .collect();
        unattributed.sort_by(|left, right| {
            (left.dialect, left.record.as_str(), left.subject.as_str()).cmp(&(
                right.dialect,
                right.record.as_str(),
                right.subject.as_str(),
            ))
        });
        Projection {
            as_of: as_of.to_owned(),
            subjects: views,
            unattributed,
        }
    }
}

/// Decide one subject's section of one dialect from the records that named it.
///
/// The records are sorted by their whole value and then reduced to one per identifier, so the answer
/// cannot depend on which record an adapter happened to hand over first - including when two records
/// share an identifier and disagree about the body, which is a source's bug and not a tie to break.
fn join_section<T>(dialect: Dialect, mut records: Vec<T>, rules: &Rules) -> Section<T::Normalised>
where
    T: DialectRecord,
{
    records.sort();
    records.dedup_by(|left, right| left.id() == right.id());
    match records.as_slice() {
        [] => Section::Unresolved(Unresolved {
            dialect,
            reason: Reason::Absent,
        }),
        [only] => match only.normalise(rules) {
            Ok(value) => Section::Resolved(value),
            Err(refusal) => Section::Unresolved(Unresolved {
                dialect,
                reason: Reason::Unreadable {
                    record: only.id().to_owned(),
                    refusal,
                },
            }),
        },
        many => {
            let mut named: Vec<String> = many.iter().map(|record| record.id().to_owned()).collect();
            named.sort();
            Section::Unresolved(Unresolved {
                dialect,
                reason: Reason::Ambiguous { records: named },
            })
        }
    }
}
