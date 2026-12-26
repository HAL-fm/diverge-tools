//! An in-memory [`LeaseStore`]: the test double, and the deployment with one process and no disk.

use std::sync::Mutex;

use crate::{
    LeaseStore, OutboxRow, OutboxState, Session, SessionState, StoreError, Timestamp, Transition,
};

#[derive(Default)]
struct State {
    sessions: Vec<Session>,
    transitions: Vec<Transition>,
    outbox: Vec<OutboxRow>,
}

/// Sessions, transitions and outbox, in memory, behind one lock.
///
/// One mutex for all three tables is deliberate: the atomic claim has to be atomic with respect to
/// everything else the engine does, and a store with per-table locks would let a claim interleave with
/// an expiry sweep that is deciding the same row's fate. The in-memory store is where that is easiest
/// to get right, so it is the one the racing-claim test uses as the control.
#[derive(Default)]
pub struct MemoryStore {
    state: Mutex<State>,
}

impl MemoryStore {
    /// An empty store.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().expect("store is not poisoned")
    }
}

impl LeaseStore for MemoryStore {
    fn insert_session(&self, session: &Session) -> Result<bool, StoreError> {
        let mut state = self.lock();
        if state
            .sessions
            .iter()
            .any(|s| s.story_id == session.story_id || s.session_id == session.session_id)
        {
            return Ok(false);
        }
        state.sessions.push(session.clone());
        Ok(true)
    }

    fn session_by_story(&self, story_id: &str) -> Result<Option<Session>, StoreError> {
        Ok(self
            .lock()
            .sessions
            .iter()
            .find(|s| s.story_id == story_id)
            .cloned())
    }

    fn session(&self, session_id: &str) -> Result<Option<Session>, StoreError> {
        Ok(self
            .lock()
            .sessions
            .iter()
            .find(|s| s.session_id == session_id)
            .cloned())
    }

    fn claim_pending(
        &self,
        story_id: &str,
        owner: &str,
        now: Timestamp,
        lease_expires_at: Timestamp,
    ) -> Result<bool, StoreError> {
        let mut state = self.lock();
        let Some(session) = state.sessions.iter_mut().find(|s| s.story_id == story_id) else {
            return Ok(false);
        };
        if session.state != SessionState::Pending {
            return Ok(false);
        }
        session.state = SessionState::Claimed;
        session.claimed_by = Some(owner.to_owned());
        session.claimed_at = Some(now);
        session.heartbeat_at = Some(now);
        session.lease_expires_at = Some(lease_expires_at);
        session.attempt += 1;
        session.updated_at = now;
        Ok(true)
    }

    fn save_if(
        &self,
        session: &Session,
        expected_state: SessionState,
        expected_attempt: u32,
    ) -> Result<bool, StoreError> {
        let mut state = self.lock();
        let Some(slot) = state
            .sessions
            .iter_mut()
            .find(|s| s.session_id == session.session_id)
        else {
            return Ok(false);
        };
        if slot.state != expected_state || slot.attempt != expected_attempt {
            return Ok(false);
        }
        *slot = session.clone();
        Ok(true)
    }

    fn expire_if(
        &self,
        session: &Session,
        expected_state: SessionState,
        expected_attempt: u32,
        now: Timestamp,
    ) -> Result<bool, StoreError> {
        let mut state = self.lock();
        let Some(slot) = state
            .sessions
            .iter_mut()
            .find(|s| s.session_id == session.session_id)
        else {
            return Ok(false);
        };
        if slot.state != expected_state || slot.attempt != expected_attempt {
            return Ok(false);
        }
        if !slot.lease_expires_at.is_some_and(|expires| expires < now) {
            return Ok(false);
        }
        *slot = session.clone();
        Ok(true)
    }

    fn working_with_expired_lease(&self, now: Timestamp) -> Result<Vec<Session>, StoreError> {
        Ok(self
            .lock()
            .sessions
            .iter()
            .filter(|s| {
                s.state.is_working() && s.lease_expires_at.is_some_and(|expires| expires < now)
            })
            .cloned()
            .collect())
    }

    fn pending(&self) -> Result<Vec<Session>, StoreError> {
        Ok(self
            .lock()
            .sessions
            .iter()
            .filter(|s| s.state == SessionState::Pending)
            .cloned()
            .collect())
    }

    fn working(&self) -> Result<Vec<Session>, StoreError> {
        Ok(self
            .lock()
            .sessions
            .iter()
            .filter(|s| s.state.is_working())
            .cloned()
            .collect())
    }

    fn queue(&self, limit: usize) -> Result<Vec<Session>, StoreError> {
        let state = self.lock();
        let mut sessions: Vec<Session> = state.sessions.clone();
        sessions.sort_by(|a, b| {
            b.updated_at
                .cmp(&a.updated_at)
                .then_with(|| a.session_id.cmp(&b.session_id))
        });
        Ok(sessions.into_iter().take(limit).collect())
    }

    fn states(&self) -> Result<Vec<SessionState>, StoreError> {
        Ok(self.lock().sessions.iter().map(|s| s.state).collect())
    }

    fn append_transition(&self, transition: &Transition) -> Result<u64, StoreError> {
        let mut state = self.lock();
        let seq = u64::try_from(state.transitions.len()).unwrap_or(u64::MAX) + 1;
        let mut transition = transition.clone();
        transition.seq = seq;
        state.transitions.push(transition);
        Ok(seq)
    }

    fn transitions(&self, story_id: &str, limit: usize) -> Result<Vec<Transition>, StoreError> {
        Ok(self
            .lock()
            .transitions
            .iter()
            .filter(|t| t.story_id == story_id)
            .take(limit)
            .cloned()
            .collect())
    }

    fn transition_count(&self) -> Result<usize, StoreError> {
        Ok(self.lock().transitions.len())
    }

    fn outbox_insert(&self, row: &OutboxRow) -> Result<bool, StoreError> {
        let mut state = self.lock();
        if state.outbox.iter().any(|r| r.key == row.key) {
            return Ok(false);
        }
        state.outbox.push(row.clone());
        Ok(true)
    }

    fn outbox_claim(&self, now: Timestamp, limit: usize) -> Result<Vec<OutboxRow>, StoreError> {
        let mut state = self.lock();
        let mut claimed = Vec::new();
        for row in &mut state.outbox {
            if claimed.len() >= limit {
                break;
            }
            let due = matches!(row.state, OutboxState::Pending | OutboxState::Retained)
                && row.next_attempt_at <= now;
            if !due {
                continue;
            }
            row.state = OutboxState::Sending;
            row.attempts += 1;
            row.updated_at = now;
            claimed.push(row.clone());
        }
        Ok(claimed)
    }

    fn outbox_mark(
        &self,
        key: &str,
        state: OutboxState,
        now: Timestamp,
        retry_at: Option<Timestamp>,
        error: Option<&str>,
    ) -> Result<bool, StoreError> {
        let mut guard = self.lock();
        let Some(row) = guard.outbox.iter_mut().find(|r| r.key == key) else {
            return Ok(false);
        };
        row.state = state;
        row.last_error = error.map(str::to_owned);
        row.updated_at = now;
        if state == OutboxState::Delivered {
            row.delivered_at = Some(now);
        }
        if let Some(retry_at) = retry_at {
            row.next_attempt_at = retry_at;
        }
        Ok(true)
    }

    fn outbox(&self, key: &str) -> Result<Option<OutboxRow>, StoreError> {
        Ok(self.lock().outbox.iter().find(|r| r.key == key).cloned())
    }
}
