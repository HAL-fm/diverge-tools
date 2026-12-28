//! Deployment policy, as data.
//!
//! Every vocabulary this crate compares against is the caller's: the clients that may answer, the
//! clients that may send, the one room it speaks in, the send limit, the queue cap, the maximum text
//! length, the relayed-list cap, and the placeholder text that means a request never expires. The
//! defaults are neutral spellings of those roles, nothing else.

use std::collections::BTreeSet;

use crate::refusal::Refusal;

/// The clients that may answer by default: the two a human signs in with.
pub const DEFAULT_ANSWER_CLIENTS: [&str; 2] = ["diverge:client:console", "diverge:client:human"];

/// The one room a send may name by default.
pub const DEFAULT_ROOM: &str = "!room:example";

/// Messages per minute by default.
pub const DEFAULT_SEND_LIMIT: usize = 3;

/// Pending requests kept by default.
pub const DEFAULT_QUEUE_CAP: usize = 200;

/// Characters in one message by default.
pub const DEFAULT_MAX_TEXT: usize = 32_000;

/// Relayed answers kept by default.
pub const DEFAULT_RELAYED_CAP: usize = 500;

/// The stored expiry text that means a request never expires.
///
/// The reference writes this placeholder when the relay queues a frame (`relay.py::reader`, line
/// 98) and never reads it back. It is policy here, so a deployment that spells it differently says
/// so once.
pub const DEFAULT_NEVER_EXPIRES: &str = "when the asker gives up";

/// One act a client set gates.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Rule {
    /// Recording an answer.
    Answer,
    /// Sending a message.
    Send,
}

impl Rule {
    /// The policy field that names this rule's clients.
    pub(crate) const fn field(self) -> &'static str {
        match self {
            Self::Answer => "answer_clients",
            Self::Send => "send_clients",
        }
    }
}

/// A policy before it has been checked.
///
/// A caller fills this in from its own configuration file and hands it to [`Policy::from_spec`].
/// `send_clients: None` means the send set is the answer set, which is the reference's default
/// (`server.py`, lines 60-62: `",".join(sorted(ANSWER_CLIENTS))`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PolicySpec {
    /// The clients that may answer.
    pub answer_clients: Vec<String>,
    /// The clients that may send, or `None` for the answer clients.
    pub send_clients: Option<Vec<String>>,
    /// The one room a send may name, or `None` when none is configured.
    pub room: Option<String>,
    /// Messages per minute.
    pub send_limit: usize,
    /// Pending requests kept.
    pub queue_cap: usize,
    /// Characters in one message.
    pub max_text: usize,
    /// Relayed answers kept.
    pub relayed_cap: usize,
    /// The stored expiry text that means a request never expires.
    pub never_expires: String,
}

impl Default for PolicySpec {
    fn default() -> Self {
        Self {
            answer_clients: DEFAULT_ANSWER_CLIENTS
                .iter()
                .map(|client| (*client).to_owned())
                .collect(),
            send_clients: None,
            room: Some(DEFAULT_ROOM.to_owned()),
            send_limit: DEFAULT_SEND_LIMIT,
            queue_cap: DEFAULT_QUEUE_CAP,
            max_text: DEFAULT_MAX_TEXT,
            relayed_cap: DEFAULT_RELAYED_CAP,
            never_expires: DEFAULT_NEVER_EXPIRES.to_owned(),
        }
    }
}

/// The checked policy a queue, a send and a relay pass decide against.
///
/// Construct one through [`Policy::from_spec`] (which refuses a blank client, a zero limit, a zero
/// cap or a zero text bound) or take [`Policy::standard`]. Nothing is read from the environment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Policy {
    answer_clients: BTreeSet<String>,
    send_clients: BTreeSet<String>,
    room: Option<String>,
    send_limit: usize,
    queue_cap: usize,
    max_text: usize,
    relayed_cap: usize,
    never_expires: String,
}

impl Policy {
    /// The neutral defaults, valid by construction.
    #[must_use]
    pub fn standard() -> Self {
        let answer_clients: BTreeSet<String> = DEFAULT_ANSWER_CLIENTS
            .iter()
            .map(|client| (*client).to_owned())
            .collect();
        Self {
            send_clients: answer_clients.clone(),
            answer_clients,
            room: Some(DEFAULT_ROOM.to_owned()),
            send_limit: DEFAULT_SEND_LIMIT,
            queue_cap: DEFAULT_QUEUE_CAP,
            max_text: DEFAULT_MAX_TEXT,
            relayed_cap: DEFAULT_RELAYED_CAP,
            never_expires: DEFAULT_NEVER_EXPIRES.to_owned(),
        }
    }

    /// Check a specification.
    ///
    /// Refused: a client id that is blank once trimmed ([`Refusal::ClientIdBlank`]), a send limit,
    /// queue cap, maximum text length or relayed cap of zero ([`Refusal::SendLimitZero`],
    /// [`Refusal::QueueCapZero`], [`Refusal::MaxTextZero`], [`Refusal::RelayedCapZero`]). A room of
    /// the empty string means no room is configured, as the reference's empty environment value does
    /// (measured: an empty value falls back to the process environment, which is then absent).
    /// A room is otherwise kept byte for byte.
    pub fn from_spec(spec: PolicySpec) -> Result<Self, Refusal> {
        let answer_clients = checked_clients(&spec.answer_clients, Rule::Answer.field())?;
        let send_clients = match &spec.send_clients {
            Some(clients) => checked_clients(clients, Rule::Send.field())?,
            None => answer_clients.clone(),
        };
        if spec.send_limit == 0 {
            return Err(Refusal::SendLimitZero);
        }
        if spec.queue_cap == 0 {
            return Err(Refusal::QueueCapZero);
        }
        if spec.max_text == 0 {
            return Err(Refusal::MaxTextZero);
        }
        if spec.relayed_cap == 0 {
            return Err(Refusal::RelayedCapZero);
        }
        Ok(Self {
            answer_clients,
            send_clients,
            room: spec.room.filter(|room| !room.is_empty()),
            send_limit: spec.send_limit,
            queue_cap: spec.queue_cap,
            max_text: spec.max_text,
            relayed_cap: spec.relayed_cap,
            never_expires: spec.never_expires,
        })
    }

    /// The clients that may answer, sorted.
    #[must_use]
    pub fn answer_clients(&self) -> Vec<&str> {
        self.answer_clients.iter().map(String::as_str).collect()
    }

    /// The clients that may send, sorted.
    #[must_use]
    pub fn send_clients(&self) -> Vec<&str> {
        self.send_clients.iter().map(String::as_str).collect()
    }

    /// The one room a send may name, when one is configured.
    #[must_use]
    pub fn room(&self) -> Option<&str> {
        self.room.as_deref()
    }

    /// Messages per minute.
    #[must_use]
    pub const fn send_limit(&self) -> usize {
        self.send_limit
    }

    /// Pending requests kept.
    #[must_use]
    pub const fn queue_cap(&self) -> usize {
        self.queue_cap
    }

    /// Characters in one message.
    #[must_use]
    pub const fn max_text(&self) -> usize {
        self.max_text
    }

    /// Relayed answers kept.
    #[must_use]
    pub const fn relayed_cap(&self) -> usize {
        self.relayed_cap
    }

    /// The stored expiry text that means a request never expires.
    #[must_use]
    pub fn never_expires(&self) -> &str {
        &self.never_expires
    }

    /// Whether a verified client may perform `rule`.
    pub(crate) fn admits(&self, rule: Rule, client: &str) -> bool {
        !client.is_empty() && self.clients(rule).contains(client)
    }

    /// The clients `rule` gates, sorted.
    pub(crate) fn clients(&self, rule: Rule) -> &BTreeSet<String> {
        match rule {
            Rule::Answer => &self.answer_clients,
            Rule::Send => &self.send_clients,
        }
    }

    /// The clients `rule` gates, sorted and joined for a message.
    pub(crate) fn allowed_text(&self, rule: Rule) -> String {
        self.clients(rule)
            .iter()
            .cloned()
            .collect::<Vec<String>>()
            .join(", ")
    }
}

impl Default for Policy {
    fn default() -> Self {
        Self::standard()
    }
}

/// A client list, with a blank entry refused.
fn checked_clients(clients: &[String], field: &'static str) -> Result<BTreeSet<String>, Refusal> {
    let mut checked = BTreeSet::new();
    for client in clients {
        if client.trim().is_empty() {
            return Err(Refusal::ClientIdBlank { field });
        }
        checked.insert(client.clone());
    }
    Ok(checked)
}
