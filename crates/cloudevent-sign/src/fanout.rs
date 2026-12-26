//! Delivery: one record, many sinks, and a failure that stays where it happened.
//!
//! The reference calls this a fan-out and models it on a notification service: publish once, deliver
//! to every subscriber, and let a subscriber that raises be counted and logged rather than allowed to
//! stop the others. That property is the whole point of the type — a consumer that is down must not
//! stall the producer that emitted the event — so it is here, and it is the only thing here.
//!
//! [`Fanout::publish`] does not swallow a failure: it returns one [`Failure`] per sink that refused,
//! in registration order, with the sink's own message. "Delivered to everyone" and "delivered to
//! everyone but the queue" are different facts, and a caller that only wants the first can check
//! whether the list is empty.

use std::fmt;

use crate::sign::Record;

/// Why a sink could not take a record.
///
/// A newtype rather than an enum because the sink is implemented outside this crate: what a filesystem
/// says and what a queue says have nothing in common, and a closed set of variants would force both
/// into a shape this crate invented.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SinkError(String);

impl SinkError {
    /// Wrap a description.
    pub fn new(message: impl Into<String>) -> Self {
        Self(message.into())
    }

    /// The description.
    #[must_use]
    pub fn message(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for SinkError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for SinkError {}

/// Somewhere a signed record goes.
///
/// The reference's sinks were a file, a logger, an HTTP POST and a signing service. Only the shape
/// survives: a name that identifies the sink in a failure report, and a `deliver` that either takes
/// the record or says why not. Transport, filesystem and retry policy belong to the implementation.
pub trait Sink {
    /// A stable name, used to report a failure and to refuse a duplicate registration.
    fn name(&self) -> &str;

    /// Take one record.
    ///
    /// # Errors
    ///
    /// Whatever went wrong. [`Fanout::publish`] isolates it and reports it; it is never raised into
    /// the publisher.
    fn deliver(&self, record: &Record) -> Result<(), SinkError>;
}

/// One sink that refused one record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failure {
    /// The sink's name.
    pub sink: String,
    /// What it said.
    pub error: SinkError,
}

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.sink, self.error)
    }
}

/// A set of sinks, delivered to in registration order.
#[derive(Default)]
pub struct Fanout {
    sinks: Vec<Box<dyn Sink>>,
}

impl Fanout {
    /// An empty fan-out.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Register a sink. Returns `false` when a sink of that name is already registered.
    ///
    /// The reference deduplicated by object identity, which Rust does not offer through a trait
    /// object; the name is what a sink is identified by in a failure report, so it is also what makes
    /// a second registration of the same sink a no-op. The alternative — delivering twice to one
    /// consumer — is the failure this prevents.
    pub fn subscribe(&mut self, sink: Box<dyn Sink>) -> bool {
        if self
            .sinks
            .iter()
            .any(|existing| existing.name() == sink.name())
        {
            return false;
        }
        self.sinks.push(sink);
        true
    }

    /// How many sinks are registered.
    #[must_use]
    pub fn len(&self) -> usize {
        self.sinks.len()
    }

    /// Whether no sink is registered.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.sinks.is_empty()
    }

    /// Remove every sink the predicate accepts; returns how many were removed.
    ///
    /// The reference used this to replace a signing sink rather than stack a second one on top of it.
    pub fn unsubscribe_all(&mut self, mut predicate: impl FnMut(&dyn Sink) -> bool) -> usize {
        let before = self.sinks.len();
        self.sinks.retain(|sink| !predicate(sink.as_ref()));
        before - self.sinks.len()
    }

    /// Deliver one record to every sink, isolating failures.
    ///
    /// Returns one [`Failure`] per sink that refused, in registration order. A sink that fails does not
    /// stop the ones after it and does not stop the call from returning normally — which is the
    /// reference's isolation property, and the reason a delivery problem cannot become an emission
    /// problem.
    pub fn publish(&self, record: &Record) -> Vec<Failure> {
        let mut failures = Vec::new();
        for sink in &self.sinks {
            if let Err(error) = sink.deliver(record) {
                failures.push(Failure {
                    sink: sink.name().to_owned(),
                    error,
                });
            }
        }
        failures
    }
}

/// A shared sink is still a sink.
///
/// A sink is often read by whoever wrote it — a test asserting what a feed received, an operator checking
/// a queue's depth — and a trait object cannot be handed out twice. Forwarding through `Arc` means the
/// registration and the observer are the same object, not two that happen to agree.
impl<T: Sink + ?Sized> Sink for std::sync::Arc<T> {
    fn name(&self) -> &str {
        (**self).name()
    }

    fn deliver(&self, record: &Record) -> Result<(), SinkError> {
        (**self).deliver(record)
    }
}

impl fmt::Debug for Fanout {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let names: Vec<&str> = self.sinks.iter().map(|sink| sink.name()).collect();
        f.debug_struct("Fanout").field("sinks", &names).finish()
    }
}
