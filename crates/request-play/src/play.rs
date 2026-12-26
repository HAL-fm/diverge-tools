//! Plays: reusable compositions of steps for the story loop.
//!
//! A [`Play`] declares an identifier, a title and an ordered set of [`Step`]s. A step says which step
//! it needs to have happened first, and may delegate to another play by identifier.
//!
//! # What is refused, and why it has to be
//!
//! * **Malformed.** No steps, no title, or two steps with one identifier: a play with no steps
//!   composes nothing, and a duplicated step makes "which one did you mean" a question every consumer
//!   would answer differently.
//! * **Names a step it does not declare.** A dependency or a delegation that no declared step answers
//!   is refused where the play is built, so no consumer of a play ever has to treat a missing node as
//!   optional.
//! * **Self-referencing.** A step that needs itself, or a step that delegates to the play it belongs
//!   to, would never terminate; both are refused at construction. A [`Playbook`] refuses the same
//!   cycle when it runs through two or more plays (A delegates to B, B delegates back to A).
//!
//! # Order is declared, and stable
//!
//! [`Play::steps_in_order`] returns a topological order of the steps that depends only on the declared
//! dependencies and, for steps that could run in either order, on the identifier's spelling. The order
//! the steps happen to be supplied in therefore does not matter, which is what makes two deployments
//! that hold the same play agree on what runs first.

use std::collections::BTreeMap;
use std::fmt;

use crate::role::RoleId;

/// One step of a play: an identifier, what must precede it, and what it may delegate to.
///
/// The role the step is performed by is the role its identifier carries, so a step cannot be named
/// one thing and performed by another.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Step {
    id: RoleId,
    needs: Vec<RoleId>,
    plays: Option<RoleId>,
}

impl Step {
    /// A step with no dependencies and no delegation.
    #[must_use]
    pub fn new(id: RoleId) -> Self {
        Self {
            id,
            needs: Vec::new(),
            plays: None,
        }
    }

    /// The same step, also needing `need` to have happened first.
    ///
    /// Dependencies are a set, not a sequence: naming the same step twice is naming it once.
    #[must_use]
    pub fn after(mut self, need: RoleId) -> Self {
        self.needs.push(need);
        self
    }

    /// The same step, delegating to `play` when it runs.
    #[must_use]
    pub fn playing(mut self, play: RoleId) -> Self {
        self.plays = Some(play);
        self
    }

    /// The step's identifier.
    #[must_use]
    pub fn id(&self) -> &RoleId {
        &self.id
    }

    /// The steps that must have happened first, as declared.
    #[must_use]
    pub fn needs(&self) -> &[RoleId] {
        &self.needs
    }

    /// The play this step delegates to, when it delegates.
    #[must_use]
    pub fn plays(&self) -> Option<&RoleId> {
        self.plays.as_ref()
    }
}

/// A reusable play: a title and the steps that compose it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Play {
    id: RoleId,
    title: String,
    steps: Vec<Step>,
    order: Vec<usize>,
}

impl Play {
    /// Build a play, checking it before it exists.
    ///
    /// # Errors
    ///
    /// [`PlayError::EmptyTitle`] for a blank title, [`PlayError::EmptyPlay`] for no steps,
    /// [`PlayError::DuplicateStep`] for one identifier declared twice, [`PlayError::UndeclaredStep`]
    /// for a dependency no step answers, [`PlayError::SelfReferencingStep`] for a step that needs
    /// itself, [`PlayError::SelfReferencingPlay`] for a step that delegates to this play, and
    /// [`PlayError::StepCycle`] when the dependencies cannot be ordered at all.
    pub fn build(
        id: RoleId,
        title: impl Into<String>,
        steps: Vec<Step>,
    ) -> Result<Self, PlayError> {
        let title = title.into();
        if title.trim().is_empty() {
            return Err(PlayError::EmptyTitle { play: id.text() });
        }
        if steps.is_empty() {
            return Err(PlayError::EmptyPlay { play: id.text() });
        }
        let mut index: BTreeMap<&RoleId, usize> = BTreeMap::new();
        for (position, step) in steps.iter().enumerate() {
            if index.insert(&step.id, position).is_some() {
                return Err(PlayError::DuplicateStep {
                    play: id.text(),
                    step: step.id.text(),
                });
            }
        }
        for step in &steps {
            for need in &step.needs {
                if need == &step.id {
                    return Err(PlayError::SelfReferencingStep {
                        play: id.text(),
                        step: step.id.text(),
                    });
                }
                if !index.contains_key(need) {
                    return Err(PlayError::UndeclaredStep {
                        play: id.text(),
                        step: step.id.text(),
                        names: need.text(),
                    });
                }
            }
            if step.plays.as_ref().is_some_and(|target| *target == id) {
                return Err(PlayError::SelfReferencingPlay {
                    play: id.text(),
                    step: step.id.text(),
                });
            }
        }
        let order = order_steps(&id, &steps, &index)?;
        Ok(Self {
            id,
            title,
            steps,
            order,
        })
    }

    /// The play's identifier.
    #[must_use]
    pub fn id(&self) -> &RoleId {
        &self.id
    }

    /// The play's title.
    #[must_use]
    pub fn title(&self) -> &str {
        &self.title
    }

    /// The steps as they were declared.
    #[must_use]
    pub fn steps(&self) -> &[Step] {
        &self.steps
    }

    /// The steps in the order they run: dependencies first, then identifier order.
    pub fn steps_in_order(&self) -> impl Iterator<Item = &Step> {
        self.order
            .iter()
            .filter_map(|position| self.steps.get(*position))
    }

    /// The step with `id`, when the play declares one.
    #[must_use]
    pub fn step(&self, id: &RoleId) -> Option<&Step> {
        self.steps.iter().find(|step| &step.id == id)
    }

    /// The plays this play delegates to, one per delegating step.
    pub fn delegations(&self) -> impl Iterator<Item = &RoleId> {
        self.steps.iter().filter_map(|step| step.plays.as_ref())
    }
}

/// A set of plays, with every delegation named inside it and no cycle among them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Playbook {
    plays: Vec<Play>,
}

impl Playbook {
    /// Build a book from plays that are already valid.
    ///
    /// # Errors
    ///
    /// [`PlayError::EmptyBook`] for no plays, [`PlayError::DuplicatePlay`] for one identifier
    /// declared twice, [`PlayError::UndeclaredPlay`] for a delegation to a play the book does not
    /// hold, and [`PlayError::PlayCycle`] when delegation runs in a circle.
    pub fn new(plays: Vec<Play>) -> Result<Self, PlayError> {
        if plays.is_empty() {
            return Err(PlayError::EmptyBook);
        }
        let mut index: BTreeMap<&RoleId, usize> = BTreeMap::new();
        for (position, play) in plays.iter().enumerate() {
            if index.insert(play.id(), position).is_some() {
                return Err(PlayError::DuplicatePlay {
                    play: play.id().text(),
                });
            }
        }
        let mut indegree = vec![0usize; plays.len()];
        let mut dependents: Vec<Vec<usize>> = vec![Vec::new(); plays.len()];
        for (position, play) in plays.iter().enumerate() {
            let mut seen: Vec<usize> = Vec::new();
            for target in play.delegations() {
                match index.get(target) {
                    Some(&other) => {
                        if seen.contains(&other) {
                            continue;
                        }
                        seen.push(other);
                        indegree[position] += 1;
                        dependents[other].push(position);
                    }
                    None => {
                        return Err(PlayError::UndeclaredPlay {
                            play: play.id().text(),
                            names: target.text(),
                        });
                    }
                }
            }
        }
        let mut ready: BTreeMap<&RoleId, usize> = BTreeMap::new();
        for (position, play) in plays.iter().enumerate() {
            if indegree[position] == 0 {
                ready.insert(play.id(), position);
            }
        }
        let mut placed = vec![false; plays.len()];
        while let Some((_, position)) = ready.pop_first() {
            placed[position] = true;
            for &dependent in dependents.get(position).into_iter().flatten() {
                if let Some(entry) = indegree.get_mut(dependent) {
                    *entry = entry.saturating_sub(1);
                    if *entry == 0
                        && let Some(play) = plays.get(dependent)
                    {
                        ready.insert(play.id(), dependent);
                    }
                }
            }
        }
        // A play left unordered can only be one a delegation circle reaches, so naming the first is
        // naming a play on (or behind) the circle.
        if let Some(play) = plays
            .iter()
            .zip(&placed)
            .find_map(|(play, done)| (!*done).then_some(play))
        {
            return Err(PlayError::PlayCycle {
                play: play.id().text(),
            });
        }
        Ok(Self { plays })
    }

    /// The plays the book holds.
    #[must_use]
    pub fn plays(&self) -> &[Play] {
        &self.plays
    }

    /// The play with `id`, when the book holds one.
    #[must_use]
    pub fn play(&self, id: &RoleId) -> Option<&Play> {
        self.plays.iter().find(|play| play.id() == id)
    }

    /// Whether the book holds a play with `id`.
    #[must_use]
    pub fn contains(&self, id: &RoleId) -> bool {
        self.play(id).is_some()
    }
}

/// Order a play's steps: dependencies first, ties broken by identifier.
///
/// Kahn's algorithm with the ready set kept in identifier order, so the result is a function of the
/// declared dependencies and the identifiers alone.
fn order_steps(
    play: &RoleId,
    steps: &[Step],
    index: &BTreeMap<&RoleId, usize>,
) -> Result<Vec<usize>, PlayError> {
    let mut indegree = vec![0_usize; steps.len()];
    let mut dependents: Vec<Vec<usize>> = vec![Vec::new(); steps.len()];
    for (position, step) in steps.iter().enumerate() {
        let mut seen: Vec<usize> = Vec::new();
        for need in &step.needs {
            if let Some(&earlier) = index.get(need)
                && !seen.contains(&earlier)
            {
                seen.push(earlier);
                indegree[position] += 1;
                dependents[earlier].push(position);
            }
        }
    }
    let mut ready: BTreeMap<&RoleId, usize> = BTreeMap::new();
    for (position, step) in steps.iter().enumerate() {
        if indegree[position] == 0 {
            ready.insert(&step.id, position);
        }
    }
    let mut order = Vec::with_capacity(steps.len());
    let mut placed = vec![false; steps.len()];
    while let Some((_, position)) = ready.pop_first() {
        order.push(position);
        placed[position] = true;
        for &dependent in dependents.get(position).into_iter().flatten() {
            if let Some(entry) = indegree.get_mut(dependent) {
                *entry = entry.saturating_sub(1);
                if *entry == 0
                    && let Some(step) = steps.get(dependent)
                {
                    ready.insert(&step.id, dependent);
                }
            }
        }
    }
    if let Some(step) = steps
        .iter()
        .zip(&placed)
        .find_map(|(step, done)| (!*done).then_some(step))
    {
        return Err(PlayError::StepCycle {
            play: play.text(),
            step: step.id.text(),
        });
    }
    Ok(order)
}

/// Why a play or a playbook was refused.
///
/// Every variant carries a stable [`code`](Self::code). A refusal here means the play was never built,
/// or the book never assembled, so nothing downstream has to carry a malformed composition.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlayError {
    /// A book with no plays composes nothing.
    EmptyBook,
    /// A play with no steps composes nothing.
    EmptyPlay {
        /// The play that was refused.
        play: String,
    },
    /// A play with a blank title cannot be named in a loop.
    EmptyTitle {
        /// The play that was refused.
        play: String,
    },
    /// Two plays in one book share an identifier.
    DuplicatePlay {
        /// The identifier declared twice.
        play: String,
    },
    /// Two steps of one play share an identifier.
    DuplicateStep {
        /// The play that was refused.
        play: String,
        /// The identifier declared twice.
        step: String,
    },
    /// A step depends on a step the play does not declare.
    UndeclaredStep {
        /// The play that was refused.
        play: String,
        /// The step that named it.
        step: String,
        /// The identifier that is not declared.
        names: String,
    },
    /// A step delegates to a play the book does not hold.
    UndeclaredPlay {
        /// The play that was refused.
        play: String,
        /// The identifier that is not declared.
        names: String,
    },
    /// A step depends on itself.
    SelfReferencingStep {
        /// The play that was refused.
        play: String,
        /// The step that depends on itself.
        step: String,
    },
    /// A step delegates to the play it belongs to.
    SelfReferencingPlay {
        /// The play that was refused.
        play: String,
        /// The step that delegates to it.
        step: String,
    },
    /// The dependencies among a play's steps run in a circle.
    StepCycle {
        /// The play that was refused.
        play: String,
        /// A step that never becomes ready.
        step: String,
    },
    /// Delegation between plays runs in a circle.
    PlayCycle {
        /// A play that never becomes ready.
        play: String,
    },
}

impl PlayError {
    /// A stable code for this refusal.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::EmptyBook => "empty_playbook",
            Self::EmptyPlay { .. } => "empty_play",
            Self::EmptyTitle { .. } => "empty_title",
            Self::DuplicatePlay { .. } => "duplicate_play",
            Self::DuplicateStep { .. } => "duplicate_step",
            Self::UndeclaredStep { .. } => "undeclared_step",
            Self::UndeclaredPlay { .. } => "undeclared_play",
            Self::SelfReferencingStep { .. } => "self_referencing_step",
            Self::SelfReferencingPlay { .. } => "self_referencing_play",
            Self::StepCycle { .. } => "step_cycle",
            Self::PlayCycle { .. } => "play_cycle",
        }
    }
}

impl fmt::Display for PlayError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyBook => f.write_str("the playbook holds no plays"),
            Self::EmptyPlay { play } => write!(f, "play {play:?} declares no steps"),
            Self::EmptyTitle { play } => write!(f, "play {play:?} has a blank title"),
            Self::DuplicatePlay { play } => write!(f, "play {play:?} is declared twice"),
            Self::DuplicateStep { play, step } => {
                write!(f, "play {play:?} declares step {step:?} twice")
            }
            Self::UndeclaredStep { play, step, names } => write!(
                f,
                "step {step:?} of play {play:?} depends on {names:?}, which the play does not declare"
            ),
            Self::UndeclaredPlay { play, names } => write!(
                f,
                "play {play:?} delegates to {names:?}, which the book does not hold"
            ),
            Self::SelfReferencingStep { play, step } => {
                write!(f, "step {step:?} of play {play:?} depends on itself")
            }
            Self::SelfReferencingPlay { play, step } => {
                write!(
                    f,
                    "step {step:?} of play {play:?} delegates to the play it belongs to"
                )
            }
            Self::StepCycle { play, step } => write!(
                f,
                "the steps of play {play:?} depend on each other in a circle; {step:?} never becomes ready"
            ),
            Self::PlayCycle { play } => write!(
                f,
                "plays delegate to each other in a circle; {play:?} never becomes ready"
            ),
        }
    }
}

impl std::error::Error for PlayError {}
