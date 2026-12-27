//! The live-lease lookup, including the boundary the enforcement side reads the other way.

mod support;

use delegated_commission::{
    CommissionRow, Gate, GroupVocabulary, KeyRing, Refusal, SignatureScheme,
};
use support::{Counter, Ledger, Membership, Oracle, row};

const NOW: i64 = 100;

fn lease(id: u64, expires_at: i64) -> CommissionRow {
    let mut row = row();
    row.id = id;
    row.uid = format!("c-{id}");
    row.lease_expires_at = expires_at;
    row
}

struct Fixture {
    ledger: Ledger,
    usage: Counter,
    membership: Membership,
    ring: KeyRing,
    scheme: SignatureScheme,
    oracle: Oracle,
    vocabulary: GroupVocabulary,
}

impl Fixture {
    fn new(rows: Vec<CommissionRow>) -> Self {
        Self {
            ledger: Ledger::new(rows),
            usage: Counter::answering(0),
            membership: Membership::holding(Vec::<String>::new()),
            ring: support::ring(),
            scheme: SignatureScheme::raw(),
            oracle: Oracle::reference(),
            vocabulary: GroupVocabulary::default(),
        }
    }

    fn gate(&self) -> Gate<'_> {
        Gate::with_verifier(
            &self.ledger,
            &self.usage,
            &self.membership,
            &self.ring,
            &self.scheme,
            &self.oracle,
            &self.vocabulary,
        )
    }
}

fn lookup(fixture: &Fixture, now: i64) -> Result<Vec<CommissionRow>, Refusal> {
    fixture
        .gate()
        .live_leases("agent-a", "person-p", "publish", now)
}

#[test]
fn the_newest_live_lease_wins_and_ties_break_by_row_identifier() {
    // `live_commission` orders by `lease_expires_at desc limit 1`. Two rows expiring at the same
    // instant need a second key; this crate uses the numeric row identifier, low first.
    let mut revoked = lease(4, 500);
    revoked.revoked_at = Some(NOW);
    let fixture = Fixture::new(vec![
        lease(1, 300),
        lease(2, 300),
        lease(3, 200),
        revoked,
        lease(5, NOW),
        lease(6, 50),
    ]);
    let newest = fixture
        .gate()
        .newest_lease("agent-a", "person-p", "publish", NOW)
        .expect("a readable ledger")
        .expect("a live lease");
    assert_eq!(newest.id, 1);
    assert_eq!(
        lookup(&fixture, NOW)
            .expect("a readable ledger")
            .iter()
            .map(|row| row.id)
            .collect::<Vec<_>>(),
        vec![1, 2, 3]
    );
}

#[test]
fn a_lease_is_not_live_at_its_own_instant() {
    // Asymmetry pinned: enforcement expires at `<= now`, the lookup requires `> now`.
    let fixture = Fixture::new(vec![lease(1, NOW)]);
    assert_eq!(lookup(&fixture, NOW).expect("a ledger"), Vec::new());
    assert_eq!(
        fixture
            .gate()
            .newest_lease("agent-a", "person-p", "publish", NOW)
            .expect("a ledger"),
        None
    );
    assert_eq!(lookup(&fixture, NOW - 1).expect("a ledger").len(), 1);
}

#[test]
fn revoked_rows_are_never_live() {
    let mut revoked = lease(1, 1_000);
    revoked.revoked_at = Some(NOW - 1);
    let fixture = Fixture::new(vec![revoked]);
    assert_eq!(lookup(&fixture, NOW).expect("a ledger"), Vec::new());
}

#[test]
fn the_lookup_filters_on_agent_grantor_and_act() {
    let mut other_actor = lease(1, 1_000);
    other_actor.actor = "agent-b".to_owned();
    let mut other_grantor = lease(2, 1_000);
    other_grantor.granted_by = "person-q".to_owned();
    let mut other_act = lease(3, 1_000);
    other_act.act = "review".to_owned();
    let fixture = Fixture::new(vec![other_actor, other_grantor, other_act, lease(4, 1_000)]);
    let live = lookup(&fixture, NOW).expect("a ledger");
    assert_eq!(live.len(), 1);
    assert_eq!(live.first().map(|row| row.id), Some(4));
}

#[test]
fn an_unavailable_ledger_is_a_refusal() {
    let fixture = Fixture {
        ledger: Ledger::unavailable(),
        ..Fixture::new(Vec::new())
    };
    assert_eq!(lookup(&fixture, NOW), Err(Refusal::LedgerUnavailable));
    assert_eq!(
        fixture
            .gate()
            .newest_lease("agent-a", "person-p", "publish", NOW),
        Err(Refusal::LedgerUnavailable)
    );
}
