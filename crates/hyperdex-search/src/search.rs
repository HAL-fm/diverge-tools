//! Tokenising, scoring, ranking and the bounded link walk.
//!
//! A query is tokenised once; each entry's question and answer are tokenised to score it. A
//! question match counts three and an answer match counts one (`bot` L131, `score`), and the
//! ranking is descending by `(score, key)` with score zero dropped (`bot` L366), which is a
//! total order because a key is unique.
//!
//! The walk starts at the three best-scoring entries as level 1, follows each entry's declared
//! links while the level is below the depth, and stops at the limit (`bot` L480, `retrieve`).
//! Depth is the permission: a depth of one shows the entry and nothing it points at, and a depth
//! of zero or less shows nothing at all.

use std::collections::{BTreeSet, VecDeque};

use crate::entry::{Corpus, Entry};
use crate::profile::Profile;

/// How many entries `retrieve` starts the walk from (`bot` L489).
pub const ROOT_LIMIT: usize = 3;

/// The reference's default walk limit (`bot` L480).
pub const DEFAULT_RETRIEVE_LIMIT: usize = 6;

/// The largest walk this crate will plan.
///
/// The reference had no bound: a caller could ask for a million rows and the frontier grew with
/// every link it met. A limit above this is clamped, which is the only behaviour change and is
/// visible in the returned length.
pub const MAX_RETRIEVE_LIMIT: usize = 256;

/// The characters a token may contain besides letters and digits: a hyphen and an underscore
/// (`bot` L123).
const TOKEN_PUNCTUATION: [char; 2] = ['-', '_'];

/// The tokens of a piece of text: lower-cased, split on everything that is not a letter, a digit,
/// a hyphen or an underscore, with one-character tokens and stop words dropped (`bot` L122).
///
/// The reference wrote it as `"".join(ch.lower() if (ch.isalnum() or ch in "-_") else " " ...)`.
/// A letter and a digit are the Unicode properties, so an accented letter is a letter and a
/// non-decimal numeral is a separator; the length test counts characters, not bytes, so a
/// three-digit number and an accented four-character word both survive.
pub fn tokens(text: &str, profile: &Profile) -> BTreeSet<String> {
    let mut cleaned = String::with_capacity(text.len());
    for character in text.chars() {
        if character.is_alphabetic()
            || character.is_numeric()
            || TOKEN_PUNCTUATION.contains(&character)
        {
            for lowered in character.to_lowercase() {
                cleaned.push(lowered);
            }
        } else {
            cleaned.push(' ');
        }
    }
    cleaned
        .split_whitespace()
        .filter(|token| token.chars().count() > 1 && !profile.is_stop_word(token))
        .map(str::to_string)
        .collect()
}

/// The tokens of one entry's question and answer, as `(question, answer)`.
pub fn entry_tokens(entry: &Entry, profile: &Profile) -> (BTreeSet<String>, BTreeSet<String>) {
    (
        tokens(&entry.question, profile),
        tokens(&entry.answer, profile),
    )
}

/// One entry's score for a query, and the query tokens the entry contains at all.
///
/// A question match counts three and an answer match counts one (`bot` L131). The hits are the
/// query tokens found in either, which is what a caller shows as "why this matched".
pub fn score(
    query: &BTreeSet<String>,
    entry: &Entry,
    profile: &Profile,
) -> (u32, BTreeSet<String>) {
    let (question, answer) = entry_tokens(entry, profile);
    let question_hits = query.intersection(&question).count();
    let answer_hits = query.intersection(&answer).count();
    let hits: BTreeSet<String> = query
        .intersection(&question)
        .chain(query.intersection(&answer))
        .cloned()
        .collect();
    (weigh(question_hits, answer_hits), hits)
}

/// Three times the question matches plus the answer matches, or the ceiling when it would overflow.
///
/// The counts are bounded by the query's length, so this cannot overflow on any corpus a caller
/// could tokenise; the arithmetic is checked anyway, because a saturated answer is not a panic.
fn weigh(question_hits: usize, answer_hits: usize) -> u32 {
    let question_hits = match u32::try_from(question_hits) {
        Ok(hits) => hits,
        Err(_) => return u32::MAX,
    };
    let answer_hits = match u32::try_from(answer_hits) {
        Ok(hits) => hits,
        Err(_) => return u32::MAX,
    };
    question_hits.saturating_mul(3).saturating_add(answer_hits)
}

/// Every entry that matches, as `(score, key)`, descending by score and then by key.
///
/// The order is total: two entries with the same score are ordered by key, so the same corpus
/// ranks the same way whatever order its entries were inserted in. An entry that scores zero is
/// not a match (`bot` L367).
pub fn rank(corpus: &Corpus, query: &BTreeSet<String>, profile: &Profile) -> Vec<(u32, String)> {
    let mut ranked: Vec<(u32, String)> = corpus
        .iter()
        .map(|(key, entry)| (score(query, entry, profile).0, key.clone()))
        .filter(|(points, _)| *points > 0)
        .collect();
    ranked.sort_by(|left, right| right.cmp(left));
    ranked
}

/// The best match for a query, as `(score, key)`.
pub fn best(corpus: &Corpus, query: &BTreeSet<String>, profile: &Profile) -> Option<(u32, String)> {
    rank(corpus, query, profile).into_iter().next()
}

/// One row of a walk: the key, the entry and the level it was reached at.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Retrieved {
    /// The entry's key.
    pub key: String,
    /// The entry.
    pub entry: Entry,
    /// The depth it was reached at: 1 for an entry that matched, 2 for what it points at.
    pub level: i32,
}

/// The depth-limited walk from the matching entries, following declared links.
///
/// Depth is the permission: 1 shows the entry, 2 shows what it points at, and a caller cannot use
/// a link to climb past the depth it was granted (`bot` L481). A dependency that names no entry
/// is skipped, so a walk to depth 3 over a corpus that has none of those links returns what a walk
/// to depth 2 returned. The walk order is the breadth-first order the reference produced - roots
/// in rank order, each entry's links in declared order - because a caller shows it.
pub fn retrieve(
    corpus: &Corpus,
    query: &str,
    depth: i32,
    limit: usize,
    profile: &Profile,
) -> Vec<Retrieved> {
    let wanted = tokens(query, profile);
    let cap = limit.min(MAX_RETRIEVE_LIMIT);
    let roots: Vec<String> = rank(corpus, &wanted, profile)
        .into_iter()
        .take(ROOT_LIMIT)
        .map(|(_, key)| key)
        .collect();

    let mut out: Vec<Retrieved> = Vec::new();
    let mut seen: BTreeSet<String> = BTreeSet::new();
    let mut frontier: VecDeque<(String, i32)> = roots.into_iter().map(|key| (key, 1)).collect();
    while let Some((key, level)) = frontier.pop_front() {
        if out.len() >= cap {
            break;
        }
        if level > depth || seen.contains(&key) {
            continue;
        }
        let Some(entry) = corpus.get(&key) else {
            continue;
        };
        seen.insert(key.clone());
        out.push(Retrieved {
            key: key.clone(),
            entry: entry.clone(),
            level,
        });
        if level < depth {
            for dependency in &entry.links {
                if corpus.contains_key(dependency) && out.len().saturating_add(frontier.len()) < cap
                {
                    frontier.push_back((dependency.clone(), level.saturating_add(1)));
                }
            }
        }
    }
    out
}

/// The walk rendered for a reader.
///
/// The reference's header separated its three facts with a middle dot and clipped the question at
/// 200 characters and the answer at 600 (`bot` L513); the separators here are ASCII and the
/// clips count characters.
pub fn search_reply(corpus: &Corpus, query: &str, depth: i32, profile: &Profile) -> String {
    if query.is_empty() {
        return "usage: search <query>".to_string();
    }
    let rows = retrieve(corpus, query, depth, DEFAULT_RETRIEVE_LIMIT, profile);
    if rows.is_empty() {
        return format!("nothing matches *{query}* at depth {depth}");
    }
    let noun = if rows.len() == 1 { "entry" } else { "entries" };
    let mut lines = vec![format!(
        "**corpus search | depth {depth} | {} {noun}**",
        rows.len()
    )];
    for row in &rows {
        lines.push(format!(
            "\n`{}` (d{})\nQ: {}\nA: {}",
            row.key,
            row.level,
            clip_chars(&row.entry.question, 200),
            clip_chars(&row.entry.answer, 600)
        ));
    }
    lines.join("\n")
}

/// The first `limit` characters of a text, with no marker.
fn clip_chars(text: &str, limit: usize) -> String {
    if text.chars().count() <= limit {
        return text.to_string();
    }
    text.chars().take(limit).collect()
}
