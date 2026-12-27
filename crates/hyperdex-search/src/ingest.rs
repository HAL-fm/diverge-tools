//! One markdown document turned into one entry: the title, the opening prose paragraph, the
//! declared urn dependencies, the citation and the provenance.
//!
//! Every field is deterministic (`ingest` L4): the question is the document's title,
//! the answer is its opening paragraph quoted verbatim, and the dependencies are the subject urns
//! the document already declares. Nothing is authored and nothing is summarised.
//!
//! Reading the file, resolving the commit and writing the entry stay with the caller. The text,
//! the path and the provenance strings arrive as arguments.
//!
//! # Frontmatter
//!
//! The reference parsed the block with a YAML library. This crate reads the two forms it needs -
//! `key: value` and `key:` followed by `- item` lines - and nothing else: a nested map, a block
//! scalar or a quoted value is kept verbatim as text, so a title written `"Quoted"` keeps its
//! quotation marks. A caller that has a YAML parser can build [`Frontmatter`] from its own fields
//! instead, which is the reason the type is public.

use std::collections::BTreeMap;

use crate::entry::Entry;
use crate::profile::Profile;

/// The clip length the reference used for an answer (`ingest` L106).
pub const DEFAULT_CLIP_LIMIT: usize = 700;

/// The shortest answer an ingested entry may carry (`ingest` L181).
pub const MIN_ANSWER_CHARS: usize = 20;

/// The shortest paragraph that counts as prose (`ingest` L98).
pub const MIN_PROSE_CHARS: usize = 25;

/// The fewest letters a paragraph that counts as prose must hold (`ingest` L98).
pub const MIN_PROSE_ALPHA: usize = 20;

/// How much of the fallback paragraph survives (`ingest` L103).
pub const FALLBACK_LIMIT: usize = 400;

/// The character the reference appended to a clipped text, spelled as an escape so the source
/// stays ASCII.
const ELLIPSIS: char = '\u{2026}';

/// The line starts that are not prose: a heading, a table, a quote, a fence, a rule, an HTML tag
/// or a list marker (`ingest` L72).
const NON_PROSE: [&str; 10] = ["#", "|", ">", "```", "---", "===", "<", "- ", "* ", "+ "];

/// One frontmatter value: a scalar or a list of items.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FrontmatterValue {
    /// A single value, as text.
    Text(String),
    /// A list, in declared order.
    List(Vec<String>),
}

/// A parsed frontmatter block: the fields it declared, by name.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Frontmatter {
    fields: BTreeMap<String, FrontmatterValue>,
}

impl Frontmatter {
    /// A block with no fields.
    pub fn new() -> Self {
        Self::default()
    }

    /// A block from fields the caller already parsed with its own parser.
    pub fn from_fields(fields: BTreeMap<String, FrontmatterValue>) -> Self {
        Self { fields }
    }

    /// A block read from the two simple forms: `key: value` and `key:` then `- item` lines.
    ///
    /// A line that is neither is ignored, a repeated key keeps its last value, and an item under a
    /// scalar key is dropped rather than merged into it.
    pub fn parse(block: &str) -> Self {
        let mut fields: BTreeMap<String, FrontmatterValue> = BTreeMap::new();
        let mut pending: Option<String> = None;
        for raw in block.split('\n') {
            let line = raw.trim_end_matches('\r').trim();
            if line.is_empty() {
                continue;
            }
            if let Some(item) = line.strip_prefix("- ") {
                if let Some(key) = pending.clone() {
                    let mut promote = false;
                    match fields.get_mut(&key) {
                        Some(FrontmatterValue::List(items)) => items.push(item.trim().to_string()),
                        Some(FrontmatterValue::Text(text)) if text.is_empty() => promote = true,
                        Some(FrontmatterValue::Text(_)) | None => {}
                    }
                    if promote {
                        fields.insert(key, FrontmatterValue::List(vec![item.trim().to_string()]));
                    }
                }
                continue;
            }
            pending = None;
            if let Some((key, value)) = line.split_once(':') {
                let key = key.trim();
                if key.is_empty() {
                    continue;
                }
                let value = value.trim();
                fields.insert(key.to_string(), FrontmatterValue::Text(value.to_string()));
                if value.is_empty() {
                    pending = Some(key.to_string());
                }
            }
        }
        Self { fields }
    }

    /// The text of one field, when it is a scalar.
    pub fn text(&self, name: &str) -> Option<&str> {
        match self.fields.get(name) {
            Some(FrontmatterValue::Text(text)) => Some(text),
            Some(FrontmatterValue::List(_)) | None => None,
        }
    }

    /// The items of one field, when it is a list.
    ///
    /// A scalar field has no items: the reference iterated a scalar's characters, none of which is
    /// a subject urn, so it contributed nothing either.
    pub fn list(&self, name: &str) -> &[String] {
        match self.fields.get(name) {
            Some(FrontmatterValue::List(items)) => items,
            Some(FrontmatterValue::Text(_)) | None => &[],
        }
    }

    /// Every field name, in order.
    pub fn fields(&self) -> &BTreeMap<String, FrontmatterValue> {
        &self.fields
    }

    /// Whether the block declared no field.
    pub fn is_empty(&self) -> bool {
        self.fields.is_empty()
    }
}

/// The frontmatter block and the body after it.
///
/// The block is recognised only when the text starts with `---` on its own line and a later line
/// opens with exactly `---` (`ingest` L34, `FRONTMATTER`). Two consequences are the
/// reference's and are kept: a leading space or blank line before the opening `---` means there is
/// no block, and an *empty* block - `---` immediately followed by `---` - is not recognised
/// either, because the closing delimiter must be preceded by a newline inside the block (measured).
pub fn split_frontmatter(text: &str) -> (Frontmatter, &str) {
    let after_open = match text.strip_prefix("---\r\n") {
        Some(rest) => rest,
        None => match text.strip_prefix("---\n") {
            Some(rest) => rest,
            None => return (Frontmatter::default(), text),
        },
    };
    let Some(at) = after_open.find("\n---") else {
        return (Frontmatter::default(), text);
    };
    let Some(block) = after_open.get(..at) else {
        return (Frontmatter::default(), text);
    };
    let after = at.saturating_add(4);
    let Some(rest) = after_open.get(after..) else {
        return (Frontmatter::default(), text);
    };
    let body = match rest.strip_prefix("\r\n") {
        Some(body) => body,
        None => match rest.strip_prefix('\n') {
            Some(body) => body,
            None => match rest.strip_prefix('\r') {
                Some(body) => body,
                None => rest,
            },
        },
    };
    (Frontmatter::parse(block), body)
}

/// The first prose paragraph of a document.
///
/// A block is prose when none of its lines is a heading, a table, a quote, a fence, a rule, an HTML
/// tag or a list marker, it is not made entirely of list items, and the cleaned text is at least
/// [`MIN_PROSE_CHARS`] characters and [`MIN_PROSE_ALPHA`] letters long (`ingest` L84,
/// `opening_paragraph`).
///
/// When nothing is prose-shaped the reference fell back to whatever the document opened with and
/// clipped it at [`FALLBACK_LIMIT`], without the length tests - so a badge URL or a 24-character
/// line became the answer and only [`MIN_ANSWER_CHARS`] could stop it. The fallback is kept and the
/// same prose thresholds are applied to it, so a document with no prose has no answer rather than a
/// URL for one (gotcha 9).
pub fn opening_paragraph(body: &str) -> String {
    let without_comments = strip_comments(body);
    for block in split_blocks(&without_comments) {
        let lines: Vec<&str> = block
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty() && !is_badge(line))
            .collect();
        if lines.is_empty() {
            continue;
        }
        if lines.iter().any(|line| starts_with_non_prose(line)) {
            continue;
        }
        if lines.iter().all(|line| is_list_item(line)) {
            continue;
        }
        let text = clean(&lines.join(" "));
        if is_prose(&text) {
            return text;
        }
    }
    let fallback = clean(
        &without_comments
            .lines()
            .filter(|line| !starts_with_non_prose(line.trim()))
            .collect::<Vec<&str>>()
            .join(" "),
    );
    let clipped: String = fallback.chars().take(FALLBACK_LIMIT).collect();
    if is_prose(&clipped) {
        clipped
    } else {
        String::new()
    }
}

/// Whether a cleaned text is long enough and wordy enough to be prose.
fn is_prose(text: &str) -> bool {
    text.chars().count() >= MIN_PROSE_CHARS && alpha_count(text) >= MIN_PROSE_ALPHA
}

/// How many letters a text holds.
fn alpha_count(text: &str) -> usize {
    text.chars()
        .filter(|character| character.is_alphabetic())
        .count()
}

/// A text cut to `limit` characters, at a sentence end when there is one.
///
/// The cut is by character, as Python's `len` and slicing counted code points: 800 accented
/// characters at a limit of 700 answer 701 characters, because the appended ellipsis is one
/// character and not three bytes (`ingest` L106, `clip`).
///
/// When the last sentence end in the head is at or before position 200 the text is cut flat and
/// the ellipsis is appended; otherwise the cut keeps the sentence end. A text at or under the limit
/// is returned unchanged.
pub fn clip(text: &str, limit: usize) -> String {
    if text.chars().count() <= limit {
        return text.to_string();
    }
    let head: Vec<char> = text.chars().take(limit).collect();
    let sentence_end = head
        .windows(2)
        .enumerate()
        .filter(|(_, window)| window.first() == Some(&'.') && window.last() == Some(&' '))
        .map(|(index, _)| index)
        .next_back();
    match sentence_end {
        Some(at) if at > 200 => head.iter().take(at.saturating_add(1)).collect(),
        _ => {
            let mut cut: String = head.iter().collect();
            let trimmed = cut.trim_end().len();
            cut.truncate(trimmed);
            cut.push(ELLIPSIS);
            cut
        }
    }
}

/// The slug a path contributes, in one domain.
///
/// Everything that is not a lower-case ASCII letter, a digit, a dot, an underscore or a hyphen
/// becomes one hyphen, and leading and trailing hyphens go; in the `story` domain a leading
/// `story-` is dropped, because the domain already says it (`ingest` L114, `slug_for`).
pub fn slug_for(path: &str, domain: &str) -> String {
    let stem = file_stem(file_name(path));
    let mut slug = String::with_capacity(stem.len());
    let mut after_separator = false;
    for character in stem.chars().flat_map(char::to_lowercase) {
        if character.is_ascii_lowercase()
            || character.is_ascii_digit()
            || character == '.'
            || character == '_'
            || character == '-'
        {
            slug.push(character);
            after_separator = false;
        } else if !after_separator {
            slug.push('-');
            after_separator = true;
        }
    }
    let slug = slug.trim_matches('-');
    if domain == "story" {
        match slug.strip_prefix("story-") {
            Some(rest) => rest.to_string(),
            None => slug.to_string(),
        }
    } else {
        slug.to_string()
    }
}

/// The domain the first folder in the profile's table names, when one does.
///
/// Only the path's parent parts are consulted, in path order, and the file's own name never
/// contributes (`ingest` L130, `domain_for`).
pub fn domain_for<'a>(path: &str, profile: &'a Profile) -> Option<&'a str> {
    let parents = match path.rsplit_once('/') {
        Some((parents, _)) => parents,
        None => "",
    };
    if parents.is_empty() {
        return None;
    }
    parents
        .split('/')
        .find_map(|part| profile.folder_domain(part))
}

/// The key a subject urn names, when the profile maps its kind to a domain.
///
/// The shape is `urn:<prefix>:<kind>:<rest>` - the reference's was `urn:<estate>:<kind>:<rest>`
/// (`ingest` L35, `URN`) - and the kind table is [`Profile::urn_kinds`]
/// (`ingest` L38, `URN_DOMAIN`). The kind is lower-case ASCII letters only and the
/// rest is one or more characters, so an empty rest, an unknown kind, another prefix and a bare
/// word all name no key. Surrounding whitespace on the whole urn is trimmed; the rest is kept
/// verbatim.
pub fn dependency_key(urn: &str, profile: &Profile) -> Option<String> {
    let after_prefix = urn
        .trim()
        .strip_prefix(profile.urn_prefix())?
        .strip_prefix(':')?;
    let (kind, rest) = after_prefix.split_once(':')?;
    if kind.is_empty()
        || !kind.bytes().all(|byte| byte.is_ascii_lowercase())
        || rest.is_empty()
        || rest.contains('\n')
    {
        return None;
    }
    let domain = profile.urn_domain(kind)?;
    Some(profile.key_for(domain, rest))
}

/// One document, as the caller read it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Document<'a> {
    /// The document's path, slash-separated and relative to the repository root.
    pub path: &'a str,
    /// The document's text.
    pub text: &'a str,
    /// The repository's name, for the citation and the provenance.
    pub repo: &'a str,
    /// The commit the document was read at, for the citation and the provenance.
    pub commit: &'a str,
    /// The caller's default domain, used when no folder in its table names one.
    pub domain: Option<&'a str>,
    /// A slug that overrides the one the path would produce.
    pub slug: Option<&'a str>,
}

impl<'a> Document<'a> {
    /// A document at one path, with one text.
    pub fn new(path: &'a str, text: &'a str) -> Self {
        Self {
            path,
            text,
            repo: "",
            commit: "",
            domain: None,
            slug: None,
        }
    }

    /// The document with its repository.
    #[must_use]
    pub fn with_repo(mut self, repo: &'a str) -> Self {
        self.repo = repo;
        self
    }

    /// The document with its commit.
    #[must_use]
    pub fn with_commit(mut self, commit: &'a str) -> Self {
        self.commit = commit;
        self
    }

    /// The document with the caller's default domain.
    #[must_use]
    pub fn with_domain(mut self, domain: &'a str) -> Self {
        self.domain = Some(domain);
        self
    }

    /// The document with a slug that overrides the path's.
    #[must_use]
    pub fn with_slug(mut self, slug: &'a str) -> Self {
        self.slug = Some(slug);
        self
    }
}

/// Why a document produced no entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum IngestSkip {
    /// The document has no opening paragraph to quote, so there is nothing to say.
    NoProse,
}

impl std::fmt::Display for IngestSkip {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NoProse => write!(formatter, "no_prose: the document has no prose to quote"),
        }
    }
}

impl std::error::Error for IngestSkip {}

/// One ingested document: the key it answers for and the entry it became.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ingested {
    /// The key, `<root>::<domain>::<slug>`.
    pub key: String,
    /// The entry.
    pub entry: Entry,
}

/// One markdown document turned into one entry (`ingest` L166, `build_entry`).
///
/// The title is the frontmatter's, else the first `# ` heading, else the file name with its hyphens
/// spelled as spaces. The answer is the clipped opening paragraph, and a document whose answer is
/// under [`MIN_ANSWER_CHARS`] characters is skipped with [`IngestSkip::NoProse`] rather than
/// stored as an entry that says nothing.
pub fn ingest_document(document: &Document<'_>, profile: &Profile) -> Result<Ingested, IngestSkip> {
    let (frontmatter, body) = split_frontmatter(document.text);
    let domain = match domain_for(document.path, profile) {
        Some(domain) => domain.to_string(),
        None => match document.domain {
            Some(domain) => domain.to_string(),
            None => profile.default_domain().to_string(),
        },
    };
    let title = title_for(document.path, &frontmatter, body);
    let answer = clip(&opening_paragraph(body), DEFAULT_CLIP_LIMIT);
    if answer.chars().count() < MIN_ANSWER_CHARS {
        return Err(IngestSkip::NoProse);
    }
    let links: Vec<String> = frontmatter
        .list("dependencies")
        .iter()
        .filter_map(|urn| dependency_key(urn, profile))
        .collect();
    let slug = match document.slug {
        Some(slug) => slug.to_string(),
        None => slug_for(document.path, &domain),
    };
    let see = vec![format!(
        "{}@{}:{}",
        document.repo, document.commit, document.path
    )];
    let mut provenance = BTreeMap::new();
    provenance.insert("repo".to_string(), document.repo.to_string());
    provenance.insert("path".to_string(), document.path.to_string());
    provenance.insert("commit".to_string(), document.commit.to_string());
    for field in ["urn", "type", "status"] {
        if let Some(value) = frontmatter.text(field) {
            let value = value.trim();
            if !value.is_empty() {
                provenance.insert(field.to_string(), value.to_string());
            }
        }
    }
    Ok(Ingested {
        key: profile.key_for(&domain, &slug),
        entry: Entry::content(title, answer, links, see, provenance),
    })
}

/// The document's title: the frontmatter's, else its first heading, else its file name.
fn title_for(path: &str, frontmatter: &Frontmatter, body: &str) -> String {
    if let Some(title) = frontmatter.text("title") {
        let title = title.trim();
        if !title.is_empty() {
            return title.to_string();
        }
    }
    for line in body.lines() {
        if let Some(heading) = line.strip_prefix("# ") {
            // The reference stopped at the first `# ` line even when it was empty, and then fell
            // back to the file name; so does this.
            let heading = heading.trim();
            if !heading.is_empty() {
                return heading.to_string();
            }
            break;
        }
    }
    file_stem(file_name(path)).replace('-', " ")
}

/// The last segment of a slash-separated path.
fn file_name(path: &str) -> &str {
    match path.rsplit_once('/') {
        Some((_, name)) => name,
        None => path,
    }
}

/// The name without its final suffix, as a path's stem is.
fn file_stem(name: &str) -> &str {
    match name.rsplit_once('.') {
        Some((stem, suffix)) if !stem.is_empty() && !suffix.is_empty() => stem,
        _ => name,
    }
}

/// The body with its HTML comments removed (`ingest` L86).
fn strip_comments(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find("<!--") {
        if let Some(head) = rest.get(..start) {
            out.push_str(head);
        }
        let after_open = match rest.get(start..) {
            Some(tail) => tail,
            None => break,
        };
        let Some(offset) = after_open.find("-->") else {
            // An unterminated comment is not a comment: the reference left the text alone.
            out.push_str(rest);
            return out;
        };
        match rest.get(start.saturating_add(offset).saturating_add(3)..) {
            Some(tail) => rest = tail,
            None => break,
        }
    }
    out.push_str(rest);
    out
}

/// The blocks a body is made of: a blank line, or a line of only whitespace, separates two.
fn split_blocks(body: &str) -> Vec<&str> {
    let mut blocks: Vec<&str> = Vec::new();
    let mut start = 0usize;
    let mut cursor = 0usize;
    for line in body.split_inclusive('\n') {
        if line.trim().is_empty() {
            if let Some(block) = body.get(start..cursor) {
                blocks.push(block);
            }
            start = cursor.saturating_add(line.len());
        }
        cursor = cursor.saturating_add(line.len());
    }
    if let Some(block) = body.get(start..) {
        blocks.push(block);
    }
    blocks
}

/// Whether a line opens with a marker that means it is not prose.
fn starts_with_non_prose(line: &str) -> bool {
    NON_PROSE.iter().any(|marker| line.starts_with(marker))
}

/// Whether a line is a badge: an image inside a link, as a build status is written.
fn is_badge(line: &str) -> bool {
    line.starts_with("![") || line.starts_with("[![")
}

/// Whether a line is a list item, numbered or bulleted (`ingest` L73).
fn is_list_item(line: &str) -> bool {
    let trimmed = line.trim_start();
    if let Some(rest) = trimmed.strip_prefix(['-', '*', '+'])
        && rest.chars().next().is_some_and(char::is_whitespace)
    {
        return true;
    }
    let digits = trimmed.chars().take_while(|c| c.is_numeric()).count();
    if digits == 0 {
        return false;
    }
    let mut rest = trimmed.chars().skip(digits);
    if rest.next() != Some('.') {
        return false;
    }
    rest.next().is_some_and(char::is_whitespace)
}

/// The text with images and links removed and emphasis dropped, whitespace collapsed
/// (`ingest` L77, `_clean`).
///
/// One difference: an underscore between two letters is kept, because [`crate::tokens`] keeps
/// underscores and a question that reads `snake_case_name` should match a query that reads
/// `snake_case_name`. The reference removed it with the emphasis and made the two disagree
/// (measured: `snake_case_name` became `snakecasename`). Emphasis written `*`, `**`, backticks,
/// `_word_` and `__word__` is still removed (gotcha 10).
fn clean(text: &str) -> String {
    let without_links = strip_images_and_links(text);
    let without_emphasis = strip_emphasis(&without_links);
    collapse(&without_emphasis)
}

/// The text with `![alt](target)` removed and `[label](target)` replaced by its label.
fn strip_images_and_links(text: &str) -> String {
    let characters: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut index = 0usize;
    while let Some(character) = characters.get(index).copied() {
        if matches!(character, '!' | '[')
            && let Some((kept, next)) = one_link(&characters, index)
        {
            out.push_str(&kept);
            index = next;
            continue;
        }
        out.push(character);
        index = index.saturating_add(1);
    }
    out
}

/// One `![alt](target)` or `[label](target)` at `start`: the text kept, and where the match ends.
///
/// A label must hold at least one character, so an empty label is not a link and is left alone,
/// which is how the reference's regex left `[](target)` standing (measured on a badge wall, where
/// removing the image left the link's brackets behind).
fn one_link(characters: &[char], start: usize) -> Option<(String, usize)> {
    let is_image = characters.get(start) == Some(&'!');
    let bracket = if is_image {
        start.checked_add(1)?
    } else {
        start
    };
    if characters.get(bracket) != Some(&'[') {
        return None;
    }
    let close = position_of(characters, bracket.checked_add(1)?, ']')?;
    if characters.get(close.checked_add(1)?) != Some(&'(') {
        return None;
    }
    let end = position_of(characters, close.checked_add(2)?, ')')?;
    let label_is_present = close > bracket.saturating_add(1);
    if !is_image && !label_is_present {
        return None;
    }
    let kept = if is_image {
        String::new()
    } else {
        match characters.get(bracket.saturating_add(1)..close) {
            Some(label) => label.iter().collect(),
            None => String::new(),
        }
    };
    Some((kept, end.saturating_add(1)))
}

/// The position of one character at or after `from`.
fn position_of(characters: &[char], from: usize, wanted: char) -> Option<usize> {
    characters
        .iter()
        .enumerate()
        .skip(from)
        .find(|(_, character)| **character == wanted)
        .map(|(index, _)| index)
}

/// The text with emphasis markers removed, but not an underscore inside a word.
fn strip_emphasis(text: &str) -> String {
    let characters: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    for (index, character) in characters.iter().enumerate() {
        match character {
            '*' | '`' => {}
            '_' => {
                let before = index.checked_sub(1).and_then(|at| characters.get(at));
                let after = characters.get(index.saturating_add(1));
                let inside_word = match (before, after) {
                    (Some(before), Some(after)) => {
                        before.is_alphanumeric() && after.is_alphanumeric()
                    }
                    _ => false,
                };
                if inside_word {
                    out.push(*character);
                }
            }
            other => out.push(*other),
        }
    }
    out
}

/// The text with every whitespace run collapsed to one space, trimmed.
fn collapse(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut pending_space = false;
    for character in text.chars() {
        if character.is_whitespace() {
            pending_space = !out.is_empty();
        } else {
            if pending_space {
                out.push(' ');
                pending_space = false;
            }
            out.push(character);
        }
    }
    out
}
