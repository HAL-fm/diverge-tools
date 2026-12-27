//! Shared fixtures: the reference's own signature vectors and the seams a test needs.
//!
//! The table in [`Oracle::reference`] is the reference implementation's answers, produced outside
//! this crate with Ed25519 over the exact bytes shown. Each entry is one `(public key, message,
//! signature)` triple that verified; the verifier here answers `true` only for an exact triple, so a
//! test fails if this crate builds different bytes, decodes a key differently, or hands the verifier
//! a different signature than the reference signed.
//!
//! This module is compiled into each test binary, so an item used by only one of them looks dead to
//! the others; the whole module is test scaffolding and none of it ships.
#![allow(dead_code)]

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;

use delegated_commission::{
    Claim, CommissionLedger, CommissionRow, Delegation, GroupMembership, KeyRing, PublicKey, Scope,
    Unavailable, UsageCounter, Verifier, base64,
};

/// Key 1 of the reference vectors: the private seed is the bytes 1..=32.
pub const KEY_1: &str = "ebVWLo/mVPlAeLES6KmLp5AfhTrmlb7X4OORC60ElmQ=";
/// Key 2: the seed bytes 33..=64, honoured during a rotation.
pub const KEY_2: &str = "5/FioQvsVZr+oZXk3OhLaVaNXSywlj60RsBoXisX8vA=";
/// Key 3: never configured, so nothing it signed may verify.
pub const KEY_3: &str = "rcFAEfgtHFbZVqpPnXPYhYNhpgYEhSXg0Ixjjcdd2Mc=";

/// The reference's signed bytes for `c-001`, sorted keys and compact separators.
pub const SIGNED_C001: &str = "{\"actions\":[\"publish_card\",\"write_review\"],\"actor\":\"agent-a\",\"on_behalf_of\":\"person-p\",\"uid\":\"c-001\"}";
/// The same claim signed by key 1.
pub const SIG_1: &str =
    "kCe5bsvR4YShIN3OX6dTIXcuc0yJgfu6snAuSFyFtLnriBEegvRUmPdqZsi9MvAuetNvcxcCumWqdmdFNl8DAQ==";
/// The same claim signed by key 2.
pub const SIG_2: &str =
    "Tz264fGjH7J0pMVTw+f/xKozckG3hjFgJeR7EgWP/kJEYPMSKYdc75iKRfS+1/MOmgP2DueiKzikbESBfqQkAw==";
/// The same claim signed by key 3.
pub const SIG_3: &str =
    "t0PSQxfyIkMYnZOjzzKiePSvBQv9HQOF99X7OmvdR0i971zOPsEI9dQ2dDCd13mWEJFpbfhAfD9FghHf/j/wDw==";

/// `c-001` with a different agent in the claim, signed by key 1.
pub const SIGNED_ACTOR_B: &str = "{\"actions\":[\"publish_card\",\"write_review\"],\"actor\":\"agent-b\",\"on_behalf_of\":\"person-p\",\"uid\":\"c-001\"}";
/// Its signature.
pub const SIG_ACTOR_B: &str =
    "p+EnGlAyRLQcNSF9eZ/KRpJPNE2T/51S28jo+uXh4nYzwwAcgdqW4gZOrAt1JP18oIJMKD629v/zw8yVGbFvDg==";

/// `c-001` with a different grantor in the claim, signed by key 1.
pub const SIGNED_GRANTOR_Q: &str = "{\"actions\":[\"publish_card\",\"write_review\"],\"actor\":\"agent-a\",\"on_behalf_of\":\"person-q\",\"uid\":\"c-001\"}";
/// Its signature.
pub const SIG_GRANTOR_Q: &str =
    "yR5ceO9m/TqnSBzC3RDW/QRMsC3URW4JGzoASFyYHs4VshKSLDiXCcN7chzvdn+6n7sa3xU4OxuLUbNvGXDXDw==";

/// The reference's bytes for a non-ASCII agent name: the character is the six-character escape.
pub const SIGNED_NONASCII: &str =
    "{\"actor\":\"ag\\u00e9nt\",\"on_behalf_of\":\"p\",\"uid\":\"c-002\"}";
/// Its signature by key 1.
pub const SIG_NONASCII: &str =
    "+Pr1GLCFi2fBulaLZ50ektsowsnp82+Nmm8rFm6SUPn/28P1DhowgPHnCLXphh3RhT2dW0qUXUV57HWMdt39Dg==";

/// The reference's bytes for a character outside the basic plane: a surrogate pair.
pub const SIGNED_ASTRAL: &str =
    "{\"actor\":\"a\\ud83d\\ude00b\",\"on_behalf_of\":\"p\",\"uid\":\"c-003\"}";
/// Its signature by key 1.
pub const SIG_ASTRAL: &str =
    "tCWyq7QCyvcFJq2LsCPbALwn+3Vpy6GCNy+AX19KO+ta3YjkiMTQPiXlRjwDDKSojkRVK/mY79uQMoU43BjBCg==";

/// `c-001` whose claim lists only the act the row also lists.
pub const SIGNED_PUBLISH_ONLY: &str = "{\"actions\":[\"publish_card\"],\"actor\":\"agent-a\",\"on_behalf_of\":\"person-p\",\"uid\":\"c-001\"}";
/// Its signature by key 1.
pub const SIG_PUBLISH_ONLY: &str =
    "fgajPwI5KemEPG7ZxLKtfuTYWLwS3P64tuQsXWyK7kG3PXIEQ0DOaZORbclJWBTwmvcICSqSGd1eCzstFkeXCA==";

/// `c-001` whose claim lists an act the row does not grant.
pub const SIGNED_DELETE_CARD: &str = "{\"actions\":[\"delete_card\"],\"actor\":\"agent-a\",\"on_behalf_of\":\"person-p\",\"uid\":\"c-001\"}";
/// Its signature by key 1.
pub const SIG_DELETE_CARD: &str =
    "maWX3UbkTqRMFuJBwbtaC8aTSbKYXQ9CFjBRiKP9FMqh8F4qHWnW9BtT4+gpPpddLoT8/ISo3GohI3DALme0Aw==";

/// One verified triple.
pub struct Entry {
    key: Vec<u8>,
    message: String,
    signature: Vec<u8>,
}

/// A verifier that answers `true` only for a triple the reference produced.
#[derive(Default)]
pub struct Oracle {
    entries: Vec<Entry>,
}

impl Oracle {
    /// Every triple the reference's vectors cover.
    #[must_use]
    pub fn reference() -> Self {
        let mut oracle = Self::default();
        oracle.push(KEY_1, SIGNED_C001, SIG_1);
        oracle.push(KEY_2, SIGNED_C001, SIG_2);
        oracle.push(KEY_3, SIGNED_C001, SIG_3);
        oracle.push(KEY_1, SIGNED_ACTOR_B, SIG_ACTOR_B);
        oracle.push(KEY_1, SIGNED_GRANTOR_Q, SIG_GRANTOR_Q);
        oracle.push(KEY_1, SIGNED_NONASCII, SIG_NONASCII);
        oracle.push(KEY_1, SIGNED_ASTRAL, SIG_ASTRAL);
        oracle.push(KEY_1, SIGNED_PUBLISH_ONLY, SIG_PUBLISH_ONLY);
        oracle.push(KEY_1, SIGNED_DELETE_CARD, SIG_DELETE_CARD);
        oracle
    }

    fn push(&mut self, key: &str, message: &str, signature: &str) {
        self.entries.push(Entry {
            key: decode(key),
            message: message.to_owned(),
            signature: decode(signature),
        });
    }
}

impl Verifier for Oracle {
    fn verify(&self, key: &PublicKey, message: &[u8], signature: &[u8]) -> bool {
        self.entries.iter().any(|entry| {
            entry.key.as_slice() == key.as_bytes().as_slice()
                && entry.message.as_bytes() == message
                && entry.signature.as_slice() == signature
        })
    }
}

/// Decode a vector, failing the test on a bad one.
#[must_use]
pub fn decode(text: &str) -> Vec<u8> {
    base64::decode(text).expect("a canonical vector")
}

/// Keys 1 and 2: the rotation set.
#[must_use]
pub fn ring() -> KeyRing {
    KeyRing::new([KEY_1, KEY_2]).expect("two valid keys")
}

/// The claim the vectors were made for.
#[must_use]
pub fn claim() -> Claim {
    Claim::new("c-001", "agent-a", "person-p").with_actions(["publish_card", "write_review"])
}

/// That claim, signed by key 1.
#[must_use]
pub fn delegation() -> Delegation {
    Delegation::claim(claim(), SIG_1)
}

/// The caller the claim was granted to, acting as the agent.
#[must_use]
pub fn caller() -> delegated_commission::Caller {
    delegated_commission::Caller::agent("person-p", "agent-a")
}

/// A ledger row matching the claim, live until `lease_expires_at`.
#[must_use]
pub fn row() -> CommissionRow {
    CommissionRow {
        id: 7,
        uid: "c-001".to_owned(),
        actor: "agent-a".to_owned(),
        granted_by: "person-p".to_owned(),
        act: "publish".to_owned(),
        actions: vec!["publish_card".to_owned(), "write_review".to_owned()],
        scope: Scope::everything(),
        daily_caps: BTreeMap::new(),
        lease_expires_at: 2_000,
        revoked_at: None,
    }
}

/// A ledger over a fixed set of rows, optionally unavailable.
pub struct Ledger {
    pub rows: Vec<CommissionRow>,
    pub unavailable: bool,
    pub reads: Cell<usize>,
}

impl Ledger {
    /// A readable ledger.
    #[must_use]
    pub fn new(rows: Vec<CommissionRow>) -> Self {
        Self {
            rows,
            unavailable: false,
            reads: Cell::new(0),
        }
    }

    /// A ledger that cannot be read.
    #[must_use]
    pub fn unavailable() -> Self {
        Self {
            rows: Vec::new(),
            unavailable: true,
            reads: Cell::new(0),
        }
    }
}

impl CommissionLedger for Ledger {
    fn row(&self, uid: &str) -> Result<Option<CommissionRow>, Unavailable> {
        self.reads.set(self.reads.get() + 1);
        if self.unavailable {
            return Err(Unavailable::new("the ledger is down"));
        }
        Ok(self.rows.iter().find(|row| row.uid == uid).cloned())
    }

    fn leases(
        &self,
        actor: &str,
        granted_by: &str,
        act: &str,
    ) -> Result<Vec<CommissionRow>, Unavailable> {
        self.reads.set(self.reads.get() + 1);
        if self.unavailable {
            return Err(Unavailable::new("the ledger is down"));
        }
        Ok(self
            .rows
            .iter()
            .filter(|row| row.actor == actor && row.granted_by == granted_by && row.act == act)
            .cloned()
            .collect())
    }
}

/// A usage counter with one fixed answer.
pub struct Counter {
    pub used: u64,
    pub unavailable: bool,
    pub asked: Cell<usize>,
    pub asked_with: RefCell<Vec<(String, String)>>,
}

impl Counter {
    /// A counter answering `used`.
    #[must_use]
    pub fn answering(used: u64) -> Self {
        Self {
            used,
            unavailable: false,
            asked: Cell::new(0),
            asked_with: RefCell::new(Vec::new()),
        }
    }

    /// A counter that cannot answer.
    #[must_use]
    pub fn unavailable() -> Self {
        Self {
            used: 0,
            unavailable: true,
            asked: Cell::new(0),
            asked_with: RefCell::new(Vec::new()),
        }
    }
}

impl UsageCounter for Counter {
    fn counted(&self, commission_uid: &str, action: &str) -> Result<u64, Unavailable> {
        self.asked.set(self.asked.get() + 1);
        self.asked_with
            .borrow_mut()
            .push((commission_uid.to_owned(), action.to_owned()));
        if self.unavailable {
            return Err(Unavailable::new("the counter is down"));
        }
        Ok(self.used)
    }
}

/// A membership source with one fixed answer.
pub struct Membership {
    pub paths: Vec<String>,
    pub unavailable: bool,
    pub asked: Cell<usize>,
}

impl Membership {
    /// A source answering with these membership paths.
    #[must_use]
    pub fn holding(paths: impl IntoIterator<Item = impl Into<String>>) -> Self {
        Self {
            paths: paths.into_iter().map(Into::into).collect(),
            unavailable: false,
            asked: Cell::new(0),
        }
    }

    /// A source that cannot answer.
    #[must_use]
    pub fn unavailable() -> Self {
        Self {
            paths: Vec::new(),
            unavailable: true,
            asked: Cell::new(0),
        }
    }
}

impl GroupMembership for Membership {
    fn groups_of(&self, _person: &str) -> Result<Vec<String>, Unavailable> {
        self.asked.set(self.asked.get() + 1);
        if self.unavailable {
            return Err(Unavailable::new("the directory is down"));
        }
        Ok(self.paths.clone())
    }
}
