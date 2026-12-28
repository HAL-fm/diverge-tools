//! One corpus entry: the question, the answer, what it points at, and where it came from.
//!
//! The reference kept an entry as a state-shaped document - `{"summary", "spec": {"parameters":
//! {"question", "answer", "see"}, "dependencies", "provenance"}}` (`broker` L39, `content`) -
//! so that a caller did not learn a new shape when storage changed. That decoding is the caller's
//! here; the crate holds the same six facts in one type.

use std::collections::{BTreeMap, BTreeSet};

/// The corpus: every key, and the entry that answers for it.
pub type Corpus = BTreeMap<String, Entry>;

/// One entry, as the corpus holds it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Entry {
    /// The entry's summary. In the reference this was the question (`broker` L48).
    pub summary: String,
    /// The question the entry answers.
    pub question: String,
    /// The answer, quoted verbatim.
    pub answer: String,
    /// What the entry cites: a repository, a commit and a path, or any caller text.
    pub see: Vec<String>,
    /// The entry's outbound links, in declared order, duplicates kept.
    ///
    /// The declared dependencies come first, then the keys of any legacy nested entry reference
    /// (`bot` L117, `fields`), which is why a link can appear twice; the walk de-duplicates.
    pub links: Vec<String>,
    /// Where the entry came from, as text fields.
    pub provenance: BTreeMap<String, String>,
    /// How many legacy nested references carried no key and were skipped.
    ///
    /// A reference whose item had no `key` raised `KeyError` in `fields` (`bot` L117). Here it
    /// is skipped and counted, so a caller can report the loss without the entry being lost.
    pub skipped_refs: usize,
}

impl Entry {
    /// An entry with a question and an answer, and nothing else.
    pub fn new(question: impl Into<String>, answer: impl Into<String>) -> Self {
        let question = question.into();
        Self {
            summary: question.clone(),
            question,
            answer: answer.into(),
            see: Vec::new(),
            links: Vec::new(),
            provenance: BTreeMap::new(),
            skipped_refs: 0,
        }
    }

    /// An entry from all of its parts, in the shape `broker.content` took them (`broker` L39).
    pub fn content(
        question: impl Into<String>,
        answer: impl Into<String>,
        links: Vec<String>,
        see: Vec<String>,
        provenance: BTreeMap<String, String>,
    ) -> Self {
        let question = question.into();
        Self {
            summary: question.clone(),
            question,
            answer: answer.into(),
            see,
            links,
            provenance,
            skipped_refs: 0,
        }
    }

    /// The entry with a different question; the summary follows it, as `content` set it.
    #[must_use]
    pub fn with_question(mut self, question: impl Into<String>) -> Self {
        self.question = question.into();
        self.summary = self.question.clone();
        self
    }

    /// The entry with a different answer.
    #[must_use]
    pub fn with_answer(mut self, answer: impl Into<String>) -> Self {
        self.answer = answer.into();
        self
    }

    /// The entry with a different summary, when it is not the question.
    #[must_use]
    pub fn with_summary(mut self, summary: impl Into<String>) -> Self {
        self.summary = summary.into();
        self
    }

    /// The entry with what it cites.
    #[must_use]
    pub fn with_see(mut self, see: Vec<String>) -> Self {
        self.see = see;
        self
    }

    /// The entry with the declared outbound links, in declared order.
    #[must_use]
    pub fn with_links(mut self, links: Vec<String>) -> Self {
        self.links = links;
        self
    }

    /// The entry with provenance fields.
    #[must_use]
    pub fn with_provenance(mut self, provenance: BTreeMap<String, String>) -> Self {
        self.provenance = provenance;
        self
    }

    /// The entry with legacy nested references appended to its links.
    ///
    /// A reference that names a key is appended after the declared links, in order, as `fields`
    /// did (`bot` L117); one that does not is skipped and counted in [`Entry::skipped_refs`].
    #[must_use]
    pub fn with_legacy_refs<'a>(mut self, refs: impl IntoIterator<Item = Option<&'a str>>) -> Self {
        for reference in refs {
            match reference {
                Some(key) => self.links.push(key.to_string()),
                None => self.skipped_refs = self.skipped_refs.saturating_add(1),
            }
        }
        self
    }

    /// Whether the entry holds anything: a tombstone carries neither a question nor an answer.
    ///
    /// The reference treated a cleared state event as a tombstone and not as an entry
    /// (`broker` L84).
    pub fn has_body(&self) -> bool {
        !self.question.is_empty() || !self.answer.is_empty()
    }

    /// The entry rendered for a reader: the key, then whichever of the four parts are present.
    ///
    /// The reference wrote the link line with an arrow (`bot` L146); the marker here is ASCII,
    /// which is the only change (`render_entry`).
    pub fn render(&self, key: &str) -> String {
        let mut lines = vec![format!("**{key}**")];
        if !self.question.is_empty() {
            lines.push(format!("Q: {}", self.question));
        }
        if !self.answer.is_empty() {
            lines.push(format!("A: {}", self.answer));
        }
        if !self.see.is_empty() {
            lines.push(format!("see: {}", self.see.join(", ")));
        }
        let links = deduplicated(&self.links);
        if !links.is_empty() {
            lines.push(format!("-> {}", links.join(", ")));
        }
        lines.join("\n")
    }
}

/// The items in first-seen order, each once, as `dict.fromkeys` left them (`bot` L146).
pub(crate) fn deduplicated(items: &[String]) -> Vec<&str> {
    let mut seen: BTreeSet<&str> = BTreeSet::new();
    let mut out: Vec<&str> = Vec::new();
    for item in items {
        if seen.insert(item.as_str()) {
            out.push(item.as_str());
        }
    }
    out
}
