//! Compiling a registry document, and planning a request against it.

use std::collections::{BTreeMap, BTreeSet};

use crate::{
    ArgumentSpec, Document, LoadError, NoPlan, Piece, Plan, Shape, ToolSpec, check_name, check_word,
};

/// One tool, validated and frozen: its vocabulary, its establishment order and its template.
///
/// A [`Tool`] is only ever produced by [`Registry::from_document`], so the invariants a plan relies on - a
/// non-empty template, a declared name for every piece, an establishment order that exists - hold for every
/// instance.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tool {
    name: String,
    arguments: BTreeMap<String, ArgumentSpec>,
    order: Vec<String>,
    template: Vec<Piece>,
}

impl Tool {
    /// The tool's name.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The declared vocabulary, in name order.
    pub fn arguments(&self) -> impl Iterator<Item = (&str, &ArgumentSpec)> {
        self.arguments
            .iter()
            .map(|(name, spec)| (name.as_str(), spec))
    }

    /// One declared argument, by its exact name.
    #[must_use]
    pub fn argument(&self, name: &str) -> Option<&ArgumentSpec> {
        self.arguments.get(name)
    }

    /// Whether `name` is exactly one of the names this tool declares.
    #[must_use]
    pub fn declares(&self, name: &str) -> bool {
        self.arguments.contains_key(name)
    }

    /// The template a plan is expanded from, in the order it emits.
    #[must_use]
    pub fn template(&self) -> &[Piece] {
        &self.template
    }

    /// The establishment order of the whole vocabulary.
    ///
    /// A plan lists the members this order names and a request supplied; the relative order is the same in
    /// both, because a subsequence of a topological order is a topological order.
    #[must_use]
    pub fn establishment_order(&self) -> &[String] {
        &self.order
    }
}

/// A plan registry: tools by exact name, built from a document the caller supplies.
///
/// An empty registry is not a default table. Every request against one is [`NoPlan::UnknownTool`], which is
/// the point: a deployment that has not loaded its vocabulary has not granted anything.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Registry {
    tools: BTreeMap<String, Tool>,
}

impl Registry {
    /// An empty registry. Every request against it is refused.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Validate a document into a registry.
    ///
    /// Nothing is read: the document is the value the operator built from whatever they store it in. A
    /// defect anywhere refuses the whole document, because a half-loaded vocabulary is one nobody can state.
    ///
    /// # Errors
    ///
    /// [`LoadError`] with a code for the specific defect: an empty, padded or unprintable name, a duplicate
    /// tool or argument, a malformed `argv` word, an empty or entirely conditional template, a template
    /// naming an undeclared argument, a declared argument nothing emits, a prerequisite naming nothing, a
    /// dependency cycle, an empty segment, or an optional argument reached outside a segment that guards it.
    pub fn from_document(document: &Document) -> Result<Self, LoadError> {
        let mut tools = BTreeMap::new();
        for spec in &document.tools {
            let tool = Tool::compile(spec)?;
            if tools.contains_key(tool.name()) {
                return Err(LoadError::DuplicateTool {
                    tool: tool.name().to_owned(),
                });
            }
            tools.insert(tool.name().to_owned(), tool);
        }
        Ok(Self { tools })
    }

    /// Plan a request: a tool and the arguments it was asked for, in any order.
    ///
    /// The order of `arguments` is not information. Names are checked for exact membership, the request is
    /// then held as a set, and both the `argv` and the prerequisites come from the document, so supplying
    /// the same arguments in a different order produces an identical plan.
    ///
    /// # Errors
    ///
    /// [`NoPlan`] with a code for the specific refusal: no tool name, a padded tool name, an unknown tool, an
    /// empty or duplicated argument name, a name outside the vocabulary, a missing required argument, an
    /// empty value, a switch given a value, or a value of the wrong shape.
    pub fn plan(&self, tool: &str, arguments: &[(&str, &str)]) -> Result<Plan, NoPlan> {
        if tool.trim().is_empty() {
            return Err(NoPlan::EmptyToolName);
        }
        if tool != tool.trim() {
            return Err(NoPlan::MalformedToolName {
                found: tool.to_owned(),
            });
        }
        let definition = self.tools.get(tool).ok_or_else(|| NoPlan::UnknownTool {
            tool: tool.to_owned(),
        })?;

        // Exact membership. A name is in the vocabulary or it is not; nothing here trims, folds, prefixes or
        // otherwise looks for a nearby declared name.
        let mut supplied: BTreeMap<&str, &str> = BTreeMap::new();
        for (name, value) in arguments {
            if name.is_empty() {
                return Err(NoPlan::EmptyArgumentName {
                    tool: tool.to_owned(),
                });
            }
            if !definition.declares(name) {
                return Err(NoPlan::OutOfVocabulary {
                    tool: tool.to_owned(),
                    argument: (*name).to_owned(),
                });
            }
            if supplied.insert(name, value).is_some() {
                return Err(NoPlan::DuplicateArgument {
                    tool: tool.to_owned(),
                    argument: (*name).to_owned(),
                });
            }
        }

        for (name, spec) in &definition.arguments {
            if spec.required && !supplied.contains_key(name.as_str()) {
                return Err(NoPlan::MissingArgument {
                    tool: tool.to_owned(),
                    argument: name.clone(),
                });
            }
        }

        // Shape checks in the vocabulary's own order, so which refusal a malformed request gets does not
        // depend on the order the caller listed its arguments in.
        let mut words: BTreeMap<&str, String> = BTreeMap::new();
        for (name, spec) in &definition.arguments {
            if let Some(value) = supplied.get(name.as_str()) {
                words.insert(name.as_str(), spec.shape.word_for(tool, name, value)?);
            }
        }

        let mut argv = Vec::with_capacity(definition.template.len());
        expand(&definition.template, &words, &mut argv);
        let prerequisites = definition
            .order
            .iter()
            .filter(|name| supplied.contains_key(name.as_str()))
            .cloned()
            .collect();
        Ok(Plan::new(tool.to_owned(), argv, prerequisites))
    }

    /// The tool declared under this exact name.
    #[must_use]
    pub fn tool(&self, name: &str) -> Option<&Tool> {
        self.tools.get(name)
    }

    /// How many tools the registry holds.
    #[must_use]
    pub fn len(&self) -> usize {
        self.tools.len()
    }

    /// Whether the registry holds no tools.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.tools.is_empty()
    }

    /// The declared tool names, in name order.
    pub fn tools(&self) -> impl Iterator<Item = &str> {
        self.tools.keys().map(String::as_str)
    }
}

impl Tool {
    /// Validate a tool specification, or refuse it.
    fn compile(spec: &ToolSpec) -> Result<Self, LoadError> {
        let name = check_name("tool name", &spec.name)?.to_owned();

        let mut arguments: BTreeMap<String, ArgumentSpec> = BTreeMap::new();
        for declared in &spec.arguments {
            let argument = check_name("argument name", &declared.name)?.to_owned();
            if arguments.contains_key(&argument) {
                return Err(LoadError::DuplicateArgument {
                    tool: name,
                    argument,
                });
            }
            if let Shape::Flag { word } = &declared.shape {
                check_word(&name, "a flag's word", word)?;
            }
            let mut entry = declared.clone();
            entry.name.clone_from(&argument);
            arguments.insert(argument, entry);
        }

        if spec.template.is_empty() {
            return Err(LoadError::EmptyTemplate { tool: name });
        }
        let mut guards = Vec::new();
        let mut reached_unconditionally = BTreeSet::new();
        check_pieces(
            &name,
            &arguments,
            &spec.template,
            &mut guards,
            &mut reached_unconditionally,
        )?;

        let mut used = BTreeSet::new();
        collect_used(&spec.template, &mut used);
        if let Some(unused) = arguments.keys().find(|declared| !used.contains(*declared)) {
            return Err(LoadError::UnusedArgument {
                tool: name,
                argument: unused.clone(),
            });
        }

        // A required argument met only under an optional guard can be supplied by the caller and still
        // be left out of argv, because the segment that emits it need not be emitted at all. It is
        // refused at load rather than at plan time: the vocabulary is wrong, not the request. This runs
        // after the unused check, which owns the arguments the template never emits at all.
        let can_vanish = arguments
            .iter()
            .find(|(declared, spec)| spec.required && !reached_unconditionally.contains(*declared))
            .map(|(declared, _)| declared.clone());
        if let Some(argument) = can_vanish {
            return Err(LoadError::RequiredUnderOptionalGuard {
                tool: name,
                argument,
            });
        }

        for (argument, declared) in &arguments {
            for prerequisite in &declared.after {
                if !arguments.contains_key(prerequisite) {
                    return Err(LoadError::UnknownPrerequisite {
                        tool: name,
                        argument: argument.clone(),
                        prerequisite: prerequisite.clone(),
                    });
                }
            }
        }

        let order = establishment_order(&arguments)
            .ok_or_else(|| LoadError::PrerequisiteCycle { tool: name.clone() })?;

        if !emits_unconditionally(&spec.template, &arguments) {
            return Err(LoadError::EmptyTemplate { tool: name });
        }

        Ok(Self {
            name,
            arguments,
            order,
            template: spec.template.clone(),
        })
    }
}

/// Check every piece: its words are printable, its names are declared, an optional argument is only
/// ever reached under a guard that names it, and a required argument is reachable without one.
///
/// `reached_unconditionally` collects every argument the walk reaches while no *optional* guard is
/// active. A segment guarded by an optional argument is emitted only when that guard is supplied, so an
/// argument met inside one is not reachable on every request; the caller of this function refuses a
/// required argument that never appears outside such a segment.
fn check_pieces(
    tool: &str,
    arguments: &BTreeMap<String, ArgumentSpec>,
    pieces: &[Piece],
    guards: &mut Vec<String>,
    reached_unconditionally: &mut BTreeSet<String>,
) -> Result<(), LoadError> {
    for piece in pieces {
        match piece {
            Piece::Word(word) => check_word(tool, "a template word", word)?,
            Piece::Argument(name) => {
                let spec = arguments.get(name.as_str()).ok_or_else(|| {
                    LoadError::UnknownTemplateArgument {
                        tool: tool.to_owned(),
                        argument: name.clone(),
                    }
                })?;
                let guarded = guards.iter().any(|guard| guard == name);
                if !spec.required && !guarded {
                    return Err(LoadError::UnguardedOptional {
                        tool: tool.to_owned(),
                        argument: name.clone(),
                    });
                }
                if !guards
                    .iter()
                    .any(|guard| guard_is_optional(arguments, guard))
                {
                    reached_unconditionally.insert(name.clone());
                }
            }
            Piece::Segment { when, emit } => {
                if when.is_empty() || emit.is_empty() {
                    return Err(LoadError::EmptySegment {
                        tool: tool.to_owned(),
                    });
                }
                for name in when {
                    if !arguments.contains_key(name.as_str()) {
                        return Err(LoadError::UnknownTemplateArgument {
                            tool: tool.to_owned(),
                            argument: name.clone(),
                        });
                    }
                }
                let depth = guards.len();
                guards.extend(when.iter().cloned());
                let checked = check_pieces(tool, arguments, emit, guards, reached_unconditionally);
                guards.truncate(depth);
                checked?;
            }
        }
    }
    Ok(())
}

/// Whether a guard argument need not be supplied, so its segment may not be emitted.
fn guard_is_optional(arguments: &BTreeMap<String, ArgumentSpec>, guard: &str) -> bool {
    arguments.get(guard).is_some_and(|spec| !spec.required)
}

/// Every argument name a piece emits, so a declaration nothing emits can be refused.
fn collect_used(pieces: &[Piece], used: &mut BTreeSet<String>) {
    for piece in pieces {
        match piece {
            Piece::Word(_) => {}
            Piece::Argument(name) => {
                used.insert(name.clone());
            }
            Piece::Segment { emit, .. } => collect_used(emit, used),
        }
    }
}

/// Whether some word is emitted whatever the request supplies.
///
/// A template whose every piece depends on an optional argument would expand to nothing for a request that
/// supplies none of them, and an empty `argv` is the value this crate refuses to hand a caller.
fn emits_unconditionally(pieces: &[Piece], arguments: &BTreeMap<String, ArgumentSpec>) -> bool {
    pieces.iter().any(|piece| match piece {
        Piece::Word(_) => true,
        Piece::Argument(name) => arguments
            .get(name.as_str())
            .is_some_and(|spec| spec.required),
        Piece::Segment { .. } => false,
    })
}

/// Expand the template into `argv`, one word per emitted piece.
///
/// The walk is over the template and the set of supplied arguments, never over a map, so the result is a
/// function of the document and of which arguments were supplied - not of their order, and not of any hash
/// seed.
fn expand(pieces: &[Piece], words: &BTreeMap<&str, String>, argv: &mut Vec<String>) {
    for piece in pieces {
        match piece {
            Piece::Word(word) => argv.push(word.clone()),
            Piece::Argument(name) => {
                if let Some(word) = words.get(name.as_str()) {
                    argv.push(word.clone());
                }
            }
            Piece::Segment { when, emit } => {
                if when.iter().all(|name| words.contains_key(name.as_str())) {
                    expand(emit, words, argv);
                }
            }
        }
    }
}

/// The declared establishment order: a topological sort over the `after` edges.
///
/// The tie-break is the argument's name, so the order is a property of the edges rather than of the order
/// the document or the caller listed anything in. `None` means no order exists, which is a cycle.
fn establishment_order(arguments: &BTreeMap<String, ArgumentSpec>) -> Option<Vec<String>> {
    let mut dependents: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    let mut indegree: BTreeMap<&str, usize> =
        arguments.keys().map(|name| (name.as_str(), 0)).collect();

    for (name, spec) in arguments {
        let mut seen: BTreeSet<&str> = BTreeSet::new();
        for prerequisite in &spec.after {
            let prerequisite = prerequisite.as_str();
            // A repeated edge in one declaration is one edge.
            if !seen.insert(prerequisite) {
                continue;
            }
            dependents
                .entry(prerequisite)
                .or_default()
                .insert(name.as_str());
            *indegree.get_mut(name.as_str())? += 1;
        }
    }

    let mut ready: BTreeSet<&str> = indegree
        .iter()
        .filter(|(_, degree)| **degree == 0)
        .map(|(name, _)| *name)
        .collect();
    let mut order = Vec::with_capacity(arguments.len());
    while let Some(next) = ready.iter().next().copied() {
        ready.remove(next);
        order.push(next.to_owned());
        if let Some(set) = dependents.get(next) {
            for dependent in set {
                let degree = indegree.get_mut(dependent)?;
                *degree -= 1;
                if *degree == 0 {
                    ready.insert(dependent);
                }
            }
        }
    }

    (order.len() == arguments.len()).then_some(order)
}
