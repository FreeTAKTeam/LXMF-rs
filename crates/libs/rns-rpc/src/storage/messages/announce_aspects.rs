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

impl MessagesStore {
    /// Saves the aspect `destination` last announced under; an older announce never replaces a newer one.
    pub fn remember_announce_aspect(
        &self,
        destination: &str,
        aspect: &str,
        at: i64,
    ) -> rusqlite::Result<()> {
        self.with_write_conn(|conn| {
            conn.execute(
                "INSERT INTO announce_aspects (destination_hash, aspect, updated_at)
                 VALUES (?1, ?2, ?3)
                 ON CONFLICT(destination_hash) DO UPDATE SET
                    aspect = excluded.aspect, updated_at = excluded.updated_at
                 WHERE excluded.updated_at >= announce_aspects.updated_at",
                params![destination.to_ascii_lowercase(), aspect, at],
            )?;
            Ok(())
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
}
