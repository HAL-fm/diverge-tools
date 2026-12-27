//! The port against the reference's own answers.
//!
//! `tests/vectors/reference.psv` was produced by **running** the reference implementation over the
//! table this file replays, never written by hand, and every record is replayed here against the
//! port. The reference column is that run's output. The port column is `=` where this crate answers
//! the same thing, and carries the crate's own answer where the two disagree - so a divergence is a
//! line in the file rather than a claim in a comment, and both answers sit on it.
//!
//! # The class-to-code mapping
//!
//! Where a row says `=`, the reference's answer and this crate's answer are the same fact under
//! different names. A raised class becomes a stable code:
//!
//! | reference class | this crate's code |
//! |---|---|
//! | `LedgerExhausted` | `pool_exhausted` |
//! | `UidLedgerExhausted` | `account_pool_exhausted` |
//! | `KeyError` | `no_allocation` |
//! | `SubnetConflict` | `subnet_conflict` |
//! | `UidConflict` | `account_conflict` |
//! | `ValueError` | `invalid_cidr` (and `invalid_pool` for a pool row) |
//!
//! Every other refusal the crate answers with has no counterpart in the reference, and appears in a
//! port column or in the divergence table rather than in this one.
//!
//! The grammar is in the vector file's header. Counts are asserted so a truncated or
//! over-eagerly edited vector file fails instead of silently checking less.

use std::collections::BTreeMap;

use append_only_ledger::{LedgerState, Pool, SubnetLedger, UidLedger, UidPool};

const VECTORS: &str = include_str!("vectors/reference.psv");

/// The vector records, comments and blank lines removed.
fn records() -> impl Iterator<Item = &'static str> {
    VECTORS
        .lines()
        .map(str::trim_end)
        .filter(|line| !line.trim_start().is_empty() && !line.trim_start().starts_with('#'))
}

/// The number of records of one kind.
fn count(kind: &str) -> usize {
    records()
        .filter(|line| line.split_once('|').is_some_and(|(head, _)| head == kind))
        .count()
}

/// Split a record into exactly `n` fields, the last of which is the remainder of the line.
fn split(line: &'static str, n: usize) -> Vec<&'static str> {
    let parts: Vec<&'static str> = line.splitn(n, '|').collect();
    assert_eq!(parts.len(), n, "a record does not carry {n} fields: {line}");
    parts
}

/// What an answer column says, in the grammar the vector file's header states.
#[derive(Debug, PartialEq, Eq)]
enum Answer {
    /// The call returned this value, rendered.
    Ok(String),
    /// The call was refused; the name is a reference class or a crate code.
    Err(String),
    /// A release recorded this number.
    Burn(u32),
    /// The call returned nothing.
    Nothing,
    /// The reference has no such door.
    Absent,
}

impl Answer {
    fn parse(text: &str) -> Self {
        let text = text.trim();
        match text {
            "n/a" => return Self::Absent,
            "-" => return Self::Nothing,
            _ => {}
        }
        let Some((head, rest)) = text.split_once(';') else {
            panic!("an answer with no head: {text:?}");
        };
        let rest = rest.trim();
        match head.trim() {
            "ok" => Self::Ok(rest.to_owned()),
            "burn" => Self::Burn(rest.parse().expect("a burned number")),
            "err" => Self::Err(
                rest.split(';')
                    .next()
                    .expect("a class after err")
                    .trim()
                    .to_owned(),
            ),
            other => panic!("an answer head this test does not know: {other:?}"),
        }
    }

    /// The `ok; <value>` or `err; <code>` prefix this answer would be written with.
    fn write(&self) -> String {
        match self {
            Self::Ok(value) => format!("ok; {value}"),
            Self::Err(name) => format!("err; {name}"),
            Self::Burn(number) => format!("burn; {number}"),
            Self::Nothing => "-".to_owned(),
            Self::Absent => "n/a".to_owned(),
        }
    }

    /// The same answer with a reference class replaced by this crate's code for it.
    fn under_the_mapping(&self) -> Self {
        match self {
            Self::Ok(value) => Self::Ok(value.clone()),
            Self::Err(class) => Self::Err(code_of(class).to_owned()),
            Self::Burn(number) => Self::Burn(*number),
            Self::Nothing => Self::Nothing,
            Self::Absent => Self::Absent,
        }
    }
}

/// The code this crate answers with where the reference raised `class`.
fn code_of(class: &str) -> &'static str {
    match class {
        "LedgerExhausted" => "pool_exhausted",
        "UidLedgerExhausted" => "account_pool_exhausted",
        "KeyError" => "no_allocation",
        "SubnetConflict" => "subnet_conflict",
        "UidConflict" => "account_conflict",
        "ValueError" => "invalid_cidr",
        other => panic!("the vectors name a class this test does not map: {other}"),
    }
}

/// Assert one replay: `=` against the reference under the mapping, anything else literally.
fn assert_answer(what: &str, reference_text: &str, port_text: &str, port: Answer) {
    let reference = Answer::parse(reference_text);
    let expected = match port_text.trim() {
        "=" => reference.under_the_mapping(),
        other => Answer::parse(other),
    };
    assert_eq!(
        port,
        expected,
        "{what}: the port answered {} where the vectors expect {} (the reference said {:?})",
        port.write(),
        expected.write(),
        reference_text,
    );
}

// -- pools ------------------------------------------------------------------ #

#[test]
fn pool_vectors_agree_with_the_reference() {
    let mut checked = 0;
    for line in records() {
        let Some(rest) = line.strip_prefix("pool|") else {
            continue;
        };
        let fields = split(line, 7);
        let text = fields[1];
        let slot_prefix: u8 = fields[2].parse().expect("a slot prefix");
        let slots: u64 = fields[3].parse().expect("a slot count");
        let refused = fields[6].starts_with("err;");
        let pool = Pool::parse(text, slot_prefix);

        match (refused, pool) {
            (false, Ok(pool)) => {
                assert_eq!(
                    pool.slots(),
                    slots,
                    "{rest}: slot count of {text}/{slot_prefix}"
                );
                assert_eq!(
                    pool.slot(0).expect("the first slot").to_string(),
                    fields[4],
                    "{rest}: first slot of {text}/{slot_prefix}"
                );
                let last = slots - 1;
                assert_eq!(
                    pool.slot(last).expect("the last slot").to_string(),
                    fields[5],
                    "{rest}: last slot of {text}/{slot_prefix}"
                );
            }
            (true, Err(error)) => {
                assert_eq!(
                    Answer::parse(fields[6]),
                    Answer::Err("ValueError".to_owned()),
                    "{rest}: only a bad shape was refused"
                );
                // A pool is refused as a pool, not as a block.
                assert_eq!(error.code(), "invalid_pool", "{rest}");
            }
            (_, pool) => panic!("{rest}: the port and the vectors disagree: {pool:?}"),
        }
        checked += 1;
    }
    assert_eq!(checked, count("pool"), "every pool record replayed");
    assert_eq!(checked, 9, "the vector file's pool records");
}

// -- slots ------------------------------------------------------------------ #

#[test]
fn slot_vectors_agree_with_the_reference() {
    let mut checked = 0;
    for line in records() {
        let Some(rest) = line.strip_prefix("slot|") else {
            continue;
        };
        let fields = split(line, 5);
        let pool = Pool::parse(fields[1], fields[2].parse().expect("a slot prefix"))
            .unwrap_or_else(|error| panic!("{rest}: {error}"));
        let index: u64 = fields[3].parse().expect("an index");
        let answer = Answer::parse(fields[4]);
        let port = match pool.slot(index) {
            Ok(cidr) => Answer::Ok(cidr.to_string()),
            Err(error) => Answer::Err(error.code().to_owned()),
        };
        assert_answer(rest, fields[4], "=", port);
        assert!(matches!(answer, Answer::Ok(_) | Answer::Err(_)));
        checked += 1;
    }
    assert_eq!(checked, count("slot"), "every slot record replayed");
    assert_eq!(checked, 13, "the vector file's slot records");
}

// -- addresses -------------------------------------------------------------- #

#[test]
fn address_vectors_agree_with_the_reference() {
    let mut checked = 0;
    for line in records() {
        let Some(rest) = line.strip_prefix("addr|") else {
            continue;
        };
        let fields = split(line, 6);
        let block = append_only_ledger::Cidr::parse(fields[1])
            .unwrap_or_else(|error| panic!("{rest}: {error}"));
        let addresses: u64 = fields[2].parse().expect("an address count");
        assert_eq!(
            addresses,
            block.addresses(),
            "{rest}: address count of {}",
            fields[1]
        );
        assert_eq!(
            block.network().to_string(),
            fields[3],
            "{rest}: network address of {}",
            fields[1]
        );
        assert_eq!(
            block.broadcast().to_string(),
            fields[4],
            "{rest}: last address of {}",
            fields[1]
        );
        checked += 1;
    }
    assert_eq!(checked, count("addr"), "every address record replayed");
    assert_eq!(checked, 7, "the vector file's address records");
}

// -- parsing ---------------------------------------------------------------- #

#[test]
fn parse_vectors_agree_with_the_reference() {
    let mut checked = 0;
    for line in records() {
        let Some(rest) = line.strip_prefix("parse|") else {
            continue;
        };
        let fields = split(line, 3);
        let text = fields[1];
        let answer = Answer::parse(fields[2]);
        let port = match append_only_ledger::Cidr::parse(text) {
            Ok(block) => Answer::Ok(block.to_string()),
            Err(error) => Answer::Err(error.code().to_owned()),
        };
        assert_answer(rest, fields[2], "=", port);
        assert!(matches!(answer, Answer::Ok(_) | Answer::Err(_)));
        checked += 1;
    }
    assert_eq!(checked, count("parse"), "every parse record replayed");
    assert_eq!(checked, 9, "the vector file's parse records");
}

// -- subnet flows ----------------------------------------------------------- #

/// One subnet flow: a ledger, and the state rows its `seed` steps have declared.
struct SubnetFlow {
    ledger: SubnetLedger,
    pending_allocations: Vec<(String, u32)>,
    pending_released: Vec<(u32, String)>,
}

impl SubnetFlow {
    /// Apply the seeded rows, if any, by rebuilding the ledger over them.
    fn flush(&mut self) {
        if self.pending_allocations.is_empty() && self.pending_released.is_empty() {
            return;
        }
        let mut state = self.ledger.state();
        state.allocations.append(&mut self.pending_allocations);
        state.released.append(&mut self.pending_released);
        let pool = *self.ledger.pool();
        self.ledger = SubnetLedger::from_state(pool, state).expect("a state the vectors supply");
    }

    /// One step, as an answer in the vector grammar.
    fn step(&mut self, op: &str, subject: &str, value: &str) -> Answer {
        match op {
            "seed" => {
                self.pending_allocations
                    .push((subject.to_owned(), value.parse().expect("a seeded slot")));
                Answer::Nothing
            }
            "seedburn" => {
                self.pending_released
                    .push((value.parse().expect("a seeded slot"), subject.to_owned()));
                Answer::Nothing
            }
            "alloc" => {
                self.flush();
                match self.ledger.allocate(subject) {
                    Ok(slot) => Answer::Ok(slot.index().to_string()),
                    Err(error) => Answer::Err(error.code().to_owned()),
                }
            }
            "cidr" => {
                self.flush();
                match self.ledger.cidr(subject) {
                    Some(cidr) => Answer::Ok(cidr.to_string()),
                    None => Answer::Err("no_allocation".to_owned()),
                }
            }
            "release" => {
                self.flush();
                match self.ledger.release(subject) {
                    Some(burn) => Answer::Burn(burn.index()),
                    None => Answer::Nothing,
                }
            }
            "verify" => {
                self.flush();
                let observed = if value.is_empty() { None } else { Some(value) };
                match self.ledger.verify(subject, observed) {
                    Ok(cidr) => Answer::Ok(cidr.to_string()),
                    Err(error) => Answer::Err(error.code().to_owned()),
                }
            }
            "adopt" => {
                self.flush();
                match self.ledger.adopt(subject, value) {
                    Ok(slot) => Answer::Ok(slot.index().to_string()),
                    Err(error) => Answer::Err(error.code().to_owned()),
                }
            }
            other => panic!("an operation this test does not know: {other}"),
        }
    }
}

#[test]
fn subnet_flow_vectors_agree_with_the_reference() {
    let mut flows: BTreeMap<String, usize> = BTreeMap::new();
    let mut current: Option<(
        String, /*name*/
        SubnetFlow,
        usize, /*steps so far*/
    )> = None;
    let mut checked = 0;

    for line in records() {
        if line.starts_with("flow|") {
            if let Some((name, _, steps)) = &current {
                flows.insert(name.clone(), *steps);
            }
            let fields = split(line, 5);
            let name = fields[1];
            let pool = Pool::parse(fields[2], fields[3].parse().expect("a slot prefix"))
                .unwrap_or_else(|error| panic!("{name}: {error}"));
            let fill: u32 = fields[4].parse().expect("a fill count");
            let mut ledger = SubnetLedger::new(pool);
            for index in 0..fill {
                ledger
                    .allocate(&format!("t{index}"))
                    .unwrap_or_else(|error| panic!("{name}: filling the pool: {error}"));
            }
            current = Some((
                name.to_owned(),
                SubnetFlow {
                    ledger,
                    pending_allocations: Vec::new(),
                    pending_released: Vec::new(),
                },
                // A fill is not a step, so the first step of a filled flow is still step 1.
                0,
            ));
            continue;
        }
        if !line.starts_with("step|") {
            continue;
        }
        let fields = split(line, 8);
        let name = fields[1];
        let number: usize = fields[2].parse().expect("a step number");
        let (op, subject, value) = (fields[3], fields[4], fields[5]);
        let Some((current_name, ledger, steps)) = current.as_mut() else {
            panic!("{name}: a step before its flow");
        };
        assert_eq!(current_name, name, "a step outside its flow");
        assert_eq!(*steps + 1, number, "{name}: steps numbered in order");
        *steps = number;
        let what = format!("{name} step {number} ({op} {subject} {value})");
        let port = ledger.step(op, subject, value);
        assert_answer(&what, fields[6], fields[7], port);
        checked += 1;
    }
    if let Some((name, _, steps)) = &current {
        flows.insert(name.clone(), *steps);
    }

    assert_eq!(checked, count("step"), "every step record replayed");
    assert_eq!(checked, 50, "the vector file's step records");
    assert_eq!(count("flow"), 12, "the vector file's subnet flows");
    assert_eq!(
        flows.values().sum::<usize>(),
        checked,
        "every step belongs to exactly one flow"
    );
}

// -- uid pools -------------------------------------------------------------- #

#[test]
fn uid_pool_vectors_agree_with_the_reference() {
    let mut checked = 0;
    for line in records() {
        let Some(rest) = line.strip_prefix("uidpool|") else {
            continue;
        };
        let fields = split(line, 6);
        let base: u32 = fields[1].parse().expect("a base uid");
        let slots: u32 = fields[2].parse().expect("a slot count");
        let pool = UidPool::new(base, slots).unwrap_or_else(|error| panic!("{rest}: {error}"));
        assert_eq!(
            pool.first_uid(),
            fields[3].parse().expect("a first uid"),
            "{rest}"
        );
        assert_eq!(
            pool.last_uid(),
            fields[4].parse().expect("a last uid"),
            "{rest}"
        );
        checked += 1;
    }
    assert_eq!(checked, count("uidpool"), "every uid pool record replayed");
    assert_eq!(checked, 3, "the vector file's uid pool records");
}

/// One uid flow. A uid flow declares no seeded rows, so the ledger is the whole of its state.
struct UidFlow {
    ledger: UidLedger,
}

impl UidFlow {
    fn step(&mut self, op: &str, subject: &str, value: &str) -> Answer {
        match op {
            "alloc" => match self.ledger.allocate(subject) {
                Ok(account) => Answer::Ok(account.to_string()),
                Err(error) => Answer::Err(error.code().to_owned()),
            },
            "release" => {
                let held = self.ledger.uid_of(subject);
                match (self.ledger.release(subject), held) {
                    (Some(_), Some(uid)) => Answer::Burn(uid),
                    (Some(_), None) => panic!("a release record with no uid"),
                    (None, _) => Answer::Nothing,
                }
            }
            "uid_of" => match self.ledger.uid_of(subject) {
                Some(uid) => Answer::Ok(uid.to_string()),
                None => Answer::Ok("none".to_owned()),
            },
            "verify" => {
                let observed = if value.is_empty() {
                    None
                } else {
                    Some(value.parse::<u32>().expect("a reported uid"))
                };
                match self.ledger.verify(subject, observed) {
                    Ok(uid) => Answer::Ok(uid.to_string()),
                    Err(error) => Answer::Err(error.code().to_owned()),
                }
            }
            "adopt" => match self
                .ledger
                .adopt(subject, value.parse().expect("a reported uid"))
            {
                Ok(account) => Answer::Ok(account.to_string()),
                Err(error) => Answer::Err(error.code().to_owned()),
            },
            other => panic!("an operation this test does not know: {other}"),
        }
    }
}

#[test]
fn uid_flow_vectors_agree_with_the_reference() {
    let mut flows: BTreeMap<String, usize> = BTreeMap::new();
    let mut current: Option<(String, UidFlow, usize)> = None;
    let mut checked = 0;

    for line in records() {
        if line.starts_with("uidflow|") {
            if let Some((name, _, steps)) = &current {
                flows.insert(name.clone(), *steps);
            }
            let fields = split(line, 5);
            let name = fields[1];
            let base: u32 = fields[2].parse().expect("a base uid");
            let slots: u32 = fields[3].parse().expect("a slot count");
            let fill: u32 = fields[4].parse().expect("a fill count");
            let pool = UidPool::new(base, slots).unwrap_or_else(|error| panic!("{name}: {error}"));
            let mut ledger = UidLedger::new(pool);
            for index in 0..fill {
                ledger
                    .allocate(&format!("t{index}"))
                    .unwrap_or_else(|error| panic!("{name}: filling the pool: {error}"));
            }
            current = Some((name.to_owned(), UidFlow { ledger }, 0));
            continue;
        }
        if !line.starts_with("uidstep|") {
            continue;
        }
        let fields = split(line, 8);
        let name = fields[1];
        let number: usize = fields[2].parse().expect("a step number");
        let (op, subject, value) = (fields[3], fields[4], fields[5]);
        let Some((current_name, ledger, steps)) = current.as_mut() else {
            panic!("{name}: a step before its flow");
        };
        assert_eq!(current_name, name, "a step outside its flow");
        assert_eq!(*steps + 1, number, "{name}: steps numbered in order");
        *steps = number;
        let what = format!("{name} step {number} ({op} {subject} {value})");
        let port = ledger.step(op, subject, value);
        assert_answer(&what, fields[6], fields[7], port);
        checked += 1;
    }
    if let Some((name, _, steps)) = &current {
        flows.insert(name.clone(), *steps);
    }

    assert_eq!(checked, count("uidstep"), "every uid step replayed");
    assert_eq!(checked, 23, "the vector file's uid step records");
    assert_eq!(count("uidflow"), 7, "the vector file's uid flows");
    assert_eq!(
        flows.values().sum::<usize>(),
        checked,
        "every step belongs to exactly one flow"
    );
}

// -- divergences ------------------------------------------------------------ #

#[test]
fn every_recorded_divergence_still_answers_that_way() {
    let mut seen: BTreeMap<&str, &str> = BTreeMap::new();
    for line in records() {
        let Some(_) = line.strip_prefix("diverge|") else {
            continue;
        };
        let fields = split(line, 4);
        seen.insert(fields[1], fields[3]);
    }
    assert_eq!(seen.len(), 9, "the vector file's divergence rows");

    let pool = || Pool::parse("10.200.0.0/16", 24).expect("the reference's pool");
    let uid_pool = || UidPool::new(20000, 40000).expect("the reference's uid pool");

    let check = |name: &str, port: Answer| {
        let recorded = seen
            .get(name)
            .unwrap_or_else(|| panic!("no divergence row named {name}"));
        assert!(
            recorded.starts_with(&port.write()),
            "{name}: the port now answers {} where the rows record {recorded:?}",
            port.write()
        );
    };

    // 1. A full pool refuses rather than returning an index it cannot render.
    let mut ledger = SubnetLedger::new(pool());
    for index in 0..256 {
        ledger.allocate(&format!("t{index}")).expect("a slot");
    }
    check(
        "allocate-when-full",
        match ledger.allocate("overflow") {
            Ok(slot) => Answer::Ok(slot.to_string()),
            Err(error) => Answer::Err(error.code().to_owned()),
        },
    );

    // 2. Verifying a uid for a subject the ledger does not know refuses.
    let ledger = UidLedger::new(uid_pool());
    check(
        "verify-uid-of-an-unrecorded-subject",
        match ledger.verify("zzz", Some(25000)) {
            Ok(uid) => Answer::Ok(uid.to_string()),
            Err(error) => Answer::Err(error.code().to_owned()),
        },
    );

    // 3. Adopting a subnet the ledger does not know records the reported number.
    let mut ledger = SubnetLedger::new(pool());
    check(
        "adopt-an-unrecorded-subnet",
        match ledger.adopt("alpha", "10.200.7.0/24") {
            Ok(slot) => Answer::Ok(slot.index().to_string()),
            Err(error) => Answer::Err(error.code().to_owned()),
        },
    );

    // 4. Adopting a uid the ledger does not know records the reported number.
    let mut ledger = UidLedger::new(uid_pool());
    check(
        "adopt-an-unrecorded-uid",
        match ledger.adopt("zzz", 25000) {
            Ok(account) => Answer::Ok(account.to_string()),
            Err(error) => Answer::Err(error.code().to_owned()),
        },
    );

    // 5. A released slot cannot be adopted.
    let mut ledger = SubnetLedger::new(pool());
    ledger.allocate("a").expect("a slot");
    ledger.release("a").expect("a release record");
    check(
        "adopt-a-released-slot",
        match ledger.adopt("b", "10.200.0.0/24") {
            Ok(slot) => Answer::Ok(slot.index().to_string()),
            Err(error) => Answer::Err(error.code().to_owned()),
        },
    );

    // 6. A state whose counter sits low cannot reissue a released slot.
    let mut ledger = SubnetLedger::from_state(
        pool(),
        LedgerState {
            allocations: Vec::new(),
            released: vec![(0, "gone".to_owned()), (1, "gone-too".to_owned())],
            next_index: 0,
        },
    )
    .expect("a state whose rows are consistent");
    check(
        "stale-counter-burned-slot",
        match ledger.allocate("fresh") {
            Ok(slot) => Answer::Ok(slot.index().to_string()),
            Err(error) => Answer::Err(error.code().to_owned()),
        },
    );

    // 7. A state holding a number outside the pool is refused.
    check(
        "state-with-an-allocation-outside-the-pool",
        match SubnetLedger::from_state(
            pool(),
            LedgerState {
                allocations: vec![("alpha".to_owned(), 300)],
                released: Vec::new(),
                next_index: 0,
            },
        ) {
            Ok(_) => Answer::Ok("accepted".to_owned()),
            Err(error) => Answer::Err(error.code().to_owned()),
        },
    );

    // 8. Exhaustion names the pool.
    let mut ledger = SubnetLedger::new(pool());
    for index in 0..256 {
        ledger.allocate(&format!("t{index}")).expect("a slot");
    }
    check(
        "exhaustion-names-the-pool",
        match ledger.allocate("late") {
            Ok(slot) => Answer::Ok(slot.to_string()),
            Err(error) => Answer::Err(error.code().to_owned()),
        },
    );

    // 9. A release does not recycle, and the pool of two is then full.
    let mut ledger = UidLedger::new(UidPool::new(20000, 2).expect("a pool of two"));
    ledger.allocate("a").expect("a number");
    ledger.release("a").expect("a release record");
    check(
        "a-uid-release-and-a-full-pool",
        match ledger.allocate("c") {
            Ok(account) => Answer::Ok(account.uid().to_string()),
            Err(error) => Answer::Err(error.code().to_owned()),
        },
    );

    assert_eq!(seen.len(), 9);
}
