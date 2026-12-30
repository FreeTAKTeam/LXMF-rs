//! [`RecordStore`] in the owner database: replicas, and an index over them and
//! the owned heads.

use rusqlite::{params, Connection, OptionalExtension, Row, Transaction, TransactionBehavior};

use super::super::records::{
    decide, stored, Change, Decision, Provenance, RecordStore, Replica, Scope, Terms,
    REPLICA_OVERHEAD,
};
use super::super::StoreResult;
use super::{read_sum, seconds, SqlResult, SqliteStore, TOTAL};
use crate::identity::{Destination, PublicIdentity};
use crate::record::{self, Record};
use crate::references::{references, Query, Reference};
use crate::revision::Revision;

/// Owned objects of an earlier schema get their key, and with it their index
/// entries, when their owner opens them.
pub(super) fn schema() -> String {
    let cost = |row: &str| {
        format!(
            "(length({row}.key) + length({row}.revision) + ifnull(length({row}.statement), 0)
              + ifnull(length({row}.rival), 0) + {REPLICA_OVERHEAD})"
        )
    };
    let (new, old) = (cost("NEW"), cost("OLD"));
    format!(
        "ALTER TABLE rdo_objects ADD COLUMN key BLOB;
         CREATE TABLE rdo_replicas (
            object BLOB PRIMARY KEY CHECK(length(object)=16),
            key BLOB NOT NULL CHECK(length(key)=64),
            revision BLOB NOT NULL, statement BLOB, rival BLOB,
            sender BLOB NOT NULL CHECK(length(sender)=16), received INTEGER NOT NULL
         );
         -- The key order is the order of lookup results.
         CREATE TABLE rdo_references (
            target BLOB NOT NULL, object BLOB NOT NULL, ends INTEGER NOT NULL,
            kind TEXT NOT NULL, source_role TEXT, destination_role TEXT,
            PRIMARY KEY(target, object)
         ) WITHOUT ROWID;
         CREATE TABLE rdo_replica_usage (
            sender BLOB PRIMARY KEY, bytes INTEGER NOT NULL
         ) WITHOUT ROWID;
         CREATE TRIGGER rdo_replica_added AFTER INSERT ON rdo_replicas BEGIN
            INSERT INTO rdo_replica_usage(sender, bytes)
               VALUES (NEW.sender, {new}), (x'', {new})
               ON CONFLICT(sender) DO UPDATE SET bytes = bytes + excluded.bytes;
         END;
         CREATE TRIGGER rdo_replica_dropped AFTER DELETE ON rdo_replicas BEGIN
            UPDATE rdo_replica_usage SET bytes = bytes - {old}
               WHERE sender IN (OLD.sender, x'');
            DELETE FROM rdo_replica_usage WHERE sender = OLD.sender AND bytes = 0;
         END;"
    )
}

/// Adds the head of an owned v2 object to the index.
pub(super) fn list_head(tx: &Transaction<'_>, object: &Destination) -> SqlResult<()> {
    owned_head(tx, object)?.map_or(Ok(()), |head| list(tx, &head))
}

pub(super) fn unlist_head(tx: &Transaction<'_>, object: &Destination) -> SqlResult<()> {
    owned_head(tx, object)?.map_or(Ok(()), |head| unlist(tx, &head))
}

/// `None` also for a v1 object, which has no key here.
fn owned_head(tx: &Transaction<'_>, object: &Destination) -> SqlResult<Option<Revision>> {
    let owned = owned(tx, object)?.and_then(|owned| owned.key.is_some().then_some(owned.head));
    Ok(owned.map(|bytes| stored(Revision::decode_stored(&bytes))).transpose()?)
}

struct Owned {
    key: Option<[u8; 64]>,
    statement: Option<Vec<u8>>,
    head: Vec<u8>,
}

fn owned(conn: &Connection, object: &Destination) -> SqlResult<Option<Owned>> {
    Ok(conn
        .prepare_cached(
            "SELECT key, statement, (SELECT bytes FROM rdo_revisions
                WHERE object = ?1 ORDER BY seq DESC LIMIT 1)
             FROM rdo_objects WHERE object = ?1",
        )?
        .query_row([object], |row| {
            Ok(Owned { key: row.get(0)?, statement: row.get(1)?, head: row.get(2)? })
        })
        .optional()?)
}

fn list(tx: &Transaction<'_>, head: &Revision) -> SqlResult<()> {
    let mut insert = tx.prepare_cached(
        "INSERT INTO rdo_references(target, object, ends, kind, source_role, destination_role)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
    )?;
    for Reference { target, ends, kind, source_role, destination_role } in references(head) {
        insert.execute(params![target, head.object, ends, kind, source_role, destination_role])?;
    }
    Ok(())
}

fn unlist(tx: &Transaction<'_>, head: &Revision) -> SqlResult<()> {
    let mut delete =
        tx.prepare_cached("DELETE FROM rdo_references WHERE target = ?1 AND object = ?2")?;
    for entry in references(head) {
        delete.execute([entry.target, head.object])?;
    }
    Ok(())
}

pub(super) fn remove_replica(tx: &Transaction<'_>, object: &Destination) -> SqlResult<bool> {
    let Some(replica) = replica(tx, object)? else { return Ok(false) };
    unlist(tx, &stored(Revision::decode_stored(&replica.revision))?)?;
    delete_replica(tx, object)?;
    Ok(true)
}

fn delete_replica(tx: &Transaction<'_>, object: &Destination) -> SqlResult<()> {
    tx.prepare_cached("DELETE FROM rdo_replicas WHERE object = ?1")?.execute([object])?;
    Ok(())
}

fn replica(conn: &Connection, object: &Destination) -> SqlResult<Option<Replica>> {
    let mut statement = conn.prepare_cached(
        "SELECT key, revision, statement, rival, sender, received
         FROM rdo_replicas WHERE object = ?1",
    )?;
    let row = statement.query_row([object], |row| {
        let received: i64 = row.get(5)?;
        Ok(Replica {
            key: PublicIdentity(row.get(0)?),
            revision: row.get(1)?,
            statement: row.get(2)?,
            rival: row.get(3)?,
            from: Provenance {
                sender: row.get(4)?,
                received: u64::try_from(received)
                    .map_err(|_| rusqlite::Error::IntegralValueOutOfRange(5, received))?,
            },
        })
    });
    Ok(row.optional()?)
}

fn record(conn: &Connection, object: &Destination) -> SqlResult<Option<Vec<u8>>> {
    match owned(conn, object)? {
        Some(Owned { key, statement, head }) => {
            let key = key.map(PublicIdentity);
            Ok(key.map(|key| record::encode(&key, &head, statement.as_deref())))
        }
        None => Ok(replica(conn, object)?.map(|replica| replica.record())),
    }
}

fn reference(row: &Row<'_>) -> rusqlite::Result<(Destination, Reference)> {
    Ok((
        row.get(1)?,
        Reference {
            target: row.get(0)?,
            ends: row.get(2)?,
            kind: row.get(3)?,
            source_role: row.get(4)?,
            destination_role: row.get(5)?,
        },
    ))
}

fn exists(conn: &Connection, sql: &str, object: &Destination) -> SqlResult<bool> {
    Ok(conn.prepare_cached(sql)?.exists([object])?)
}

fn keep(tx: &Transaction<'_>, offered: &Record, terms: &Terms) -> SqlResult<bool> {
    let object = offered.object().destination();
    let is_owned =
        |object: &Destination| exists(tx, "SELECT 1 FROM rdo_objects WHERE object = ?1", object);
    if is_owned(&object)? {
        let mut held =
            tx.prepare_cached("SELECT 1 FROM rdo_revisions WHERE object = ?1 AND bytes = ?2")?;
        return Ok(held.exists(params![object, offered.revision().bytes])?);
    }
    let decision = decide(replica(tx, &object)?, offered, terms, |named| {
        for object in named {
            let is_held = terms.scope == Scope::NamesHeld
                && exists(tx, "SELECT 1 FROM rdo_replicas WHERE object = ?1", object)?;
            if is_held || is_owned(object)? {
                return Ok(true);
            }
        }
        Ok(terms.scope == Scope::Any)
    })?;
    let change = match decision {
        Decision::Leave(answer) => return Ok(answer),
        Decision::Store(change) => change,
    };
    let Change { replica, held, head, if_full } = &*change;
    let mut sums = tx.prepare_cached("SELECT bytes FROM rdo_replica_usage WHERE sender = ?1")?;
    let (mine, total) = (read_sum(&mut sums, &replica.from.sender)?, read_sum(&mut sums, TOTAL)?);
    if !change.fits(&terms.limits, mine, total) {
        return Ok(*if_full);
    }
    if let Some((_, old)) = held {
        unlist(tx, old)?;
        delete_replica(tx, &object)?;
    }
    tx.prepare_cached(
        "INSERT INTO rdo_replicas(object, key, revision, statement, rival, sender, received)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
    )?
    .execute(params![
        object,
        replica.key.0,
        replica.revision,
        replica.statement,
        replica.rival,
        replica.from.sender,
        seconds(replica.from.received)?,
    ])?;
    list(tx, head)?;
    Ok(true)
}

impl RecordStore for SqliteStore {
    fn record(&self, object: &Destination) -> StoreResult<Option<Vec<u8>>> {
        self.run(|conn| {
            // One read transaction, so key and head belong together.
            let tx = conn.transaction()?;
            record(&tx, object)
        })
    }

    fn referring(&self, query: &Query, most: usize) -> StoreResult<Vec<Destination>> {
        self.run(|conn| {
            let mut statement = conn.prepare_cached(
                "SELECT target, object, ends, kind, source_role, destination_role
             FROM rdo_references WHERE target = ?1 AND object > ?2 ORDER BY object",
            )?;
            let after = query.after.as_ref().map_or(&[][..], |after| &after[..]);
            let mut rows = statement.query([&query.object[..], after])?;
            let mut found = Vec::new();
            while found.len() < most {
                let Some(row) = rows.next()? else { break };
                let (object, entry) = reference(row)?;
                if entry.matches(query) {
                    found.push(object);
                }
            }
            Ok(found)
        })
    }

    fn matching_record(&self, query: &Query, object: &Destination) -> StoreResult<Option<Vec<u8>>> {
        self.run(|conn| {
            let tx = conn.transaction()?;
            let entry = tx
                .prepare_cached(
                    "SELECT target, object, ends, kind, source_role, destination_role
                 FROM rdo_references WHERE target = ?1 AND object = ?2",
                )?
                .query_row([query.object, *object], reference)
                .optional()?;
            match entry {
                Some((_, entry)) if entry.matches(query) => record(&tx, object),
                _ => Ok(None),
            }
        })
    }

    fn keep(&self, records: &[Record], terms: &Terms) -> StoreResult<Vec<bool>> {
        self.run(|conn| {
            let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let kept =
                records.iter().map(|record| keep(&tx, record, terms)).collect::<SqlResult<_>>()?;
            tx.commit()?;
            Ok(kept)
        })
    }

    fn provenance(&self, object: &Destination) -> StoreResult<Option<Provenance>> {
        self.run(|conn| Ok(replica(conn, object)?.map(|replica| replica.from)))
    }

    fn forget(&self, object: &Destination) -> StoreResult<bool> {
        self.run(|conn| {
            let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let removed = remove_replica(&tx, object)?;
            tx.commit()?;
            Ok(removed)
        })
    }
}
