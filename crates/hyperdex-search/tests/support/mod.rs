//! Fixtures and helpers shared by the tests.
//!
//! Every corpus in this crate's tests is neutral: the key root is `entry`, the domains are `spec`
//! and `story`, the subject urns live under `urn:diverge:`, and the hosts are `example` names. Each
//! test file uses a different subset of these helpers.

#![allow(dead_code)]

use std::cell::Cell;
use std::collections::BTreeMap;
use std::rc::Rc;

use hyperdex_search::{
    Corpus, Entry, Profile, Provider, ProviderError, ProviderLoad, ProviderResult, Row, Shape,
    StateEvent,
};

/// The profile the tests run against: the crate default, with the reference's folder table.
pub fn profile() -> Profile {
    Profile::default()
        .with_folder_domain("01-doctrine", "doctrine")
        .with_folder_domain("00-orientation", "orientation")
        .with_folder_domain("02-system-model", "system")
        .with_folder_domain("03-epistemic-engine", "engine")
        .with_folder_domain("08-decisions", "decision")
        .with_folder_domain("09-roadmap", "roadmap")
        .with_folder_domain("09-repos", "repo")
}

/// The corpus the search and command vectors were measured on.
///
/// Four entries, chosen so the reference's measured answers reproduce exactly: the lease entry's
/// answer contains `story`, `sm-003` is spelled `leases` and not `lease`, and the lease entry points
/// at `sm-002` and at a key no entry holds.
pub fn corpus() -> Corpus {
    let mut corpus = Corpus::new();
    corpus.insert(
        "entry::spec::lease".to_string(),
        Entry::content(
            "lease",
            "A lease bounds one story in time.",
            vec![
                "entry::story::sm-002".to_string(),
                "entry::spec::ward".to_string(),
            ],
            Vec::new(),
            BTreeMap::new(),
        ),
    );
    corpus.insert(
        "entry::spec::claim".to_string(),
        Entry::new("claim", "A claim is signed evidence."),
    );
    corpus.insert(
        "entry::story::sm-002".to_string(),
        Entry::new("Story SM-002", "The body covers leases."),
    );
    corpus.insert(
        "entry::story::sm-003".to_string(),
        Entry::new("Story of many leases", "Kept short."),
    );
    corpus
}

/// A provider that always answers with the same entries.
pub struct Fixed {
    /// The name the status line shows.
    pub name: &'static str,
    /// What it answers with.
    pub entries: Corpus,
    /// How long it claims to have taken.
    pub elapsed_ms: u64,
}

impl Fixed {
    /// A provider over one corpus, taking no measurable time.
    pub fn new(name: &'static str, entries: Corpus) -> Self {
        Self {
            name,
            entries,
            elapsed_ms: 0,
        }
    }
}

impl Provider for Fixed {
    fn name(&self) -> &str {
        self.name
    }

    fn load(&self) -> ProviderResult {
        ProviderResult::Loaded(
            ProviderLoad::new(self.entries.clone()).with_elapsed(self.elapsed_ms),
        )
    }
}

/// A provider that does not answer.
pub struct Failing {
    /// The name the status line shows.
    pub name: &'static str,
}

impl Provider for Failing {
    fn name(&self) -> &str {
        self.name
    }

    fn load(&self) -> ProviderResult {
        ProviderResult::Failed(ProviderError::new("unavailable", "HTTP 503"))
    }
}

/// A provider that answers with something that does not hold entries.
pub struct Wrong {
    /// The name the status line shows.
    pub name: &'static str,
    /// The shape it answered with.
    pub shape: Shape,
}

impl Provider for Wrong {
    fn name(&self) -> &str {
        self.name
    }

    fn load(&self) -> ProviderResult {
        ProviderResult::WrongShape(self.shape)
    }
}

/// A provider that counts its loads, and can start failing.
pub struct Counting {
    /// The name the status line shows.
    pub name: &'static str,
    /// What it answers with while it is healthy.
    pub entries: Corpus,
    calls: Rc<Cell<usize>>,
    failing: Rc<Cell<bool>>,
}

/// The test's handle on a counting provider the broker owns.
pub struct Counter {
    calls: Rc<Cell<usize>>,
    failing: Rc<Cell<bool>>,
}

impl Counter {
    /// How many times the provider was asked.
    pub fn calls(&self) -> usize {
        self.calls.get()
    }

    /// Make the provider fail from now on.
    pub fn fail(&self) {
        self.failing.set(true);
    }

    /// Make the provider answer again.
    pub fn heal(&self) {
        self.failing.set(false);
    }
}

impl Counting {
    /// A healthy counting provider over one corpus.
    pub fn new(name: &'static str, entries: Corpus) -> Self {
        Self {
            name,
            entries,
            calls: Rc::new(Cell::new(0)),
            failing: Rc::new(Cell::new(false)),
        }
    }

    /// A handle that survives the provider being boxed into a broker.
    pub fn counter(&self) -> Counter {
        Counter {
            calls: Rc::clone(&self.calls),
            failing: Rc::clone(&self.failing),
        }
    }
}

impl Provider for Counting {
    fn name(&self) -> &str {
        self.name
    }

    fn load(&self) -> ProviderResult {
        self.calls.set(self.calls.get().saturating_add(1));
        if self.failing.get() {
            return ProviderResult::Failed(ProviderError::new("unavailable", "the store is down"));
        }
        ProviderResult::Loaded(ProviderLoad::new(self.entries.clone()))
    }
}

/// A provider, boxed for a broker.
pub fn boxed(provider: impl Provider + 'static) -> Box<dyn Provider> {
    Box::new(provider)
}

/// A node event of the default kind.
pub fn event(state_key: Option<&str>, entry: Option<Entry>) -> StateEvent {
    StateEvent::new("diverge:node:entry", state_key.map(str::to_string), entry)
}

/// The rows a document store answers with (`broker` L120, `load`).
pub fn records_rows() -> Vec<Row> {
    vec![
        Row::new("entry::spec::lease")
            .with_question("lease")
            .with_answer("A lease bounds one story in time.")
            .with_see(vec!["repo-a@abc:docs/spec.md".to_string()])
            .with_provenance(BTreeMap::from([("repo".to_string(), "repo-a".to_string())]))
            .with_dependencies(vec![
                "entry::story::sm-002".to_string(),
                "entry::spec::ward".to_string(),
            ]),
        Row::new("entry::story::sm-002")
            .with_question("Story SM-002")
            .with_answer("The story body.")
            .with_see(Vec::new())
            .with_provenance(BTreeMap::new())
            .with_dependencies(Vec::new()),
    ]
}
