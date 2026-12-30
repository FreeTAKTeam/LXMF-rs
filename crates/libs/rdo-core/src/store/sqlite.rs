//! SQLite owner store (feature `sqlite`): one database for many objects.

use std::collections::BTreeSet;
use std::path::Path;
use std::sync::Mutex;
use std::time::Duration;

use rusqlite::types::Type;
use rusqlite::{
    params, Connection, ErrorCode, OptionalExtension, Statement, Transaction, TransactionBehavior,
};

mod records;

use super::{
    lock, records as store_records, replay_cost, to_chain, BoundedOwnerStore, Chain, Commit,
    HistoryWindow, OwnerStore, Replay, ReplayKey, ReplayLimits, StoreError, StoreResult,
    REPLAY_OVERHEAD,
};
use crate::identity::{Destination, Digest, PublicIdentity};
use crate::owner::Status;
use crate::revision::{collect_named_into, Revision};

/// How long a transaction waits for another process using the database.
const BUSY_TIMEOUT: Duration = Duration::from_secs(5);
/// Prepared statements kept, enough for all of this store's.
const STATEMENTS: usize = 64;
/// Row of the usage tables holding the sum over all peers.
const TOTAL: &[u8] = &[];
/// Current SQLite schema version (`PRAGMA user_version`).
const SCHEMA_VERSION: i64 = 4;
/// Rows backfilled per transaction during the v3 -> v4 `revision_id` migration.
const BACKFILL_CHUNK: i64 = 10_000;

/// Durable [`OwnerStore`]. A commit returns only after SQLite has synced it to
/// the disk. Object private keys are not stored here.
pub struct SqliteStore {
    limits: ReplayLimits,
    conn: Mutex<Connection>,
}

impl SqliteStore {
    /// Opens or creates the database file, which must hold nothing else.
    pub fn open(path: impl AsRef<Path>) -> StoreResult<Self> {
        Self::open_with_limits(path, ReplayLimits::default())
    }

    pub fn open_with_limits(path: impl AsRef<Path>, limits: ReplayLimits) -> StoreResult<Self> {
        Ok(Self { limits, conn: Mutex::new(connect(path.as_ref())?) })
    }

    /// Runs one operation on the database and reports its errors as the store's.
    fn run<T>(&self, work: impl FnOnce(&mut Connection) -> SqlResult<T>) -> StoreResult<T> {
        Ok(work(&mut lock(&self.conn))?)
    }
}

fn connect(path: &Path) -> SqlResult<Connection> {
    let mut conn = Connection::open(path)?;
    conn.busy_timeout(BUSY_TIMEOUT)?;
    conn.set_prepared_statement_cache_capacity(STATEMENTS);
    migrate(&mut conn)?;
    // WAL with FULL syncs the log once in every commit, before it returns.
    // WAL with NORMAL would lose the last commits on power failure.
    let mode: String = conn.query_row("PRAGMA journal_mode=WAL", [], |row| row.get(0))?;
    conn.pragma_update(None, "synchronous", "FULL")?;
    // On macOS a plain fsync leaves data in the drive's cache.
    conn.pragma_update(None, "fullfsync", true)?;
    let synchronous: i64 = conn.pragma_query_value(None, "synchronous", |row| row.get(0))?;
    if mode != "wal" || synchronous != 2 {
        return Err(StoreError::Failed(format!(
            "durable commits need a local WAL database with synchronous=FULL, \
                 got journal_mode={mode}, synchronous={synchronous}"
        ))
        .into());
    }
    Ok(conn)
}

/// The base tables and triggers for schema v1..v4.
fn owners_schema(with_revision_id: bool) -> String {
    let revisions = if with_revision_id {
        "CREATE TABLE rdo_revisions (
            object BLOB NOT NULL,
            seq INTEGER NOT NULL,
            bytes BLOB NOT NULL,
            revision_id BLOB NOT NULL CHECK(length(revision_id)=32),
            PRIMARY KEY(object, seq)
         );
         CREATE UNIQUE INDEX idx_rdo_revisions_object_id ON rdo_revisions(object, revision_id);"
    } else {
        "CREATE TABLE rdo_revisions (
            object BLOB NOT NULL, seq INTEGER NOT NULL, bytes BLOB NOT NULL,
            PRIMARY KEY(object, seq)
         );"
    };
    format!(
        "CREATE TABLE rdo_objects (
            object BLOB PRIMARY KEY CHECK(length(object)=16),
            head BLOB NOT NULL CHECK(length(head)=32)
         ) WITHOUT ROWID;
         {revisions}
         CREATE TABLE rdo_replay (
            initiator BLOB NOT NULL CHECK(length(initiator)=16),
            object BLOB NOT NULL, id BLOB NOT NULL, request BLOB NOT NULL,
            status INTEGER NOT NULL, version BLOB, expires INTEGER NOT NULL,
            PRIMARY KEY(initiator, object, id)
         );
         CREATE INDEX rdo_replay_expiry ON rdo_replay(expires);
         -- Trigger-maintained sums, so a commit does not scan live records.
         CREATE TABLE rdo_replay_usage (
            initiator BLOB PRIMARY KEY, bytes INTEGER NOT NULL
         ) WITHOUT ROWID;
         CREATE TRIGGER rdo_replay_added AFTER INSERT ON rdo_replay BEGIN
            INSERT INTO rdo_replay_usage(initiator, bytes)
               VALUES (NEW.initiator, length(NEW.request) + {REPLAY_OVERHEAD}),
                      (x'', length(NEW.request) + {REPLAY_OVERHEAD})
               ON CONFLICT(initiator) DO UPDATE SET bytes = bytes + excluded.bytes;
         END;
         CREATE TRIGGER rdo_replay_dropped AFTER DELETE ON rdo_replay BEGIN
            UPDATE rdo_replay_usage SET bytes = bytes - length(OLD.request) - {REPLAY_OVERHEAD}
               WHERE initiator IN (OLD.initiator, x'');
            DELETE FROM rdo_replay_usage WHERE initiator = OLD.initiator AND bytes = 0;
         END;"
    )
}

/// Upgrade steps from v1 -> v2 -> v3.
fn legacy_steps() -> [String; 2] {
    ["ALTER TABLE rdo_objects ADD COLUMN statement BLOB;".into(), records::schema()]
}

fn migrate(conn: &mut Connection) -> SqlResult<()> {
    let taken = {
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let version: i64 = tx.pragma_query_value(None, "user_version", |row| row.get(0))?;
        if version == SCHEMA_VERSION {
            return Ok(());
        }
        let taken = usize::try_from(version)
            .ok()
            .filter(|v| *v <= 3)
            .ok_or_else(|| StoreError::Failed(format!("unsupported schema version {version}")))?;
        if taken == 0 {
            let used: bool =
                tx.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master)", [], |row| row.get(0))?;
            if used {
                return Err(StoreError::Failed(
                    "the database belongs to another application".into(),
                )
                .into());
            }
            tx.execute_batch(&owners_schema(true))?;
            for step in legacy_steps() {
                tx.execute_batch(&step)?;
            }
            tx.pragma_update(None, "user_version", SCHEMA_VERSION)?;
            tx.commit()?;
            return Ok(());
        }
        if taken < 3 {
            let steps = legacy_steps();
            for step in &steps[taken - 1..] {
                tx.execute_batch(step)?;
            }
            tx.pragma_update(None, "user_version", 3i64)?;
        }
        tx.commit()?;
        taken
    };
    debug_assert!(taken <= 3);
    migrate_revisions_v4(conn)
}

/// Resumable, bounded-RAM chunked migration from schema v3 to v4:
/// adds `revision_id BLOB`, backfills in chunks of `BACKFILL_CHUNK` rows, then
/// rebuilds `rdo_revisions` with `NOT NULL`, `PRIMARY KEY(object, seq)`, and
/// `UNIQUE INDEX idx_rdo_revisions_object_id ON rdo_revisions(object, revision_id)`.
fn migrate_revisions_v4(conn: &mut Connection) -> SqlResult<()> {
    // Step A: ensure `revision_id` column exists.
    {
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let version: i64 = tx.pragma_query_value(None, "user_version", |row| row.get(0))?;
        if version >= SCHEMA_VERSION {
            return Ok(());
        }
        let has_column = tx
            .prepare("PRAGMA table_info(rdo_revisions)")?
            .query_map([], |row| row.get::<_, String>(1))?
            .collect::<rusqlite::Result<Vec<_>>>()?
            .iter()
            .any(|name| name == "revision_id");
        if !has_column {
            tx.execute_batch("ALTER TABLE rdo_revisions ADD COLUMN revision_id BLOB;")?;
        }
        tx.commit()?;
    }

    // Step B: backfill NULL `revision_id` rows in bounded transactions.
    loop {
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let version: i64 = tx.pragma_query_value(None, "user_version", |row| row.get(0))?;
        if version >= SCHEMA_VERSION {
            return Ok(());
        }
        let rows: Vec<(Vec<u8>, i64, Vec<u8>)> = {
            let mut stmt = tx.prepare_cached(
                "SELECT object, seq, bytes FROM rdo_revisions
                 WHERE revision_id IS NULL LIMIT ?1",
            )?;
            let mapped = stmt
                .query_map([BACKFILL_CHUNK], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?;
            mapped.collect::<rusqlite::Result<Vec<_>>>()?
        };
        if rows.is_empty() {
            break;
        }
        {
            let mut update = tx.prepare_cached(
                "UPDATE rdo_revisions SET revision_id = ?1 WHERE object = ?2 AND seq = ?3",
            )?;
            for (object, seq, bytes) in rows {
                let revision = Revision::decode_stored(&bytes).map_err(|error| {
                    StoreError::Corrupt(format!(
                        "revision decode failed during v4 migration (seq {seq}): {error}"
                    ))
                })?;
                update.execute(params![revision.id, object, seq])?;
            }
        }
        tx.commit()?;
    }

    // Step C: enforce NOT NULL + unique index and bump `user_version = 4`.
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let version: i64 = tx.pragma_query_value(None, "user_version", |row| row.get(0))?;
    if version >= SCHEMA_VERSION {
        return Ok(());
    }
    let nulls_left: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM rdo_revisions WHERE revision_id IS NULL)",
        [],
        |row| row.get(0),
    )?;
    if nulls_left {
        return Err(StoreError::Failed(
            "cannot finalize v4 migration with NULL revision_id rows remaining".into(),
        )
        .into());
    }
    tx.execute_batch(
        "CREATE TABLE rdo_revisions_v4 (
            object BLOB NOT NULL,
            seq INTEGER NOT NULL,
            bytes BLOB NOT NULL,
            revision_id BLOB NOT NULL CHECK(length(revision_id)=32),
            PRIMARY KEY(object, seq)
         );
         INSERT INTO rdo_revisions_v4(object, seq, bytes, revision_id)
            SELECT object, seq, bytes, revision_id FROM rdo_revisions;
         DROP TABLE rdo_revisions;
         ALTER TABLE rdo_revisions_v4 RENAME TO rdo_revisions;
         CREATE UNIQUE INDEX idx_rdo_revisions_object_id ON rdo_revisions(object, revision_id);",
    )?;
    tx.pragma_update(None, "user_version", SCHEMA_VERSION)?;
    Ok(tx.commit()?)
}

impl OwnerStore for SqliteStore {
    fn create(
        &self,
        object: &Destination,
        key: Option<&PublicIdentity>,
        chain: &[Revision],
    ) -> StoreResult<()> {
        let stored = to_chain(key, chain)?;
        self.run(|conn| {
            let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
            if head(&tx, object)?.is_some() {
                return Err(StoreError::ObjectExists.into());
            }
            records::remove_replica(&tx, object)?;
            tx.execute(
                "INSERT INTO rdo_objects(object, head, key) VALUES (?1, ?2, ?3)",
                params![object, stored.head, key.map(|key| key.0)],
            )?;
            for (seq, revision) in (0i64..).zip(chain) {
                tx.execute(
                    "INSERT INTO rdo_revisions(object, seq, bytes, revision_id)
                     VALUES (?1, ?2, ?3, ?4)",
                    params![object, seq, revision.bytes, revision.id],
                )?;
            }
            records::list_head(&tx, object)?;
            Ok(tx.commit()?)
        })
    }

    fn load(&self, object: &Destination) -> StoreResult<Chain> {
        self.run(|conn| {
            // One read transaction, so head and revisions belong together.
            let tx = conn.transaction()?;
            let row = tx
                .prepare_cached("SELECT head, key, statement FROM rdo_objects WHERE object = ?1")?
                .query_row([object], |row| {
                    Ok((row.get(0)?, row.get::<_, Option<_>>(1)?, row.get(2)?))
                })
                .optional()?;
            let revisions = tx
                .prepare_cached("SELECT bytes FROM rdo_revisions WHERE object = ?1 ORDER BY seq")?
                .query_map([object], |row| row.get(0))?
                .collect::<rusqlite::Result<Vec<Vec<u8>>>>()?;
            match row {
                Some((head, key, statement)) => {
                    Ok(Chain { head, revisions, key: key.map(PublicIdentity), statement })
                }
                None if revisions.is_empty() => Err(StoreError::UnknownObject.into()),
                None => Err(StoreError::Corrupt("revisions without their object".into()).into()),
            }
        })
    }

    fn set_key(&self, object: &Destination, key: &PublicIdentity) -> StoreResult<()> {
        self.run(|conn| {
            let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
            tx.execute(
                "UPDATE rdo_objects SET key = ?2 WHERE object = ?1",
                params![object, key.0],
            )?;
            records::list_head(&tx, object)?;
            Ok(tx.commit()?)
        })
    }

    fn set_statement(&self, object: &Destination, statement: Option<&[u8]>) -> StoreResult<()> {
        self.run(|conn| {
            let changed = conn
                .prepare_cached("UPDATE rdo_objects SET statement = ?2 WHERE object = ?1")?
                .execute(params![object, statement])?;
            if changed == 0 {
                return Err(StoreError::UnknownObject.into());
            }
            Ok(())
        })
    }

    fn replay(&self, key: &ReplayKey, now: u64) -> StoreResult<Option<Replay>> {
        self.run(|conn| {
            let mut statement = conn.prepare_cached(
                "SELECT request, status, version, expires FROM rdo_replay
             WHERE initiator = ?1 AND object = ?2 AND id = ?3 AND expires > ?4",
            )?;
            let row = statement
                .query_row(params![key.initiator, key.object, key.id, seconds(now)?], |row| {
                    Ok((row.get(0)?, row.get::<_, u8>(1)?, row.get(2)?, row.get::<_, i64>(3)?))
                })
                .optional()?;
            let Some((request, status, version, expires)) = row else { return Ok(None) };
            let status = Status::from_u64(status.into())
                .map_err(|_| StoreError::Corrupt(format!("replay status {status}")))?;
            let expires = u64::try_from(expires)
                .map_err(|_| StoreError::Corrupt(format!("replay expiry {expires}")))?;
            Ok(Some(Replay { request, status, version, expires }))
        })
    }

    fn commit(&self, commit: &Commit<'_>, now: u64) -> StoreResult<()> {
        let Commit { key, expected, successor, replay } = commit;
        self.run(|conn| {
            // Immediate: take the write lock before reading the head, so another
            // process cannot commit between the comparison and the write.
            let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
            tx.prepare_cached("DELETE FROM rdo_replay WHERE expires <= ?1")?
                .execute([seconds(now)?])?;
            let answered: bool = tx
                .prepare_cached(
                    "SELECT EXISTS(SELECT 1 FROM rdo_replay
                 WHERE initiator = ?1 AND object = ?2 AND id = ?3)",
                )?
                .query_row(params![key.initiator, key.object, key.id], |row| row.get(0))?;
            if answered || head(&tx, &key.object)?.ok_or(StoreError::UnknownObject)? != *expected {
                return Err(StoreError::Conflict.into());
            }
            let cost = replay_cost(replay);
            if usage(&tx, &key.initiator)?.saturating_add(cost) > self.limits.per_initiator
                || usage(&tx, TOTAL)?.saturating_add(cost) > self.limits.total
            {
                return Err(StoreError::ReplayFull.into());
            }
            if let Some(successor) = successor {
                records::unlist_head(&tx, &key.object)?;
                // Without earlier revisions MAX is null, which `seq` refuses.
                tx.prepare_cached(
                    "INSERT INTO rdo_revisions(object, seq, bytes, revision_id)
                 SELECT ?1, MAX(seq) + 1, ?2, ?3 FROM rdo_revisions WHERE object = ?1",
                )?
                .execute(params![key.object, successor.bytes, successor.id])?;
                tx.prepare_cached("UPDATE rdo_objects SET head = ?2 WHERE object = ?1")?
                    .execute([&key.object[..], &successor.id])?;
                records::list_head(&tx, &key.object)?;
            }
            tx.prepare_cached(
                "INSERT INTO rdo_replay(initiator, object, id, request, status, version, expires)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            )?
            .execute(params![
                key.initiator,
                key.object,
                key.id,
                replay.request,
                replay.status as u8,
                replay.version,
                seconds(replay.expires)?,
            ])?;
            Ok(tx.commit()?)
        })
    }
}

impl BoundedOwnerStore for SqliteStore {
    fn exists(&self, object: &Destination) -> StoreResult<bool> {
        self.run(|conn| {
            let found = conn
                .prepare_cached("SELECT 1 FROM rdo_objects WHERE object = ?1")?
                .exists([object])?;
            Ok(found)
        })
    }

    fn load_window(
        &self,
        object: &Destination,
        window: usize,
    ) -> StoreResult<Option<HistoryWindow>> {
        if window == 0 {
            return Err(StoreError::Failed("history window must be at least 1".into()));
        }
        let limit = i64::try_from(window)
            .map_err(|_| StoreError::Failed(format!("history window {window} is out of range")))?;
        self.run(|conn| {
            // One read transaction so head, metadata and window rows belong together.
            let tx = conn.transaction()?;
            let row = tx
                .prepare_cached("SELECT head, key, statement FROM rdo_objects WHERE object = ?1")?
                .query_row([object], |row| {
                    Ok((row.get(0)?, row.get::<_, Option<_>>(1)?, row.get(2)?))
                })
                .optional()?;
            let mut rows: Vec<(i64, Vec<u8>)> = tx
                .prepare_cached(
                    "SELECT seq, bytes FROM rdo_revisions
                 WHERE object = ?1 ORDER BY seq DESC LIMIT ?2",
                )?
                .query_map(params![object, limit], |row| Ok((row.get(0)?, row.get(1)?)))?
                .collect::<rusqlite::Result<_>>()?;
            match row {
                Some((head, key, statement)) => {
                    if rows.is_empty() {
                        return Err(StoreError::Corrupt("object without revisions".into()).into());
                    }
                    let head_seq = u64::try_from(rows[0].0).map_err(|_| {
                        StoreError::Corrupt(format!("negative revision seq {}", rows[0].0))
                    })?;
                    rows.reverse();
                    for pair in rows.windows(2) {
                        let a = u64::try_from(pair[0].0).map_err(|_| {
                            StoreError::Corrupt(format!("negative revision seq {}", pair[0].0))
                        })?;
                        let b = u64::try_from(pair[1].0).map_err(|_| {
                            StoreError::Corrupt(format!("negative revision seq {}", pair[1].0))
                        })?;
                        if b != a + 1 {
                            return Err(StoreError::Corrupt(format!(
                                "gap in revision seqs: {a} followed by {b}"
                            ))
                            .into());
                        }
                    }
                    let revisions = rows.into_iter().map(|(_, bytes)| bytes).collect();
                    Ok(Some(HistoryWindow {
                        head,
                        head_seq,
                        revisions,
                        key: key.map(PublicIdentity),
                        statement,
                    }))
                }
                None if rows.is_empty() => Ok(None),
                None => Err(StoreError::Corrupt("revisions without their object".into()).into()),
            }
        })
    }

    fn load_revision(&self, object: &Destination, id: &Digest) -> StoreResult<Option<Vec<u8>>> {
        self.run(|conn| {
            let bytes = conn
                .prepare_cached(
                    "SELECT bytes FROM rdo_revisions WHERE object = ?1 AND revision_id = ?2",
                )?
                .query_row(params![object, id], |row| row.get(0))
                .optional()?;
            Ok(bytes)
        })
    }

    fn withdrawal_targets(
        &self,
        object: &Destination,
        expected_head: &Digest,
        limit: usize,
    ) -> StoreResult<Vec<Destination>> {
        self.run(|conn| {
            // Single read snapshot asserting stored head == expected_head.
            let tx = conn.transaction()?;
            let stored_head = head(&tx, object)?.ok_or(StoreError::UnknownObject)?;
            if stored_head != *expected_head {
                return Err(StoreError::Conflict.into());
            }
            if limit == 0 {
                return Ok(Vec::new());
            }
            let mut stmt = tx.prepare_cached(
                "SELECT bytes FROM rdo_revisions WHERE object = ?1 ORDER BY seq DESC",
            )?;
            let mut rows = stmt.query([object])?;
            let mut named = BTreeSet::new();
            let mut first = true;
            while let Some(row) = rows.next()? {
                let bytes: Vec<u8> = row.get(0)?;
                let revision = store_records::stored(Revision::decode_stored(&bytes))?;
                if first {
                    if revision.id != *expected_head {
                        return Err(StoreError::Corrupt(
                            "head revision bytes do not match recorded head".into(),
                        )
                        .into());
                    }
                    first = false;
                }
                if collect_named_into(&mut named, &revision, limit) {
                    break;
                }
            }
            Ok(named.into_iter().collect())
        })
    }

    fn load_records_page(
        &self,
        object: &Destination,
        from_seq: u64,
        limit: usize,
    ) -> StoreResult<Vec<(u64, Vec<u8>)>> {
        if limit == 0 {
            return Ok(Vec::new());
        }
        let from = i64::try_from(from_seq)
            .map_err(|_| StoreError::Failed(format!("seq {from_seq} is out of range")))?;
        let limit = i64::try_from(limit)
            .map_err(|_| StoreError::Failed(format!("page limit {limit} is out of range")))?;
        self.run(|conn| {
            let rows = conn
                .prepare_cached(
                    "SELECT seq, bytes FROM rdo_revisions
                 WHERE object = ?1 AND seq >= ?2 ORDER BY seq ASC LIMIT ?3",
                )?
                .query_map(params![object, from, limit], |row| {
                    let seq: i64 = row.get(0)?;
                    let bytes: Vec<u8> = row.get(1)?;
                    Ok((seq, bytes))
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            rows.into_iter()
                .map(|(seq, bytes)| {
                    let seq = u64::try_from(seq)
                        .map_err(|_| StoreError::Corrupt(format!("negative revision seq {seq}")))?;
                    Ok((seq, bytes))
                })
                .collect()
        })
    }
}

fn head(tx: &Transaction<'_>, object: &Destination) -> SqlResult<Option<Digest>> {
    Ok(tx
        .prepare_cached("SELECT head FROM rdo_objects WHERE object = ?1")?
        .query_row([object], |row| row.get(0))
        .optional()?)
}

fn usage(tx: &Transaction<'_>, initiator: &[u8]) -> SqlResult<usize> {
    let mut statement =
        tx.prepare_cached("SELECT bytes FROM rdo_replay_usage WHERE initiator = ?1")?;
    read_sum(&mut statement, initiator)
}

/// The sum that a usage table keeps for one peer, zero without a row.
fn read_sum(statement: &mut Statement<'_>, peer: &[u8]) -> SqlResult<usize> {
    let bytes: Option<i64> = statement.query_row([peer], |row| row.get(0)).optional()?;
    usize::try_from(bytes.unwrap_or(0))
        .map_err(|_| StoreError::Corrupt("negative usage".into()).into())
}

fn seconds(time: u64) -> StoreResult<i64> {
    i64::try_from(time).map_err(|_| StoreError::Failed(format!("time {time} is out of range")))
}

type SqlResult<T> = std::result::Result<T, SqlError>;

/// An error inside this store. It keeps the types of `rusqlite` out of the public
/// API: a `From<rusqlite::Error>` on [`StoreError`] would tie users to its version.
enum SqlError {
    Sqlite(rusqlite::Error),
    Store(StoreError),
}

impl From<rusqlite::Error> for SqlError {
    fn from(error: rusqlite::Error) -> Self {
        Self::Sqlite(error)
    }
}

impl From<StoreError> for SqlError {
    fn from(error: StoreError) -> Self {
        Self::Store(error)
    }
}

impl From<SqlError> for StoreError {
    fn from(error: SqlError) -> Self {
        let error = match error {
            SqlError::Sqlite(error) => error,
            SqlError::Store(error) => return error,
        };
        let corrupt = match &error {
            rusqlite::Error::InvalidColumnType(..)
            | rusqlite::Error::IntegralValueOutOfRange(..)
            | rusqlite::Error::FromSqlConversionFailure(_, Type::Blob, _) => true,
            other => matches!(
                other.sqlite_error_code(),
                Some(ErrorCode::DatabaseCorrupt | ErrorCode::NotADatabase)
            ),
        };
        if corrupt {
            Self::Corrupt(error.to_string())
        } else {
            Self::Failed(error.to_string())
        }
    }
}
