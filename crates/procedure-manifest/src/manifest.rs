//! The declared procedure: its steps, the hooks each one declares, and the plan a step carries.
//!
//! A declaration is checked once, when it is built, and from then on it is immutable: the fields are
//! private, the builders consume `self`, and there is no setter. So the identity a [`Procedure`]
//! holds at construction is the identity of what it holds afterwards, and the plan a step answers
//! with is the plan that was declared.
//!
//! # Roles are data
//!
//! [`ROLE_AUTHORITY`], [`ROLE_CRITERIA`] and [`ROLE_EVIDENCE`] name the three roles the contract
//! names, and they are conveniences rather than a closed set: [`Role::new`] accepts any lowercase
//! slug, and nothing in this crate compares a role against a list, branches on one, or gives one a
//! path another does not have. A hook declared under `review` runs exactly as a hook declared under
//! `evidence` does, and appears in the plan the same way.
//!
//! # One name, one place
//!
//! A step name appears once in a procedure and a hook name appears once on a step, across both
//! stages: a hook declared in both the pre-hooks and the post-hooks would be one name with two
//! places in the plan, and a plan that lists a name twice cannot say what ran when.

use std::fmt;

use crate::identity::{ChildIdentity, ProcedureIdentity, StepIdentity};
use crate::{Refusal, check_name};

/// The `authority` role, as data.
pub const ROLE_AUTHORITY: &str = "authority";

/// The `criteria` role, as data.
pub const ROLE_CRITERIA: &str = "criteria";

/// The `evidence` role, as data.
pub const ROLE_EVIDENCE: &str = "evidence";

/// Where a hook sits relative to the step's own work.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Stage {
    /// Before the work. A refusal here stops the step before it starts.
    Pre,
    /// After the work. A refusal here fails the step even though the work was done.
    Post,
}

impl Stage {
    /// The contract spelling, for a log line or an evidence record.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Pre => "pre",
            Self::Post => "post",
        }
    }

    /// Whether this is the stage that runs before the work.
    #[must_use]
    pub const fn is_pre(self) -> bool {
        matches!(self, Self::Pre)
    }
}

impl fmt::Display for Stage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// The generic role a hook is declared under.
///
/// Data, not an enumeration. The three roles the contract names have constants below so a caller
/// does not spell them by hand, and any other lowercase slug is a role with the same standing: this
/// crate never asks what a role means.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Role(String);

impl Role {
    /// The role spelled `name`.
    ///
    /// # Errors
    ///
    /// [`Refusal::EmptyField`] when `name` is empty or whitespace only, or [`Refusal::InvalidName`]
    /// when it is not a lowercase slug of at most [`NAME_MAX_BYTES`](crate::NAME_MAX_BYTES) bytes.
    pub fn new(name: impl Into<String>) -> Result<Self, Refusal> {
        let name = name.into();
        check_name("role", &name)?;
        Ok(Self(name))
    }

    /// The role as written.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Role {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// One hook, declared on one step under one role.
///
/// The hook is a name and a role, and that is all this crate knows about it: what it does is the
/// [`HookRunner`](crate::HookRunner)'s business, and the runner is given the declaration so a
/// deployment can map names onto its own behaviour without this crate learning any of them.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Hook {
    role: Role,
    name: String,
}

impl Hook {
    /// A hook named `name`, declared under `role`.
    ///
    /// # Errors
    ///
    /// Whatever [`Role::new`] refuses, or [`Refusal::InvalidName`] when the hook's own name is not a
    /// lowercase slug.
    pub fn new(role: impl Into<String>, name: impl Into<String>) -> Result<Self, Refusal> {
        let role = Role::new(role)?;
        let name = name.into();
        check_name("hook name", &name)?;
        Ok(Self { role, name })
    }

    /// The role the hook was declared under.
    #[must_use]
    pub fn role(&self) -> &Role {
        &self.role
    }

    /// The hook's own name.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }
}

impl fmt::Display for Hook {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}", self.role, self.name)
    }
}

/// A child procedure a step declares it invokes.
///
/// A reference by name, not an embedded procedure: the child is a declaration of its own, and a
/// procedure that inlined the ones it invokes could not be read as the list of what it uses.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Child {
    procedure: String,
}

impl Child {
    /// A child invoking the procedure named `procedure`.
    ///
    /// # Errors
    ///
    /// [`Refusal::EmptyField`] or [`Refusal::InvalidName`] when the name is empty or is not a
    /// lowercase slug.
    pub fn new(procedure: impl Into<String>) -> Result<Self, Refusal> {
        let procedure = procedure.into();
        check_name("child procedure", &procedure)?;
        Ok(Self { procedure })
    }

    /// The child procedure's name.
    #[must_use]
    pub fn procedure(&self) -> &str {
        &self.procedure
    }
}

/// One step of a procedure: a name, the hooks that run around it, and the children it invokes.
///
/// Built with [`Step::new`] and the `with_` methods, each of which consumes and returns the step.
/// The hooks are kept in the order they were declared, in two lists, because the plan reports that
/// order and a set would lose it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Step {
    name: String,
    pre: Vec<Hook>,
    post: Vec<Hook>,
    children: Vec<Child>,
}

impl Step {
    /// A step named `name`, with no hooks and no children.
    ///
    /// # Errors
    ///
    /// [`Refusal::EmptyField`] or [`Refusal::InvalidName`] when the name is empty or is not a
    /// lowercase slug.
    pub fn new(name: impl Into<String>) -> Result<Self, Refusal> {
        let name = name.into();
        check_name("step name", &name)?;
        Ok(Self {
            name,
            pre: Vec::new(),
            post: Vec::new(),
            children: Vec::new(),
        })
    }

    /// The step's name.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The pre-hooks, in declared order.
    #[must_use]
    pub fn pre_hooks(&self) -> &[Hook] {
        &self.pre
    }

    /// The post-hooks, in declared order.
    #[must_use]
    pub fn post_hooks(&self) -> &[Hook] {
        &self.post
    }

    /// The children, in declared order.
    #[must_use]
    pub fn children(&self) -> &[Child] {
        &self.children
    }

    /// Declare a pre-hook, after the ones already declared.
    ///
    /// # Errors
    ///
    /// [`Refusal::DuplicateHook`] when a hook of that name is already declared on this step in
    /// either stage.
    pub fn with_pre_hook(mut self, hook: Hook) -> Result<Self, Refusal> {
        self.refuse_repeat(&hook)?;
        self.pre.push(hook);
        Ok(self)
    }

    /// Declare a post-hook, after the ones already declared.
    ///
    /// # Errors
    ///
    /// [`Refusal::DuplicateHook`] when a hook of that name is already declared on this step in
    /// either stage.
    pub fn with_post_hook(mut self, hook: Hook) -> Result<Self, Refusal> {
        self.refuse_repeat(&hook)?;
        self.post.push(hook);
        Ok(self)
    }

    /// Declare a child invocation, after the ones already declared.
    ///
    /// # Errors
    ///
    /// [`Refusal::DuplicateChild`] when a child of that procedure is already declared on this step.
    pub fn with_child(mut self, child: Child) -> Result<Self, Refusal> {
        if self
            .children
            .iter()
            .any(|held| held.procedure == child.procedure)
        {
            return Err(Refusal::DuplicateChild(child.procedure));
        }
        self.children.push(child);
        Ok(self)
    }

    /// Refuse a hook name that is already declared on this step, in either stage.
    fn refuse_repeat(&self, hook: &Hook) -> Result<(), Refusal> {
        let held = self
            .pre
            .iter()
            .chain(self.post.iter())
            .any(|other| other.name == hook.name);
        if held {
            Err(Refusal::DuplicateHook(hook.name.clone()))
        } else {
            Ok(())
        }
    }
}

/// A procedure: an identifier and the steps it declares, in declared order.
///
/// The identity is derived once at construction from the validated declaration and is answered by
/// [`Procedure::identity`]. Since the fields are private and every builder consumes `self`, the
/// identity cannot drift from the declaration it names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Procedure {
    id: String,
    steps: Vec<Step>,
    identity: ProcedureIdentity,
}

impl Procedure {
    /// A procedure named `id` declaring `steps`, in the order the iterator yields them.
    ///
    /// # Errors
    ///
    /// [`Refusal::EmptyField`] or [`Refusal::InvalidName`] when the identifier is empty or is not a
    /// lowercase slug, [`Refusal::NoSteps`] when no step is declared, or
    /// [`Refusal::DuplicateStep`] when two steps share a name.
    pub fn new(
        id: impl Into<String>,
        steps: impl IntoIterator<Item = Step>,
    ) -> Result<Self, Refusal> {
        let id = id.into();
        check_name("procedure id", &id)?;
        let steps: Vec<Step> = steps.into_iter().collect();
        if steps.is_empty() {
            return Err(Refusal::NoSteps);
        }
        for (index, step) in steps.iter().enumerate() {
            if steps[..index].iter().any(|held| held.name == step.name) {
                return Err(Refusal::DuplicateStep(step.name.clone()));
            }
        }
        let fields = declaration_fields(&id, &steps);
        let borrowed: Vec<&str> = fields.iter().map(String::as_str).collect();
        Ok(Self {
            id,
            steps,
            identity: ProcedureIdentity::derive(&borrowed),
        })
    }

    /// The procedure's identifier.
    #[must_use]
    pub fn id(&self) -> &str {
        &self.id
    }

    /// The steps, in declared order.
    #[must_use]
    pub fn steps(&self) -> &[Step] {
        &self.steps
    }

    /// The identity of this declaration.
    #[must_use]
    pub fn identity(&self) -> &ProcedureIdentity {
        &self.identity
    }

    /// The step declared under `name`.
    ///
    /// # Errors
    ///
    /// [`Refusal::UndeclaredStep`] when no step of this procedure has that name. Nothing is implied:
    /// a name the declaration does not carry is a refusal, never an empty step or a near match.
    pub fn step(&self, name: &str) -> Result<StepRef<'_>, Refusal> {
        let index = self
            .steps
            .iter()
            .position(|step| step.name == name)
            .ok_or_else(|| Refusal::UndeclaredStep(name.to_owned()))?;
        let declared = &self.steps[index];
        Ok(StepRef {
            procedure: self,
            step: declared,
            index,
            identity: StepIdentity::of(&self.identity, index),
        })
    }

    /// The plan of the step declared under `name`.
    ///
    /// # Errors
    ///
    /// [`Refusal::UndeclaredStep`] when no step of this procedure has that name.
    pub fn plan(&self, name: &str) -> Result<Plan<'_>, Refusal> {
        let index = self
            .steps
            .iter()
            .position(|step| step.name == name)
            .ok_or_else(|| Refusal::UndeclaredStep(name.to_owned()))?;
        let declared = &self.steps[index];
        Ok(Plan {
            name: &declared.name,
            identity: StepIdentity::of(&self.identity, index),
            pre: &declared.pre,
            post: &declared.post,
        })
    }
}

/// The fields the procedure identity is derived from, in the order the module docs state.
fn declaration_fields(id: &str, steps: &[Step]) -> Vec<String> {
    let mut fields = vec![id.to_owned(), steps.len().to_string()];
    for step in steps {
        fields.push(step.name.clone());
        fields.push(step.pre.len().to_string());
        for hook in &step.pre {
            fields.push(hook.role.as_str().to_owned());
            fields.push(hook.name.clone());
        }
        fields.push(step.post.len().to_string());
        for hook in &step.post {
            fields.push(hook.role.as_str().to_owned());
            fields.push(hook.name.clone());
        }
        fields.push(step.children.len().to_string());
        for child in &step.children {
            fields.push(child.procedure.clone());
        }
    }
    fields
}

/// One step, seen inside the declaration that declares it: its index and its derived identity.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StepRef<'a> {
    procedure: &'a Procedure,
    step: &'a Step,
    index: usize,
    identity: StepIdentity,
}

impl<'a> StepRef<'a> {
    /// The step's name.
    #[must_use]
    pub fn name(&self) -> &'a str {
        &self.step.name
    }

    /// The identifier of the procedure that declares it.
    #[must_use]
    pub fn procedure_id(&self) -> &'a str {
        &self.procedure.id
    }

    /// The step's position in declared order, counting from zero.
    ///
    /// A position, not a sequence number: it is part of the identity because it is part of the
    /// declaration, and it never advances on its own.
    #[must_use]
    pub fn index(&self) -> usize {
        self.index
    }

    /// The step's identity, derived from the procedure identity and this position.
    #[must_use]
    pub fn identity(&self) -> &StepIdentity {
        &self.identity
    }

    /// The declaration itself, for a caller that wants its hooks.
    #[must_use]
    pub fn declaration(&self) -> &'a Step {
        self.step
    }

    /// The children this step declares, each with its derived identity.
    #[must_use]
    pub fn children(&self) -> Vec<ChildRef<'a>> {
        self.step
            .children
            .iter()
            .enumerate()
            .map(|(index, child)| ChildRef {
                child,
                index,
                identity: ChildIdentity::of(&self.identity, index, &child.procedure),
            })
            .collect()
    }

    /// The lease `holder` claims on this step.
    ///
    /// Derived from the step identity and the holder's token, so the same holder claiming the same
    /// step twice derives the same lease and a second claim is the same lease rather than a second
    /// one. There is no counter here and no clock: nothing about the claim is ambient.
    ///
    /// # Errors
    ///
    /// [`Refusal::EmptyField`] or [`Refusal::InvalidToken`] when the holder is empty, carries
    /// whitespace or a control character, or is longer than
    /// [`TOKEN_MAX_BYTES`](crate::TOKEN_MAX_BYTES).
    pub fn lease(&self, holder: &str) -> Result<crate::LeaseIdentity, Refusal> {
        crate::check_token("holder", holder)?;
        Ok(crate::LeaseIdentity::of(&self.identity, holder))
    }

    /// The plan this step carries.
    #[must_use]
    pub fn plan(&self) -> Plan<'a> {
        Plan {
            name: &self.step.name,
            identity: self.identity.clone(),
            pre: &self.step.pre,
            post: &self.step.post,
        }
    }
}

/// One child invocation, seen inside the step that declares it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChildRef<'a> {
    child: &'a Child,
    index: usize,
    identity: ChildIdentity,
}

impl<'a> ChildRef<'a> {
    /// The child procedure's name.
    #[must_use]
    pub fn procedure(&self) -> &'a str {
        &self.child.procedure
    }

    /// The child's position in the step's declared order, counting from zero.
    #[must_use]
    pub fn index(&self) -> usize {
        self.index
    }

    /// The child's identity.
    #[must_use]
    pub fn identity(&self) -> &ChildIdentity {
        &self.identity
    }
}

/// The hook plan of one step.
///
/// A view over the declaration rather than a copy of it: [`Plan::pre`] and [`Plan::post`] answer the
/// declared slices, so the order they report is the order that was written, and a plan built twice
/// from one declaration reports the same order twice.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan<'a> {
    name: &'a str,
    identity: StepIdentity,
    pre: &'a [Hook],
    post: &'a [Hook],
}

impl<'a> Plan<'a> {
    /// The step's name.
    #[must_use]
    pub fn name(&self) -> &'a str {
        self.name
    }

    /// The step's identity.
    #[must_use]
    pub fn identity(&self) -> &StepIdentity {
        &self.identity
    }

    /// The pre-hooks, in declared order.
    #[must_use]
    pub fn pre(&self) -> &'a [Hook] {
        self.pre
    }

    /// The post-hooks, in declared order.
    #[must_use]
    pub fn post(&self) -> &'a [Hook] {
        self.post
    }

    /// Every hook in the order it runs: the pre-hooks, then the post-hooks.
    pub fn hooks(&self) -> impl Iterator<Item = (Stage, &'a Hook)> {
        let pre = self.pre.iter().map(|hook| (Stage::Pre, hook));
        let post = self.post.iter().map(|hook| (Stage::Post, hook));
        pre.chain(post)
    }

    /// The hooks declared under one role, in the order they run.
    ///
    /// Roles are compared as data. A role no hook was declared under answers an empty list, which is
    /// an answer and not a refusal: a plan may legitimately declare none of a role.
    #[must_use]
    pub fn in_role(&self, role: &Role) -> Vec<(Stage, &'a Hook)> {
        self.hooks()
            .filter(|(_, hook)| hook.role() == role)
            .collect()
    }
}
