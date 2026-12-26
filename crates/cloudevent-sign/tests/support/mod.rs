//! Fixtures shared by the integration tests.
//!
//! This module is compiled into each test binary, so an item used by only one of them looks dead to the
//! others; the whole module is test scaffolding and none of it ships.
#![allow(dead_code)]
//!
//! Everything here is inert: `example.test` for addresses, `tenant-1` / `system-a` for names, and a key
//! of one repeated character so the leak scan has no entropy to find.

use std::sync::Mutex;

use canonical_json::Value;
use cloudevent_sign::{Error, Event, IdSource, Outcome, Record, Sink, SinkError, Spec};

/// The source prefix the vectors were generated against.
pub fn spec() -> Spec {
    Spec::new("/events/").expect("the prefix is absolute and terminated")
}

/// A lifecycle event with a payload that tries to overwrite the tenant.
pub fn created() -> Event {
    let mut event = Event::new(
        "tenant.namespace.created",
        Outcome::Ok,
        "tenant-1",
        "system-a",
        "namespace.provision",
    );
    event.data.insert(
        "actor".to_owned(),
        Value::Text("user@example.test".to_owned()),
    );
    event
        .data
        .insert("tenant".to_owned(), Value::Text("forged-tenant".to_owned()));
    event
}

/// A failure event: no structured payload, a reason.
pub fn failed() -> Event {
    let mut event = Event::new(
        "system.provision.failed",
        Outcome::Failed,
        "tenant-1",
        "system-b",
        "network.provision",
    );
    event.detail = Some("backend refused".to_owned());
    event
}

/// An id source that always answers the same value, so a vector can name it.
pub struct FixedId(pub &'static str);

impl IdSource for FixedId {
    fn next_id(&self) -> String {
        self.0.to_owned()
    }
}

/// An id source that returns nothing — the failure a deployment has when its generator is unset.
pub struct NoId;

impl IdSource for NoId {
    fn next_id(&self) -> String {
        String::new()
    }
}

/// A sink that keeps what it was given.
#[derive(Debug)]
pub struct Captured {
    name: &'static str,
    refuse: bool,
    seen: Mutex<Vec<Record>>,
}

impl Captured {
    /// A sink that accepts everything.
    #[must_use]
    pub fn accepting(name: &'static str) -> Self {
        Self {
            name,
            refuse: false,
            seen: Mutex::new(Vec::new()),
        }
    }

    /// A sink that refuses everything, the way a downstream consumer that is down behaves.
    #[must_use]
    pub fn refusing(name: &'static str) -> Self {
        Self {
            name,
            refuse: true,
            seen: Mutex::new(Vec::new()),
        }
    }

    /// Everything this sink accepted, in order.
    #[must_use]
    pub fn records(&self) -> Vec<Record> {
        self.seen
            .lock()
            .expect("the fixture lock is not poisoned")
            .clone()
    }

    /// How many records this sink accepted.
    #[must_use]
    pub fn count(&self) -> usize {
        self.seen
            .lock()
            .expect("the fixture lock is not poisoned")
            .len()
    }
}

impl Sink for Captured {
    fn name(&self) -> &str {
        self.name
    }

    fn deliver(&self, record: &Record) -> Result<(), SinkError> {
        if self.refuse {
            return Err(SinkError::new(format!("{} is unavailable", self.name)));
        }
        self.seen
            .lock()
            .expect("the fixture lock is not poisoned")
            .push(record.clone());
        Ok(())
    }
}

/// A signer that has no key, the way a deployment that never loaded one behaves.
pub struct KeylessSigner;

impl cloudevent_sign::Signer for KeylessSigner {
    fn algorithm(&self) -> cloudevent_sign::Algorithm {
        cloudevent_sign::Algorithm::HmacSha256
    }

    fn sign(&self, _canonical: &[u8]) -> Result<cloudevent_sign::Signature, Error> {
        Err(Error::Key)
    }
}
