//! The provider fan-out: precedence, failure isolation and a cache measured from a supplied instant.
//!
//! Three rules make this a broker rather than a switch statement (`broker` L7):
//!
//! * a provider fails alone - it contributes nothing and is reported as failed, so a store that is
//!   down degrades the answer rather than denying it;
//! * every key has one authority - providers are consulted in the order the caller declared them
//!   and the first one that holds a key wins, so a stale copy cannot shadow a fresh one;
//! * the shape is one shape - a row and a state event both project to an [`Entry`].
//!
//! The clock is not here. The reference read `time.time()` for the cache age (`broker` L230) and
//! for each provider's duration (`broker` L236); both instants are supplied instead, in
//! milliseconds, and the age comparison is a checked subtraction.

use crate::entry::{Corpus, Entry};

/// The shape a provider answered with when it did not answer with entries.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    /// No value at all.
    None,
    /// A sequence, where a mapping of keys to entries belongs.
    Sequence,
    /// A scalar: text, a number, a boolean.
    Scalar,
}

impl Shape {
    /// The shape's name, for a status line.
    pub fn name(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Sequence => "a sequence",
            Self::Scalar => "a scalar",
        }
    }
}

/// What one provider loaded, and how long the caller measured it taking.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ProviderLoad {
    /// The entries the store holds.
    pub entries: Corpus,
    /// The store's duration in milliseconds, as the caller measured it. Zero when unmeasured.
    pub elapsed_ms: u64,
}

impl ProviderLoad {
    /// A load of some entries, with no measured duration.
    pub fn new(entries: Corpus) -> Self {
        Self {
            entries,
            elapsed_ms: 0,
        }
    }

    /// The load with a measured duration.
    #[must_use]
    pub fn with_elapsed(mut self, elapsed_ms: u64) -> Self {
        self.elapsed_ms = elapsed_ms;
        self
    }
}

impl From<Corpus> for ProviderLoad {
    fn from(entries: Corpus) -> Self {
        Self::new(entries)
    }
}

/// One provider's answer: entries, a wrong shape, or a failure.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProviderResult {
    /// The store answered with its entries.
    Loaded(ProviderLoad),
    /// The store answered with something that does not hold entries.
    ///
    /// The reference's `load` was typed `dict[str, dict]` but nothing checked it, so a store that
    /// answered `None` raised `TypeError` and one that answered a list raised `AttributeError`,
    /// both *outside* the guard that covered only a raising `load` (`broker` L238, measured).
    /// The shape is a value here, and the broker treats it as that provider failing.
    WrongShape(Shape),
    /// The store did not answer.
    Failed(crate::projection::ProviderError),
}

/// One store, as the caller wires it.
///
/// Everything with a side effect is inside an implementation of this trait: credentials, HTTP,
/// files, git and the clock. The crate only calls [`Provider::load`] and reads [`Provider::name`].
pub trait Provider {
    /// The store's name, as a status line shows it.
    fn name(&self) -> &str;

    /// Ask the store for its entries.
    fn load(&self) -> ProviderResult;
}

/// One provider's outcome, rendered.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Status {
    /// The store's name.
    pub name: String,
    /// Whether the store answered with entries.
    pub ok: bool,
    /// How many entries it answered with.
    pub entries: usize,
    /// How long the caller measured it taking, in milliseconds.
    pub ms: u64,
    /// Why it failed, as `<code>: <detail>`.
    pub error: String,
}

impl Status {
    /// The status as one line.
    ///
    /// The reference separated the parts with a middle dot (`broker` L215); the separators here
    /// are ASCII and there is no other change.
    pub fn render(&self) -> String {
        if self.ok {
            format!("{}: {} entries, {}ms", self.name, self.entries, self.ms)
        } else {
            format!("{}: FAILED - {}", self.name, self.error)
        }
    }

    fn failed(name: String, error: String) -> Self {
        Self {
            name,
            ok: false,
            entries: 0,
            ms: 0,
            error,
        }
    }
}

/// The merged corpus, every provider's status, and whether the corpus is a stale fallback.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Snapshot {
    /// The merged corpus: one entry per key, from the first provider that held it.
    pub entries: Corpus,
    /// One status per provider, in the order the providers were declared.
    pub statuses: Vec<Status>,
    /// Whether this corpus is the last good one, kept because every store failed on this call.
    pub stale: bool,
}

/// What the broker remembers between calls.
#[derive(Clone, Debug)]
struct Cached {
    entries: Corpus,
    statuses: Vec<Status>,
    loaded_at_ms: u64,
}

/// Provider fan-out with precedence, failure isolation and a TTL cache.
pub struct Broker {
    providers: Vec<Box<dyn Provider>>,
    ttl_ms: u64,
    cached: Option<Cached>,
}

impl Broker {
    /// A broker over providers in priority order, with the reference's 60 second cache.
    pub fn new(providers: Vec<Box<dyn Provider>>) -> Self {
        Self::with_ttl(providers, 60_000)
    }

    /// A broker over providers in priority order, with a cache of `ttl_ms` milliseconds.
    pub fn with_ttl(providers: Vec<Box<dyn Provider>>, ttl_ms: u64) -> Self {
        Self {
            providers,
            ttl_ms,
            cached: None,
        }
    }

    /// How long a load is reused for, in milliseconds.
    pub fn ttl_ms(&self) -> u64 {
        self.ttl_ms
    }

    /// How many providers the broker was built with.
    pub fn provider_count(&self) -> usize {
        self.providers.len()
    }

    /// The merged corpus and statuses, loading the providers when the cache has expired.
    ///
    /// The age is `now_ms - loaded_at_ms`. A clock that went backwards is a negative age, which the
    /// reference also read as fresh (`broker` L230), so a checked subtraction that underflows
    /// answers "fresh" rather than "expired".
    ///
    /// When every provider fails and there is a previous corpus, that corpus is returned with
    /// [`Snapshot::stale`] set and the cache is *not* refreshed, so the next call asks the stores
    /// again. The reference cached the empty merge for a full TTL instead (`broker` L254,
    /// measured), which denied every answer for a minute after one bad instant.
    pub fn snapshot(&mut self, now_ms: u64, force: bool) -> Snapshot {
        if !force && let Some(cached) = &self.cached {
            let age = now_ms.checked_sub(cached.loaded_at_ms);
            let fresh = match age {
                Some(age) => age < self.ttl_ms,
                None => true,
            };
            if fresh {
                return Snapshot {
                    entries: cached.entries.clone(),
                    statuses: cached.statuses.clone(),
                    stale: false,
                };
            }
        }

        let mut merged = Corpus::new();
        let mut statuses = Vec::with_capacity(self.providers.len());
        let mut failures: usize = 0;
        for provider in &self.providers {
            let name = provider.name().to_string();
            match provider.load() {
                ProviderResult::Loaded(load) => {
                    statuses.push(Status {
                        name,
                        ok: true,
                        entries: load.entries.len(),
                        ms: load.elapsed_ms,
                        error: String::new(),
                    });
                    for (key, entry) in load.entries {
                        // Priority order decides the authority: the first copy wins.
                        merged.entry(key).or_insert(entry);
                    }
                }
                ProviderResult::Failed(error) => {
                    failures = failures.saturating_add(1);
                    statuses.push(Status::failed(name, error.to_string()));
                }
                ProviderResult::WrongShape(shape) => {
                    failures = failures.saturating_add(1);
                    statuses.push(Status::failed(
                        name,
                        format!("wrong_shape: the store answered with {}", shape.name()),
                    ));
                }
            }
        }

        let all_failed = !statuses.is_empty() && failures == statuses.len();
        if merged.is_empty()
            && all_failed
            && let Some(cached) = &self.cached
            && !cached.entries.is_empty()
        {
            return Snapshot {
                entries: cached.entries.clone(),
                statuses,
                stale: true,
            };
        }

        self.cached = Some(Cached {
            entries: merged.clone(),
            statuses: statuses.clone(),
            loaded_at_ms: now_ms,
        });
        Snapshot {
            entries: merged,
            statuses,
            stale: false,
        }
    }

    /// Every entry, as owned copies.
    ///
    /// The reference copied the dict and shared the bodies (`broker` L259), so a caller could
    /// edit a cached answer in place. Every field here is owned, so a caller cannot.
    pub fn entries(&mut self, now_ms: u64) -> Corpus {
        self.snapshot(now_ms, false).entries
    }

    /// One entry, as an owned copy, or nothing when no provider holds the key.
    pub fn get(&mut self, now_ms: u64, key: &str) -> Option<Entry> {
        self.snapshot(now_ms, false).entries.remove(key)
    }

    /// One status per provider.
    pub fn status(&mut self, now_ms: u64) -> Vec<Status> {
        self.snapshot(now_ms, false).statuses
    }

    /// The statuses as one line, or a marker when there are no providers.
    pub fn status_line(&mut self, now_ms: u64) -> String {
        let snapshot = self.snapshot(now_ms, false);
        if snapshot.statuses.is_empty() {
            return "no providers configured".to_string();
        }
        let mut line = snapshot
            .statuses
            .iter()
            .map(Status::render)
            .collect::<Vec<String>>()
            .join(" | ");
        if snapshot.stale {
            line.push_str(" | corpus: stale, every store failed");
        }
        line
    }
}
