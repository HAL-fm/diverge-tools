//! What a role is worth: the depth, the context cap, and the commands it may run.
//!
//! The table is **data**, supplied by the deployment. The reference shipped one with four roles in it, and
//! those names are the deployment's — a public crate that carries them is a crate that has pre-decided who
//! its users are. What it keeps is the *arithmetic*, which is the part with opinions worth preserving:
//!
//! - Roles union rather than sum: the depth is the maximum any single role grants, not a total.
//! - An unknown role grants nothing at all — it is not an error, because a caller's role list comes from
//!   another system and growing a role in that system should not break verification.
//! - A list that grants nothing at all falls back to one designated default role, and says so by leaving
//!   `granted_by` empty, which is how a consumer tells "no role matched" from "a role matched and granted
//!   nothing".
//! - Role names are compared case-insensitively after trimming, because they arrive from a chat platform.
//! - `*` in a command list allows every command.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

/// What one role is worth.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Grant {
    /// How many hops a caller holding this role may walk from a cited node.
    pub depth: u32,
    /// The largest context the role may ask for, in tokens.
    pub context_cap_tokens: u32,
    /// The commands it may run, or `*` for all of them.
    pub commands: Vec<String>,
}

impl Grant {
    /// A grant.
    #[must_use]
    pub fn new(depth: u32, context_cap_tokens: u32, commands: Vec<String>) -> Self {
        Self {
            depth,
            context_cap_tokens,
            commands,
        }
    }
}

/// The roles a deployment recognises, and what it gives each one.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CapabilityTable {
    grants: BTreeMap<String, Grant>,
    default_role: Option<String>,
}

impl CapabilityTable {
    /// A table with no grants and no default: every role resolves to nothing, and callers are refused by the
    /// command check rather than silently given depth.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Add a grant. The role name is stored lowercased, because that is how a lookup compares it.
    #[must_use]
    pub fn with_grant(mut self, role: impl AsRef<str>, grant: Grant) -> Self {
        self.grants
            .insert(role.as_ref().trim().to_lowercase(), grant);
        self
    }

    /// Name the role a caller with no matching role is treated as.
    #[must_use]
    pub fn with_default_role(mut self, role: impl AsRef<str>) -> Self {
        self.default_role = Some(role.as_ref().trim().to_lowercase());
        self
    }

    /// The grant for a role, if the table has it.
    #[must_use]
    pub fn get(&self, role: &str) -> Option<&Grant> {
        self.grants.get(&role.trim().to_lowercase())
    }

    /// The role names the table knows.
    pub fn roles(&self) -> impl Iterator<Item = &str> {
        self.grants.keys().map(String::as_str)
    }

    /// The role a caller with nothing matching is treated as, if one is designated.
    #[must_use]
    pub fn default_role(&self) -> Option<&str> {
        self.default_role.as_deref()
    }
}

/// The capabilities a caller's roles add up to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Capabilities {
    /// The furthest depth any of the caller's roles grants.
    pub depth: u32,
    /// The largest context any of the caller's roles allows.
    pub context_cap_tokens: u32,
    /// Every command the caller's roles allow, sorted.
    pub commands: BTreeSet<String>,
    /// Which roles actually granted something, sorted. Empty means the default was applied.
    pub granted_by: Vec<String>,
}

impl Capabilities {
    /// Whether this set allows a command: `*`, the command itself, or its first word.
    #[must_use]
    pub fn allows(&self, command: &str) -> bool {
        command_allowed(command, self)
    }
}

/// The union of what a caller's roles grant.
///
/// A role list that grants nothing falls back to the table's default role. With no default designated the
/// caller gets nothing at all — which, for a table that grants nothing, is the same answer.
#[must_use]
pub fn capabilities_for<'a, I>(roles: I, table: &CapabilityTable) -> Capabilities
where
    I: IntoIterator<Item = &'a str>,
{
    let mut depth = 0;
    let mut cap = 0;
    let mut commands = BTreeSet::new();
    let mut granted_by = BTreeSet::new();

    for role in roles {
        let Some(grant) = table.get(role) else {
            continue;
        };
        depth = depth.max(grant.depth);
        cap = cap.max(grant.context_cap_tokens);
        for command in &grant.commands {
            commands.insert(command.clone());
        }
        granted_by.insert(role.trim().to_lowercase());
    }

    if depth == 0 && cap == 0 {
        let Some(default) = table.default_role() else {
            return Capabilities {
                depth: 0,
                context_cap_tokens: 0,
                commands,
                granted_by: Vec::new(),
            };
        };
        let grant = table.get(default);
        return Capabilities {
            depth: grant.map_or(0, |grant| grant.depth),
            context_cap_tokens: grant.map_or(0, |grant| grant.context_cap_tokens),
            commands: grant
                .map(|grant| grant.commands.iter().cloned().collect())
                .unwrap_or_default(),
            // The default is not a grant the caller held: leaving this empty is how a consumer tells the two
            // apart.
            granted_by: Vec::new(),
        };
    }

    Capabilities {
        depth,
        context_cap_tokens: cap,
        commands,
        granted_by: granted_by.into_iter().collect(),
    }
}

/// Whether a command is allowed by a capability set.
///
/// The rule is the reference's: `*` allows everything; otherwise the command must appear exactly, or its
/// first whitespace-separated word must. That means `/search find --all` is *not* allowed by a grant of
/// `/search find` — the arguments are part of the command, and a caller that wants a family of commands
/// grants the family's first word.
#[must_use]
pub fn command_allowed(command: &str, capabilities: &Capabilities) -> bool {
    if capabilities.commands.contains("*") {
        return true;
    }
    if capabilities.commands.contains(command) {
        return true;
    }
    match command.split_whitespace().next() {
        Some(head) => capabilities.commands.contains(head),
        None => false,
    }
}

impl fmt::Display for Capabilities {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "depth {}, {} tokens, commands [{}], granted by [{}]",
            self.depth,
            self.context_cap_tokens,
            self.commands.iter().cloned().collect::<Vec<_>>().join(", "),
            self.granted_by.join(", ")
        )
    }
}
