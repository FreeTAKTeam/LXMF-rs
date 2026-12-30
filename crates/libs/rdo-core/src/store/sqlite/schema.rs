//! The tables of the owner database.

use rusqlite::{Connection, TransactionBehavior};

use super::super::{StoreError, REPLAY_OVERHEAD};
use super::{records, SqlResult};

/// The only schema this store opens (`PRAGMA user_version`).
const SCHEMA_VERSION: i64 = 4;

fn owners_schema() -> String {
    format!(
        "CREATE TABLE rdo_objects (
            object BLOB PRIMARY KEY CHECK(length(object)=16),
            head BLOB NOT NULL CHECK(length(head)=32),
            statement BLOB, key BLOB
         ) WITHOUT ROWID;
         CREATE TABLE rdo_revisions (
            object BLOB NOT NULL, seq INTEGER NOT NULL, bytes BLOB NOT NULL,
            revision_id BLOB NOT NULL CHECK(length(revision_id)=32),
            PRIMARY KEY(object, seq)
         );
         CREATE UNIQUE INDEX idx_rdo_revisions_object_id ON rdo_revisions(object, revision_id);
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

/// Creates the tables in an empty database, and refuses one of another schema
/// or application.
pub(super) fn prepare(conn: &mut Connection) -> SqlResult<()> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let version: i64 = tx.pragma_query_value(None, "user_version", |row| row.get(0))?;
    if version == SCHEMA_VERSION {
        return Ok(());
    }
    if version != 0 {
        return Err(StoreError::Failed(format!(
            "unsupported schema version {version}, expected {SCHEMA_VERSION}"
        ))
        .into());
    }
    let used: bool =
        tx.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master)", [], |row| row.get(0))?;
    if used {
        return Err(StoreError::Failed("the database belongs to another application".into()).into());
    }
    tx.execute_batch(&owners_schema())?;
    tx.execute_batch(&records::schema())?;
    tx.pragma_update(None, "user_version", SCHEMA_VERSION)?;
    Ok(tx.commit()?)
}
