//! Shared fixtures and stubs for the tests.
//!
//! Every stub here is a caller-side implementation of a seam: the crate has no other way to reach a
//! system, so a test that counts calls is counting the only calls that can happen.

#![allow(dead_code)]

use std::cell::RefCell;
use std::collections::BTreeMap;

use converge_kernel::{
    Announcement, DesiredState, Fault, Identifiers, Manifest, Observation, Observe, Operation,
    Procedure, Provision, Teardown,
};

/// An identifier map from pairs.
pub fn ids(pairs: &[(&str, &str)]) -> Identifiers {
    pairs
        .iter()
        .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
        .collect()
}

/// A procedure with no chain and no announcements.
pub fn procedure(name: &str, operation: Operation) -> Procedure {
    Procedure::new(name, operation).expect("a procedure name")
}

/// A desired state naming `procedure` and requiring `fields`.
pub fn desired(system: &str, fields: &[&str], procedure: &str) -> DesiredState {
    DesiredState::new(system)
        .expect("a system name")
        .with_fields(fields.iter().copied())
        .with_procedure(procedure)
}

/// An announcement of one event.
pub fn announcement(event: &str) -> Announcement {
    Announcement::new(event).expect("an event name")
}

/// A manifest assembled from explicit keys, so a key mismatch can be declared.
pub fn build(
    desired_states: &[(&str, DesiredState)],
    procedures: &[(&str, Procedure)],
) -> Manifest {
    let mut manifest = Manifest::new();
    for (key, state) in desired_states {
        manifest.insert_desired(*key, state.clone());
    }
    for (key, declared) in procedures {
        manifest.insert_procedure(*key, declared.clone());
    }
    manifest
}

/// The ten generic systems the port's fixtures declare, with the fields each must carry.
///
/// Ten systems, and the field counts the reference's shipped declaration carried for two of them,
/// are what the vectors pin. The names are generic roles: this crate ships no system of its own.
pub const SYSTEMS: [(&str, &[&str]); 10] = [
    ("identity", &["realm", "client", "issuer"]),
    ("database", &["name", "host", "role"]),
    ("secrets", &["mount", "policy", "role", "engine", "approle"]),
    ("filesystem", &["uid", "gid", "path"]),
    ("application", &["site", "bench", "name", "domain"]),
    ("mesh", &["network", "subnet", "lighthouse"]),
    ("repository", &["org"]),
    ("workspace", &["room", "admin"]),
    ("ingress", &["domain", "router", "service", "file"]),
    ("names", &["intent", "names"]),
];

/// The five parents that declare a chain, and the procedure each one chains to.
///
/// Five chained parents is the shape the reference's shipped declaration carried, and it is what
/// makes its registry 25 procedures: ten provision, ten teardown, five follow-ons.
pub const CHAINS: [(&str, &str, Operation); 5] = [
    ("identity", "identity.secret.vend", Operation::Observe),
    ("secrets", "secrets.creds.vend", Operation::Observe),
    ("mesh", "mesh.node.provision", Operation::Provision),
    (
        "workspace",
        "workspace.invite.provision",
        Operation::Provision,
    ),
    ("repository", "repository.token.vend", Operation::Observe),
];

/// A manifest of the shipped shape: ten systems, twenty-five procedures, five chains.
pub fn shipped() -> Manifest {
    let mut manifest = Manifest::new();

    for (system, fields) in SYSTEMS {
        let chain: Vec<String> = CHAINS
            .iter()
            .filter(|(parent, _, _)| *parent == system)
            .map(|(_, target, _)| (*target).to_owned())
            .collect();

        let provision_name = format!("{system}.provision");
        let teardown_name = format!("{system}.teardown");
        let provision = procedure(&provision_name, Operation::Provision)
            .with_announcements([announcement(&format!("tenant.{system}.created"))])
            .with_chain(chain);
        manifest.insert_procedure(provision_name.clone(), provision);
        manifest.insert_procedure(
            teardown_name.clone(),
            procedure(&teardown_name, Operation::Teardown),
        );
        manifest.insert_desired(system, desired(system, fields, &provision_name));

        for (parent, target, operation) in CHAINS {
            if parent != system {
                continue;
            }
            let follow_on = procedure(target, operation)
                .with_announcements([announcement(&format!("tenant.{target}.done"))]);
            manifest.insert_procedure(target, follow_on);
        }
    }

    manifest
}

/// Every permutation of `items`, in a deterministic order (Heap's algorithm).
pub fn permutations<T: Clone>(items: &[T]) -> Vec<Vec<T>> {
    fn walk<T: Clone>(count: usize, current: &mut Vec<T>, out: &mut Vec<Vec<T>>) {
        if count <= 1 {
            out.push(current.clone());
            return;
        }
        for index in 0..count {
            walk(count - 1, current, out);
            if count.is_multiple_of(2) {
                current.swap(index, count - 1);
            } else {
                current.swap(0, count - 1);
            }
        }
    }
    let mut out = Vec::new();
    let mut current = items.to_vec();
    walk(items.len(), &mut current, &mut out);
    out
}

/// An observer that answers from a table and records every system it was asked about.
pub struct Observer {
    answers: BTreeMap<String, Result<Observation, Fault>>,
    asked: RefCell<Vec<String>>,
}

impl Observer {
    /// An observer that answers `Observation::Unknown` for every system it was not given a table
    /// entry for.
    pub fn new() -> Self {
        Self {
            answers: BTreeMap::new(),
            asked: RefCell::new(Vec::new()),
        }
    }

    /// The same observer, answering `observation` for `system`.
    pub fn answering(mut self, system: &str, observation: Observation) -> Self {
        self.answers.insert(system.to_owned(), Ok(observation));
        self
    }

    /// The same observer, answering with a fault for `system`.
    pub fn erroring(mut self, system: &str, fault: Fault) -> Self {
        self.answers.insert(system.to_owned(), Err(fault));
        self
    }

    /// The systems it was asked about, in the order it was asked.
    pub fn asked(&self) -> Vec<String> {
        self.asked.borrow().clone()
    }
}

impl Default for Observer {
    fn default() -> Self {
        Self::new()
    }
}

impl Observe for Observer {
    fn observe(&self, system: &str) -> Result<Observation, Fault> {
        self.asked.borrow_mut().push(system.to_owned());
        match self.answers.get(system) {
            Some(answer) => answer.clone(),
            None => Ok(Observation::Unknown),
        }
    }
}

/// A provisioner that answers from a table and records every system it was asked to provision.
pub struct Provisioner {
    answers: BTreeMap<String, Result<Identifiers, Fault>>,
    asked: RefCell<Vec<String>>,
}

impl Provisioner {
    /// A provisioner that answers with no identifiers for every system it was not given a table
    /// entry for.
    pub fn new() -> Self {
        Self {
            answers: BTreeMap::new(),
            asked: RefCell::new(Vec::new()),
        }
    }

    /// The same provisioner, answering with `identifiers` for `system`.
    pub fn answering(mut self, system: &str, identifiers: Identifiers) -> Self {
        self.answers.insert(system.to_owned(), Ok(identifiers));
        self
    }

    /// The same provisioner, answering with a fault for `system`.
    pub fn erroring(mut self, system: &str, fault: Fault) -> Self {
        self.answers.insert(system.to_owned(), Err(fault));
        self
    }

    /// Every system it was asked to provision, in the order it was asked.
    pub fn asked(&self) -> Vec<String> {
        self.asked.borrow().clone()
    }

    /// How many times it was asked anything.
    pub fn calls(&self) -> usize {
        self.asked.borrow().len()
    }
}

impl Default for Provisioner {
    fn default() -> Self {
        Self::new()
    }
}

impl Provision for Provisioner {
    fn provision(&self, system: &str) -> Result<Identifiers, Fault> {
        self.asked.borrow_mut().push(system.to_owned());
        match self.answers.get(system) {
            Some(answer) => answer.clone(),
            None => Ok(Identifiers::new()),
        }
    }
}

/// A teardown seam that records every system it was asked to tear down.
pub struct Reaper {
    failing: BTreeMap<String, Fault>,
    asked: RefCell<Vec<String>>,
}

impl Reaper {
    /// A teardown seam that succeeds for every system.
    pub fn new() -> Self {
        Self {
            failing: BTreeMap::new(),
            asked: RefCell::new(Vec::new()),
        }
    }

    /// The same seam, faulting for `system`.
    pub fn erroring(mut self, system: &str, fault: Fault) -> Self {
        self.failing.insert(system.to_owned(), fault);
        self
    }

    /// Every system it was asked to tear down, in the order it was asked.
    pub fn asked(&self) -> Vec<String> {
        self.asked.borrow().clone()
    }
}

impl Default for Reaper {
    fn default() -> Self {
        Self::new()
    }
}

impl Teardown for Reaper {
    fn teardown(&self, system: &str) -> Result<(), Fault> {
        self.asked.borrow_mut().push(system.to_owned());
        match self.failing.get(system) {
            Some(fault) => Err(fault.clone()),
            None => Ok(()),
        }
    }
}
