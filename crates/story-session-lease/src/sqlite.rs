//! A [`LeaseStore`] on SQLite: the one that survives the process.

use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};

use crate::{
    LeaseStore, OutboxRow, OutboxState, Session, SessionState, StoreError, Timestamp, Transition,
};

const SCHEMA: &str = r"
PRAGMA journal_mode = WAL;
PRAGMA foreign_keys = ON;
-- Wait for a competing writer instead of failing the claim: two processes claiming at the same
-- instant is the normal case this store exists for, not an error to report.
PRAGMA busy_timeout = 5000;

CREATE TABLE IF NOT EXISTS sessions (
    story_id         TEXT PRIMARY KEY,
    session_id       TEXT NOT NULL UNIQUE,
    task             TEXT,
    agent_ref        TEXT NOT NULL,
    state            TEXT NOT NULL,
    payload          TEXT NOT NULL DEFAULT '',
    attempt          INTEGER NOT NULL DEFAULT 0,
    claimed_by       TEXT,
    claimed_at       INTEGER,
    heartbeat_at     INTEGER,
    lease_expires_at INTEGER,
    closure_reason   TEXT,
    closure_target   TEXT,
    closure_at       INTEGER,
    receipt          TEXT,
    receipt_digest   TEXT,
    external_ref     TEXT,
    guidance         TEXT,
    last_error       TEXT,
    checkpoint_sha   TEXT,
    checkpoint_at    INTEGER,
    created_at       INTEGER NOT NULL,
    updated_at       INTEGER NOT NULL
);

-- Append-only by construction: this store exposes no statement that updates or deletes a row here.
CREATE TABLE IF NOT EXISTS transitions (
    seq        INTEGER PRIMARY KEY AUTOINCREMENT,
    session    TEXT NOT NULL,
    story_id   TEXT NOT NULL,
    from_state TEXT NOT NULL,
    to_state   TEXT NOT NULL,
    actor      TEXT NOT NULL,
    reason     TEXT NOT NULL DEFAULT '',
    at         INTEGER NOT NULL
);

CREATE INDEX IF NOT EXISTS transitions_story ON transitions (story_id, seq);

CREATE TABLE IF NOT EXISTS outbox (
    idempotency_key TEXT PRIMARY KEY,
    kind            TEXT NOT NULL,
    state           TEXT NOT NULL,
    payload         TEXT NOT NULL,
    session         TEXT,
    story_id        TEXT,
    attempts        INTEGER NOT NULL DEFAULT 0,
    next_attempt_at INTEGER NOT NULL,
    delivered_at    INTEGER,
    last_error      TEXT,
    created_at      INTEGER NOT NULL,
    updated_at      INTEGER NOT NULL
);

CREATE INDEX IF NOT EXISTS outbox_due ON outbox (state, next_attempt_at);
";

const SESSION_COLUMNS: &str = "story_id, session_id, task, agent_ref, state, payload, attempt, \
     claimed_by, claimed_at, heartbeat_at, lease_expires_at, closure_reason, closure_target, \
     closure_at, receipt, receipt_digest, external_ref, guidance, last_error, checkpoint_sha, \
     checkpoint_at, created_at, updated_at";

/// Sessions, transitions and outbox, in a SQLite database.
///
/// One connection per operation, opened on the same file. That is deliberate: a claim is the one
/// operation that must be atomic *across processes*, and a store holding a single shared connection
/// would serialise claims inside one process while leaving two processes to interleave. Opening per
/// call costs a file open and buys the property the crate is for. `PRAGMA busy_timeout` makes a
/// competing writer wait rather than fail, and the claim itself is one conditional `UPDATE`, so the
/// winner is decided by the database rather than by whoever looked first.
pub struct SqliteStore {
    path: PathBuf,
    connection: Mutex<Connection>,
}

impl SqliteStore {
    /// Open (or create) the database at `path` and apply the schema.
    ///
    /// # Errors
    /// The file cannot be opened, or the schema cannot be applied.
    pub fn open(path: impl AsRef<Path>) -> Result<Self, StoreError> {
        let path = path.as_ref().to_path_buf();
        let connection = Connection::open(&path)?;
        connection.execute_batch("PRAGMA busy_timeout = 5000; PRAGMA foreign_keys = ON;")?;
        connection.execute_batch(SCHEMA)?;
        Ok(Self {
            path,
            connection: Mutex::new(connection),
        })
    }

    /// The file this store writes.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    fn connection(&self) -> Result<MutexGuard<'_, Connection>, StoreError> {
        self.connection
            .lock()
            .map_err(|_| StoreError::new("the store's connection is poisoned"))
    }
}

impl From<rusqlite::Error> for StoreError {
    fn from(error: rusqlite::Error) -> Self {
        Self::new(format!("sqlite: {error}"))
    }
}

fn row_to_session(row: &rusqlite::Row<'_>) -> rusqlite::Result<Session> {
    let state: String = row.get("state")?;
    Ok(Session {
        story_id: row.get("story_id")?,
        session_id: row.get("session_id")?,
        task: row.get("task")?,
        agent_ref: row.get("agent_ref")?,
        state: SessionState::parse(&state).unwrap_or(SessionState::Pending),
        payload: row.get("payload")?,
        attempt: u32::try_from(row.get::<_, i64>("attempt")?).unwrap_or(0),
        claimed_by: row.get("claimed_by")?,
        claimed_at: row
            .get::<_, Option<i64>>("claimed_at")?
            .map(Timestamp::from_seconds),
        heartbeat_at: row
            .get::<_, Option<i64>>("heartbeat_at")?
            .map(Timestamp::from_seconds),
        lease_expires_at: row
            .get::<_, Option<i64>>("lease_expires_at")?
            .map(Timestamp::from_seconds),
        closure_reason: row.get("closure_reason")?,
        closure_target: row.get("closure_target")?,
        closure_at: row
            .get::<_, Option<i64>>("closure_at")?
            .map(Timestamp::from_seconds),
        receipt: row.get("receipt")?,
        receipt_digest: row.get("receipt_digest")?,
        external_ref: row.get("external_ref")?,
        guidance: row.get("guidance")?,
        last_error: row.get("last_error")?,
        checkpoint_sha: row.get("checkpoint_sha")?,
        checkpoint_at: row
            .get::<_, Option<i64>>("checkpoint_at")?
            .map(Timestamp::from_seconds),
        created_at: Timestamp::from_seconds(row.get("created_at")?),
        updated_at: Timestamp::from_seconds(row.get("updated_at")?),
    })
}

fn optional_seconds(at: Option<Timestamp>) -> Option<i64> {
    at.map(Timestamp::seconds)
}

impl LeaseStore for SqliteStore {
    fn insert_session(&self, session: &Session) -> Result<bool, StoreError> {
        let connection = self.connection()?;
        let changed = connection.execute(
            "INSERT OR IGNORE INTO sessions (story_id, session_id, task, agent_ref, state, payload,
                 attempt, claimed_by, claimed_at, heartbeat_at, lease_expires_at, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
            params![
                session.story_id,
                session.session_id,
                session.task,
                session.agent_ref,
                session.state.as_str(),
                session.payload,
                i64::from(session.attempt),
                session.claimed_by,
                optional_seconds(session.claimed_at),
                optional_seconds(session.heartbeat_at),
                optional_seconds(session.lease_expires_at),
                session.created_at.seconds(),
                session.updated_at.seconds(),
            ],
        )?;
        Ok(changed == 1)
    }

    fn session_by_story(&self, story_id: &str) -> Result<Option<Session>, StoreError> {
        let connection = self.connection()?;
        let session = connection
            .query_row(
                &format!("SELECT {SESSION_COLUMNS} FROM sessions WHERE story_id = ?1"),
                params![story_id],
                row_to_session,
            )
            .optional()?;
        Ok(session)
    }

    fn session(&self, session_id: &str) -> Result<Option<Session>, StoreError> {
        let connection = self.connection()?;
        let session = connection
            .query_row(
                &format!("SELECT {SESSION_COLUMNS} FROM sessions WHERE session_id = ?1"),
                params![session_id],
                row_to_session,
            )
            .optional()?;
        Ok(session)
    }

    fn claim_pending(
        &self,
        story_id: &str,
        owner: &str,
        now: Timestamp,
        lease_expires_at: Timestamp,
    ) -> Result<bool, StoreError> {
        let connection = self.connection()?;
        let changed = connection.execute(
            "UPDATE sessions
                SET state = 'claimed', claimed_by = ?2, claimed_at = ?3, heartbeat_at = ?3,
                    lease_expires_at = ?4, attempt = attempt + 1, updated_at = ?3
              WHERE story_id = ?1 AND state = 'pending'",
            params![story_id, owner, now.seconds(), lease_expires_at.seconds()],
        )?;
        Ok(changed == 1)
    }

    fn save(&self, session: &Session) -> Result<(), StoreError> {
        let connection = self.connection()?;
        let changed = connection.execute(
            "UPDATE sessions SET task = ?2, agent_ref = ?3, state = ?4, payload = ?5, attempt = ?6,
                 claimed_by = ?7, claimed_at = ?8, heartbeat_at = ?9, lease_expires_at = ?10,
                 closure_reason = ?11, closure_target = ?12, closure_at = ?13, receipt = ?14,
                 receipt_digest = ?15, external_ref = ?16, guidance = ?17, last_error = ?18,
                 checkpoint_sha = ?19, checkpoint_at = ?20, updated_at = ?21
              WHERE session_id = ?1",
            params![
                session.session_id,
                session.task,
                session.agent_ref,
                session.state.as_str(),
                session.payload,
                i64::from(session.attempt),
                session.claimed_by,
                optional_seconds(session.claimed_at),
                optional_seconds(session.heartbeat_at),
                optional_seconds(session.lease_expires_at),
                session.closure_reason,
                session.closure_target,
                optional_seconds(session.closure_at),
                session.receipt,
                session.receipt_digest,
                session.external_ref,
                session.guidance,
                session.last_error,
                session.checkpoint_sha,
                optional_seconds(session.checkpoint_at),
                session.updated_at.seconds(),
            ],
        )?;
        if changed != 1 {
            return Err(StoreError::new(format!(
                "no session '{}' to save",
                session.session_id
            )));
        }
        Ok(())
    }

    fn working_with_expired_lease(&self, now: Timestamp) -> Result<Vec<Session>, StoreError> {
        self.select_sessions(
            &format!(
                "SELECT {SESSION_COLUMNS} FROM sessions
                  WHERE state IN ('claimed', 'running', 'blocked')
                    AND lease_expires_at IS NOT NULL AND lease_expires_at < ?1
                  ORDER BY updated_at ASC, session_id ASC"
            ),
            params![now.seconds()],
        )
    }

    fn pending(&self) -> Result<Vec<Session>, StoreError> {
        self.select_sessions(
            &format!(
                "SELECT {SESSION_COLUMNS} FROM sessions WHERE state = 'pending'
                  ORDER BY updated_at ASC, session_id ASC"
            ),
            params![],
        )
    }

    fn working(&self) -> Result<Vec<Session>, StoreError> {
        self.select_sessions(
            &format!(
                "SELECT {SESSION_COLUMNS} FROM sessions
                  WHERE state IN ('claimed', 'running', 'blocked')
                  ORDER BY updated_at ASC, session_id ASC"
            ),
            params![],
        )
    }

    fn queue(&self, limit: usize) -> Result<Vec<Session>, StoreError> {
        self.select_sessions(
            &format!(
                "SELECT {SESSION_COLUMNS} FROM sessions
                  ORDER BY updated_at DESC, session_id ASC LIMIT ?1"
            ),
            params![i64::try_from(limit).unwrap_or(i64::MAX)],
        )
    }

    fn states(&self) -> Result<Vec<SessionState>, StoreError> {
        let connection = self.connection()?;
        let mut statement = connection.prepare("SELECT state FROM sessions")?;
        let rows = statement.query_map(params![], |row| row.get::<_, String>(0))?;
        let mut states = Vec::new();
        for row in rows {
            states.push(SessionState::parse(&row?).unwrap_or(SessionState::Pending));
        }
        Ok(states)
    }

    fn append_transition(&self, transition: &Transition) -> Result<u64, StoreError> {
        let connection = self.connection()?;
        connection.execute(
            "INSERT INTO transitions (session, story_id, from_state, to_state, actor, reason, at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                transition.session,
                transition.story_id,
                transition.from_state,
                transition.to_state,
                transition.actor,
                transition.reason,
                transition.at.seconds(),
            ],
        )?;
        let seq = connection.last_insert_rowid();
        Ok(u64::try_from(seq).unwrap_or(0))
    }

    fn transitions(&self, story_id: &str, limit: usize) -> Result<Vec<Transition>, StoreError> {
        let connection = self.connection()?;
        let mut statement = connection.prepare(
            "SELECT seq, session, story_id, from_state, to_state, actor, reason, at
               FROM transitions WHERE story_id = ?1 ORDER BY seq ASC LIMIT ?2",
        )?;
        let rows = statement.query_map(
            params![story_id, i64::try_from(limit).unwrap_or(i64::MAX)],
            |row| {
                Ok(Transition {
                    seq: u64::try_from(row.get::<_, i64>(0)?).unwrap_or(0),
                    session: row.get(1)?,
                    story_id: row.get(2)?,
                    from_state: row.get(3)?,
                    to_state: row.get(4)?,
                    actor: row.get(5)?,
                    reason: row.get(6)?,
                    at: Timestamp::from_seconds(row.get(7)?),
                })
            },
        )?;
        let mut transitions = Vec::new();
        for row in rows {
            transitions.push(row?);
        }
        Ok(transitions)
    }

    fn transition_count(&self) -> Result<usize, StoreError> {
        let connection = self.connection()?;
        let count: i64 =
            connection.query_row("SELECT COUNT(*) FROM transitions", params![], |row| {
                row.get(0)
            })?;
        Ok(usize::try_from(count).unwrap_or(0))
    }

    fn outbox_insert(&self, row: &OutboxRow) -> Result<bool, StoreError> {
        let connection = self.connection()?;
        let changed = connection.execute(
            "INSERT OR IGNORE INTO outbox (idempotency_key, kind, state, payload, session, story_id,
                 attempts, next_attempt_at, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            params![
                row.key,
                row.kind,
                row.state.as_str(),
                row.payload,
                row.session,
                row.story_id,
                i64::from(row.attempts),
                row.next_attempt_at.seconds(),
                row.created_at.seconds(),
                row.updated_at.seconds(),
            ],
        )?;
        Ok(changed == 1)
    }

    fn outbox_claim(&self, now: Timestamp, limit: usize) -> Result<Vec<OutboxRow>, StoreError> {
        let mut connection = self.connection()?;
        let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let keys: Vec<String> = {
            let mut statement = transaction.prepare(
                "SELECT idempotency_key FROM outbox
                  WHERE state IN ('pending', 'retained') AND next_attempt_at <= ?1
                  ORDER BY updated_at ASC, idempotency_key ASC LIMIT ?2",
            )?;
            let rows = statement.query_map(
                params![now.seconds(), i64::try_from(limit).unwrap_or(i64::MAX)],
                |row| row.get::<_, String>(0),
            )?;
            rows.collect::<rusqlite::Result<Vec<String>>>()?
        };
        let mut claimed = Vec::new();
        for key in keys {
            transaction.execute(
                "UPDATE outbox SET state = 'sending', attempts = attempts + 1, updated_at = ?2
                  WHERE idempotency_key = ?1",
                params![key, now.seconds()],
            )?;
            if let Some(row) = read_outbox(&transaction, &key)? {
                claimed.push(row);
            }
        }
        transaction.commit()?;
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
        let connection = self.connection()?;
        let changed = connection.execute(
            "UPDATE outbox SET state = ?2, last_error = ?3, updated_at = ?4,
                 delivered_at = CASE WHEN ?2 = 'delivered' THEN ?4 ELSE delivered_at END,
                 next_attempt_at = COALESCE(?5, next_attempt_at)
              WHERE idempotency_key = ?1",
            params![
                key,
                state.as_str(),
                error,
                now.seconds(),
                retry_at.map(Timestamp::seconds)
            ],
        )?;
        Ok(changed == 1)
    }

    fn outbox(&self, key: &str) -> Result<Option<OutboxRow>, StoreError> {
        let connection = self.connection()?;
        read_outbox(&connection, key)
    }
}

impl SqliteStore {
    fn select_sessions(
        &self,
        sql: &str,
        parameters: impl rusqlite::Params,
    ) -> Result<Vec<Session>, StoreError> {
        let connection = self.connection()?;
        let mut statement = connection.prepare(sql)?;
        let rows = statement.query_map(parameters, row_to_session)?;
        let mut sessions = Vec::new();
        for row in rows {
            sessions.push(row?);
        }
        Ok(sessions)
    }
}

fn read_outbox(connection: &Connection, key: &str) -> Result<Option<OutboxRow>, StoreError> {
    let row = connection
        .query_row(
            "SELECT idempotency_key, kind, state, payload, session, story_id, attempts,
                    next_attempt_at, delivered_at, last_error, created_at, updated_at
               FROM outbox WHERE idempotency_key = ?1",
            params![key],
            |row| {
                let state: String = row.get("state")?;
                Ok(OutboxRow {
                    key: row.get("idempotency_key")?,
                    kind: row.get("kind")?,
                    state: OutboxState::parse(&state).unwrap_or(OutboxState::Pending),
                    payload: row.get("payload")?,
                    session: row.get("session")?,
                    story_id: row.get("story_id")?,
                    attempts: u32::try_from(row.get::<_, i64>("attempts")?).unwrap_or(0),
                    next_attempt_at: Timestamp::from_seconds(row.get("next_attempt_at")?),
                    delivered_at: row
                        .get::<_, Option<i64>>("delivered_at")?
                        .map(Timestamp::from_seconds),
                    last_error: row.get("last_error")?,
                    created_at: Timestamp::from_seconds(row.get("created_at")?),
                    updated_at: Timestamp::from_seconds(row.get("updated_at")?),
                })
            },
        )
        .optional()?;
    Ok(row)
}
