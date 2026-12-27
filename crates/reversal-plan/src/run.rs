//! The runs a log holds, rebuilt in file order, and the vocabulary that reads a step name.
//!
//! The reference rebuilds runs in one pass over the records it read, keyed by `run_id` and tenant,
//! and returns them in the file order of their `run_start` (activity.py, `runs_for`, lines 222-263).
//! That order is kept here, and so is the rule that an action recorded before its run's start, or
//! naming a run this log does not hold, is ignored (lines 242-243).

use crate::finding::{ActionFault, Finding};
use crate::instant::{Instant, dated_or};
use crate::record::Record;
use crate::refusal::Refusal;

/// How a step name is read from a recorded action.
///
/// The reference's rule is the token after the verb: `provision.database` and
/// `reconcile.host.healed` both record the step as the second token, not the third (activity.py,
/// lines 244-248). The
/// separator and the token's position are the caller's, because the vocabulary is the deployment's:
/// `Vocabulary::new('.', 1)` is the reference's rule, spelled out rather than built in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Vocabulary {
    separator: char,
    position: usize,
}

impl Vocabulary {
    /// A vocabulary that splits on `separator` and reads the token at `position`, counted from zero.
    #[must_use]
    pub const fn new(separator: char, position: usize) -> Self {
        Self {
            separator,
            position,
        }
    }

    /// The step name `action` records.
    ///
    /// Case is kept as recorded and a name is never normalised: two actions naming `Database` and
    /// `database` are two steps, which is what the log says.
    ///
    /// # Errors
    ///
    /// [`ActionFault::NoSeparator`] when the action holds no separator,
    /// [`ActionFault::EmptyStep`] when the token at `position` is empty.
    pub fn step(&self, action: &str) -> Result<String, ActionFault> {
        match action.split(self.separator).nth(self.position) {
            Some("") => Err(ActionFault::EmptyStep),
            Some(name) => Ok(name.to_owned()),
            None => Err(ActionFault::NoSeparator),
        }
    }
}

/// How a run came to be marked reversed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MarkBy {
    /// The explicit `rolled_back` record (activity.py, line 257).
    RolledBackRecord,
    /// A rollback receipt that reported `ok`, recognised by its `activityRef` (engine.py, line 893).
    RollbackReceipt,
}

impl MarkBy {
    /// A stable word for this source.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::RolledBackRecord => "rolled_back_record",
            Self::RollbackReceipt => "rollback_receipt",
        }
    }
}

/// The claim that a run was reversed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Mark {
    at: Option<Instant>,
    by: MarkBy,
}

impl Mark {
    /// When the reversal was recorded, when the record carried an instant.
    #[must_use]
    pub const fn at(self) -> Option<Instant> {
        self.at
    }

    /// Which record made the claim.
    #[must_use]
    pub const fn by(self) -> MarkBy {
        self.by
    }
}

/// One recorded run: what it did, in what order, and whether it has been reversed.
#[derive(Debug, Clone, PartialEq)]
pub struct Run {
    run_id: String,
    tenant: String,
    started_at: Instant,
    steps: Vec<String>,
    finished_at: Option<Instant>,
    mark: Option<Mark>,
}

impl Run {
    /// The run's id.
    #[must_use]
    pub fn run_id(&self) -> &str {
        &self.run_id
    }

    /// The tenant the run belongs to.
    #[must_use]
    pub fn tenant(&self) -> &str {
        &self.tenant
    }

    /// When the run started. A start record with no instant reads as [`Instant::ZERO`].
    #[must_use]
    pub const fn started_at(&self) -> Instant {
        self.started_at
    }

    /// The recorded steps, in recorded order, duplicates kept.
    ///
    /// Order is meaning here: the reversal plan is this list reversed, so collapsing a duplicate or
    /// sorting the list would change what the plan says. A step recorded twice is reversed twice.
    #[must_use]
    pub fn steps(&self) -> &[String] {
        &self.steps
    }

    /// When the run finished, when the log says so.
    #[must_use]
    pub const fn finished_at(&self) -> Option<Instant> {
        self.finished_at
    }

    /// The reversal mark, when the log carries one.
    #[must_use]
    pub const fn mark(&self) -> Option<Mark> {
        self.mark
    }

    /// Whether the log says this run was reversed.
    #[must_use]
    pub const fn is_reversed(&self) -> bool {
        self.mark.is_some()
    }
}

/// Every run a log holds, rebuilt once.
#[derive(Debug, Clone, PartialEq)]
pub struct Runs {
    runs: Vec<Run>,
    findings: Vec<Finding>,
}

impl Runs {
    /// Rebuild the runs from the records the caller parsed.
    ///
    /// Records are read in the order supplied, which is the file's order, and that order is what the
    /// supersession scan and the run list are built from.
    ///
    /// # Errors
    ///
    /// [`Refusal::UnreadableInstant`] when a record carries an `at` that is not a number. A record
    /// that cannot be placed in time cannot be compared with another, and supersession is a
    /// comparison, so the log is refused rather than ordered by guesswork ([gotcha
    /// 9](crate#gotchas)).
    pub fn rebuild(records: &[Record], vocabulary: &Vocabulary) -> Result<Self, Refusal> {
        let mut runs: Vec<Run> = Vec::new();
        let mut findings: Vec<Finding> = Vec::new();

        for (position, record) in records.iter().enumerate() {
            match record {
                Record::RunStart { tenant, run_id, at } => {
                    let started_at = dated_or(at, position, Instant::ZERO)?;
                    let existing = runs
                        .iter_mut()
                        .find(|run| run.tenant == *tenant && run.run_id == *run_id);
                    match existing {
                        Some(run) => {
                            findings.push(Finding::DuplicateStart {
                                tenant: tenant.clone(),
                                run_id: run_id.clone(),
                                previous: run.started_at,
                                kept: started_at,
                                dropped_steps: run.steps.len(),
                            });
                            run.started_at = started_at;
                            run.steps.clear();
                            run.finished_at = None;
                            run.mark = None;
                        }
                        None => runs.push(Run {
                            run_id: run_id.clone(),
                            tenant: tenant.clone(),
                            started_at,
                            steps: Vec::new(),
                            finished_at: None,
                            mark: None,
                        }),
                    }
                }
                Record::Action {
                    tenant,
                    run_id,
                    action,
                    at,
                } => {
                    at.resolve(position)?;
                    let Some(run) = runs
                        .iter_mut()
                        .find(|run| run.tenant == *tenant && run.run_id == *run_id)
                    else {
                        // The reference ignores an action whose run is not in the log (activity.py,
                        // line 242), and an action before its start is the same case.
                        continue;
                    };
                    match vocabulary.step(action) {
                        Ok(step) => run.steps.push(step),
                        Err(fault) => findings.push(Finding::UnparseableAction {
                            run_id: run_id.clone(),
                            action: action.clone(),
                            position,
                            fault,
                        }),
                    }
                }
                Record::RunEnd { tenant, run_id, at } => {
                    let finished_at = at.resolve(position)?;
                    if let Some(run) = runs
                        .iter_mut()
                        .find(|run| run.tenant == *tenant && run.run_id == *run_id)
                    {
                        run.finished_at = finished_at;
                    }
                }
                Record::Receipt {
                    activity_ref,
                    action,
                    result,
                    at,
                } => {
                    let written_at = at.resolve(position)?;
                    if action != "rollback" {
                        continue;
                    }
                    let Some(run) = runs.iter_mut().find(|run| run.run_id == *activity_ref) else {
                        continue;
                    };
                    match result.as_str() {
                        "ok" => {
                            run.mark = Some(Mark {
                                at: written_at,
                                by: MarkBy::RollbackReceipt,
                            });
                        }
                        "partial" => findings.push(Finding::PartialReversal {
                            run_id: activity_ref.clone(),
                            at: written_at,
                        }),
                        // A receipt that reports a failure is not evidence of anything, and the
                        // reference's branch accepted only `ok` and `partial` (activity.py, line
                        // 252).
                        _ => {}
                    }
                }
                Record::RolledBack { run_id, at } => {
                    let marked_at = at.resolve(position)?;
                    if let Some(run) = runs.iter_mut().find(|run| run.run_id == *run_id) {
                        run.mark = Some(Mark {
                            at: marked_at,
                            by: MarkBy::RolledBackRecord,
                        });
                    }
                }
            }
        }

        Ok(Self { runs, findings })
    }

    /// Every run, in the file order of its `run_start`.
    #[must_use]
    pub fn all(&self) -> &[Run] {
        &self.runs
    }

    /// Whether the log names no run at all.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.runs.is_empty()
    }

    /// How many runs the log names.
    #[must_use]
    pub fn len(&self) -> usize {
        self.runs.len()
    }

    /// Every run for one tenant, in the file order of its `run_start`.
    #[must_use]
    pub fn for_tenant(&self, tenant: &str) -> Vec<&Run> {
        self.runs
            .iter()
            .filter(|run| run.tenant == tenant)
            .collect()
    }

    /// The first run with this id, in file order.
    ///
    /// The reference searches the log's tenants in sorted order and returns the first match
    /// (activity.py, `run`, lines 265-270); a log whose run ids are unique gives the same answer
    /// either way, and file order is the order this crate can see.
    #[must_use]
    pub fn run(&self, run_id: &str) -> Option<&Run> {
        self.runs.iter().find(|run| run.run_id == run_id)
    }

    /// Everything the rebuild found that the log does not say plainly.
    #[must_use]
    pub fn findings(&self) -> &[Finding] {
        &self.findings
    }

    /// The first run for the same tenant that started strictly later than this one, in file order.
    ///
    /// This is the reference's rule exactly (activity.py, `superseded`, lines 292-306): it skips
    /// itself, compares started_at with `>`, and returns the first match in file order rather than
    /// the latest. Equal start instants do not supersede, and a later run for another tenant never
    /// does.
    #[must_use]
    pub fn superseded_by(&self, run_id: &str) -> Option<&Run> {
        let run = self.run(run_id)?;
        self.runs
            .iter()
            .filter(|other| other.run_id != run.run_id)
            .filter(|other| other.tenant == run.tenant)
            .find(|other| other.started_at > run.started_at)
    }

    /// The findings about one run.
    #[must_use]
    pub fn findings_for(&self, run_id: &str) -> Vec<Finding> {
        self.findings
            .iter()
            .filter(|finding| finding.run_id() == Some(run_id))
            .cloned()
            .collect()
    }
}
