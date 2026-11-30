//! The aspect each announced destination was announced under (`lxmf.delivery`,
//! `nomadnetwork.node`, ...), kept per destination like MeshChat's `announces.aspect`
//! so clients can tell peers, Nomad Network nodes and propagation nodes apart.
use super::{params, Connection, MessagesStore};
use std::collections::HashMap;

pub(super) fn initialize(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS announce_aspects (
            destination_hash TEXT PRIMARY KEY,
            aspect TEXT NOT NULL,
            updated_at INTEGER NOT NULL
        );",
    )
}

fn upsert(conn: &Connection, destination: &str, aspect: &str, at: i64) -> rusqlite::Result<()> {
    conn.execute(
        "INSERT INTO announce_aspects (destination_hash, aspect, updated_at)
         VALUES (?1, ?2, ?3)
         ON CONFLICT(destination_hash) DO UPDATE SET
            aspect = excluded.aspect, updated_at = excluded.updated_at
         WHERE excluded.updated_at >= announce_aspects.updated_at",
        params![destination.to_ascii_lowercase(), aspect, at],
    )?;
    Ok(())
}

impl MessagesStore {
    /// Saves the aspect `destination` last announced under; an older announce never replaces a newer one.
    pub fn remember_announce_aspect(
        &self,
        destination: &str,
        aspect: &str,
        at: i64,
    ) -> rusqlite::Result<()> {
        self.with_write_conn(|conn| upsert(conn, destination, aspect, at))
    }

    /// Several destinations' aspects in one transaction, each kept only if newer.
    pub fn remember_announce_aspects(
        &self,
        found: &[(String, String, i64)],
    ) -> rusqlite::Result<()> {
        self.with_write_conn(|conn| {
            let tx = conn.transaction()?;
            for (destination, aspect, at) in found {
                upsert(&tx, destination, aspect, *at)?;
            }
            tx.commit()
        })
    }

    /// (destination, public key hex, verifying key hex, updated at) for each announced identity
    /// whose destination has no recorded aspect.
    pub fn announce_identities_without_aspect(
        &self,
    ) -> rusqlite::Result<Vec<(String, String, String, i64)>> {
        self.with_read_conn(|conn| {
            let mut statement = conn.prepare(
                "SELECT i.peer, i.public_key_hex, i.verifying_key_hex, i.updated_at
                 FROM announce_identities i
                 LEFT JOIN announce_aspects a ON a.destination_hash = lower(i.peer)
                 WHERE a.destination_hash IS NULL",
            )?;
            let rows = statement
                .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)))?;
            rows.collect()
        })
    }

    /// Destination hash → the aspect it was announced under.
    pub fn announce_aspects(&self) -> rusqlite::Result<HashMap<String, String>> {
        self.with_read_conn(|conn| {
            let mut statement =
                conn.prepare("SELECT destination_hash, aspect FROM announce_aspects")?;
            let rows = statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
            rows.collect()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_the_latest_aspect_per_destination() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = MessagesStore::open(&dir.path().join("messages.db")).expect("open");
        store.remember_announce_aspect("AABB", "lxmf.delivery", 10).expect("first");
        store.remember_announce_aspect("ccdd", "nomadnetwork.node", 10).expect("other");
        store.remember_announce_aspect("aabb", "lxmf.propagation", 5).expect("older ignored");
        let aspects = store.announce_aspects().expect("aspects");
        assert_eq!(aspects["aabb"], "lxmf.delivery");
        assert_eq!(aspects["ccdd"], "nomadnetwork.node");
        store.remember_announce_aspect("aabb", "lxmf.propagation", 20).expect("newer");
        assert_eq!(store.announce_aspects().expect("aspects")["aabb"], "lxmf.propagation");
    }

    #[test]
    fn lists_identities_without_an_aspect_and_saves_a_batch() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = MessagesStore::open(&dir.path().join("messages.db")).expect("open");
        store.upsert_announce_identity("aabb", "11", "22", 7).expect("identity");
        store.upsert_announce_identity("ccdd", "33", "44", 8).expect("identity");
        store.remember_announce_aspect("ccdd", "lxmf.delivery", 8).expect("named");
        let pending = store.announce_identities_without_aspect().expect("pending");
        assert_eq!(pending, [("aabb".to_owned(), "11".to_owned(), "22".to_owned(), 7)]);
        store
            .remember_announce_aspects(&[("aabb".into(), "nomadnetwork.node".into(), 7)])
            .expect("batch");
        assert!(store.announce_identities_without_aspect().expect("pending").is_empty());
        assert_eq!(store.announce_aspects().expect("aspects")["aabb"], "nomadnetwork.node");
    }
}
