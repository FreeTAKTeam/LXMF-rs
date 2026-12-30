//! The tables of the owner database, and its upgrade from earlier releases.

use rusqlite::{params, Connection, TransactionBehavior};

use super::super::{StoreError, REPLAY_OVERHEAD};
use super::{records, SqlResult};
use crate::revision::Revision;

/// Current SQLite schema version (`PRAGMA user_version`).
const SCHEMA_VERSION: i64 = 4;
/// Rows backfilled per transaction during the v3 -> v4 `revision_id` migration.
const BACKFILL_CHUNK: i64 = 10_000;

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

pub(super) fn migrate(conn: &mut Connection) -> SqlResult<()> {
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
