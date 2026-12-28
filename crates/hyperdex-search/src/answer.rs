//! The corpus commands, answered without a transport.
//!
//! The reference's `answer` (`bot` L298) took a message body, stripped its prefix and answered
//! from the merged corpus: help, an index, one entry, its links, or a best match with its
//! alternatives. Three of its branches needed something this crate does not have - a message
//! history for the attestation commands, a provider status for the status command - so they are
//! *delegated*: [`Commands::reserved`] names them and [`answer`] returns
//! [`AnswerError::Reserved`], leaving the caller to route them to its own store.
//!
//! A domain may be scoped in the command itself: `!find story:SM-002` searches the story domain
//! only, and `SM-002` names an entry rather than a phrase (`bot` L324). The head is compared
//! case-sensitively - the reference did - and the slug is lower-cased before it is looked up, so
//! `story:SM-002` and `story:sm-002` name the same entry.

use crate::entry::{Corpus, deduplicated};
use crate::profile::Profile;
use crate::search::{rank, tokens};

/// What the crate answered.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reply {
    /// The text to send.
    pub text: String,
    /// The entry the command named, when it named one.
    pub key: Option<String>,
}

impl Reply {
    fn text(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            key: None,
        }
    }

    fn entry(key: String, text: String) -> Self {
        Self {
            text,
            key: Some(key),
        }
    }
}

/// Why a body could not be answered.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AnswerError {
    /// The body does not start with the profile's command prefix.
    ///
    /// The reference sliced the prefix's length off whatever it was given (`bot` L300), so a
    /// body without the prefix lost its first three characters: `lease` searched for `se` and
    /// found nothing (measured). That is a refusal here, not a silent search for the wrong text.
    MissingPrefix,
    /// The command belongs to the caller: it needs a store or a message history.
    Reserved(String),
}

impl std::fmt::Display for AnswerError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::MissingPrefix => write!(formatter, "missing_prefix: the body carries no command"),
            Self::Reserved(word) => {
                write!(formatter, "reserved: `{word}` belongs to the caller")
            }
        }
    }
}

impl std::error::Error for AnswerError {}

/// The reply to one command body, from a corpus the caller has already merged.
///
/// The prefix is compared ASCII-case-insensitively, as the reference's transport gate compared it
/// (`bot` L554), and the remainder is taken *after* the prefix rather than at a fixed offset.
pub fn answer(body: &str, corpus: &Corpus, profile: &Profile) -> Result<Reply, AnswerError> {
    let remainder =
        strip_command_prefix(body, profile.command_prefix()).ok_or(AnswerError::MissingPrefix)?;
    let mut cmd = remainder.trim().to_string();
    let commands = profile.commands();

    let (mut word, mut rest) = split_word(&cmd);
    if cmd.is_empty() || commands.help.iter().any(|candidate| candidate == &word) {
        return Ok(Reply::text(help(profile)));
    }
    if commands.reserved.iter().any(|candidate| candidate == &word) {
        return Err(AnswerError::Reserved(word));
    }

    if corpus.is_empty() {
        return Ok(Reply::text("no entries in the corpus yet"));
    }

    let mut scoped: Option<Corpus> = None;
    let mut domain: Option<String> = None;
    let scope_candidate = cmd
        .split_once(':')
        .map(|(head, tail)| (head.to_string(), tail.to_string()));
    if let Some((head, tail)) = scope_candidate {
        let unscoped_head =
            head.is_empty() || head.starts_with('!') || head.starts_with(profile.key_root());
        if !unscoped_head {
            let prefix = profile.key_prefix_for(&head);
            if corpus.keys().any(|key| key.starts_with(&prefix)) {
                let name = head.trim().to_lowercase();
                let remainder_of_command = tail.trim();
                if !remainder_of_command.is_empty() {
                    cmd = remainder_of_command.to_string();
                }
                // An empty remainder keeps the whole command, as the reference had it (`bot`
                // L331), so `story:` searches for the word `story` in the story domain.
                let (scoped_word, scoped_rest) = split_word(&cmd);
                word = scoped_word;
                rest = scoped_rest;
                let scoped_prefix = profile.key_prefix_for(&name);
                scoped = Some(
                    corpus
                        .iter()
                        .filter(|(key, _)| key.starts_with(&scoped_prefix))
                        .map(|(key, entry)| (key.clone(), entry.clone()))
                        .collect(),
                );
                domain = Some(name);
            }
        }
    }

    if let Some(domain) = &domain {
        let entries = match &scoped {
            Some(scoped) => scoped,
            None => corpus,
        };
        if entries.is_empty() {
            return Ok(Reply::text(format!("no entries in domain `{domain}`")));
        }
        let exact = format!(
            "{}{}",
            profile.key_prefix_for(domain),
            cmd.trim().to_lowercase()
        );
        if let Some(entry) = entries.get(&exact) {
            return Ok(Reply::entry(exact.clone(), entry.render(&exact)));
        }
    }
    let view: &Corpus = match &scoped {
        Some(scoped) => scoped,
        None => corpus,
    };

    if word == commands.index {
        let mut lines = vec![format!("**{} entries**", view.len())];
        for (key, entry) in view {
            let question = if entry.question.is_empty() {
                "(no question)"
            } else {
                entry.question.as_str()
            };
            lines.push(format!("`{key}` - {question}"));
        }
        return Ok(Reply::text(lines.join("\n")));
    }

    if word == commands.show {
        return match view.get(rest.as_str()) {
            Some(entry) => Ok(Reply::entry(rest.clone(), entry.render(&rest))),
            None => Ok(Reply::text(no_such_entry(&rest, profile))),
        };
    }

    if word == commands.links {
        let Some(entry) = view.get(rest.as_str()) else {
            return Ok(Reply::text(no_such_entry(&rest, profile)));
        };
        let backlinks: Vec<&str> = view
            .iter()
            .filter(|(_, candidate)| candidate.links.iter().any(|link| link == &rest))
            .map(|(key, _)| key.as_str())
            .collect();
        let links = deduplicated(&entry.links);
        let outbound = if links.is_empty() {
            "(none)".to_string()
        } else {
            links.join(", ")
        };
        let inbound = if backlinks.is_empty() {
            "(none)".to_string()
        } else {
            backlinks.join(", ")
        };
        return Ok(Reply::entry(
            rest.clone(),
            format!("**{rest}**\n-> {outbound}\n<- {inbound}"),
        ));
    }

    let query = tokens(&cmd, profile);
    let ranked = rank(view, &query, profile);
    let Some((_, key)) = ranked.first() else {
        return Ok(Reply::text(format!(
            "nothing matches *{cmd}*; try `{} {}`",
            profile.command_prefix(),
            commands.index
        )));
    };
    let Some(entry) = view.get(key) else {
        return Ok(Reply::text(format!(
            "nothing matches *{cmd}*; try `{} {}`",
            profile.command_prefix(),
            commands.index
        )));
    };
    let mut text = entry.render(key);
    if ranked.len() > 1 {
        let alternatives: Vec<String> = ranked
            .iter()
            .skip(1)
            .take(2)
            .map(|(_, alternative)| format!("`{alternative}`"))
            .collect();
        text.push_str("\n\nalso: ");
        text.push_str(&alternatives.join(", "));
    }
    Ok(Reply::entry(key.clone(), text))
}

/// The help text, built from the profile so a caller sees its own prefix and command words.
pub fn help(profile: &Profile) -> String {
    let prefix = profile.command_prefix();
    let commands = profile.commands();
    [
        "**knowledge corpus** - the merged corpus, searched by question and answer.".to_string(),
        format!("`{prefix} {}` - every entry", commands.index),
        format!("`{prefix} {} <key>` - one entry", commands.show),
        format!(
            "`{prefix} {} <key>` - outbound links and backlinks",
            commands.links
        ),
        format!("`{prefix} <question>` - best match, with its links"),
        "The prefix, the command words and the corpus vocabulary are the caller's profile data."
            .to_string(),
    ]
    .join("\n")
}

/// The reply for a key the corpus does not hold.
fn no_such_entry(key: &str, profile: &Profile) -> String {
    format!(
        "no entry `{key}`; try `{} {}`",
        profile.command_prefix(),
        profile.commands().index
    )
}

/// The body after the command prefix, when it starts with one.
fn strip_command_prefix<'a>(body: &'a str, prefix: &str) -> Option<&'a str> {
    match body.char_indices().nth(prefix.chars().count()) {
        Some((boundary, _)) => {
            let head = body.get(..boundary)?;
            if head.eq_ignore_ascii_case(prefix) {
                body.get(boundary..)
            } else {
                None
            }
        }
        // A body that is exactly the prefix carries an empty command, which asks for help.
        None => {
            if body.eq_ignore_ascii_case(prefix) {
                Some("")
            } else {
                None
            }
        }
    }
}

/// The first word of a command and the rest of it, trimmed.
fn split_word(text: &str) -> (String, String) {
    match text.split_once(' ') {
        Some((word, rest)) => (word.to_string(), rest.trim().to_string()),
        None => (text.to_string(), String::new()),
    }
}
