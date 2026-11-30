//! Peer profile icons from LXMF `FIELD_ICON_APPEARANCE` (0x04), kept per source like
//! MeshChat's `lxmf_user_icons` table so they outlive message pruning.
use super::{params, Connection, MessageRecord, MessagesStore};
use serde_json::Value as JsonValue;
use std::collections::HashMap;

const MAX_ICON_NAME_BYTES: usize = 128;

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct UserIcon {
    pub icon_name: String,
    pub foreground_colour: String,
    pub background_colour: String,
}

/// Parses field `4` as stored in message JSON: `[name, [r,g,b], [r,g,b]]`.
pub fn icon_from_fields(fields: &JsonValue) -> Option<UserIcon> {
    let parts = fields.get("4")?.as_array()?;
    let icon_name = parts.first()?.as_str().filter(|name| {
        !name.is_empty() && name.len() <= MAX_ICON_NAME_BYTES && !name.contains('\0')
    })?;
    Some(UserIcon {
        icon_name: icon_name.to_owned(),
        foreground_colour: colour(parts.get(1)?)?,
        background_colour: colour(parts.get(2)?)?,
    })
}

fn colour(value: &JsonValue) -> Option<String> {
    let bytes = value.as_array().filter(|bytes| bytes.len() == 3)?;
    let mut hex = String::from("#");
    for byte in bytes {
        hex.push_str(&format!("{:02x}", u8::try_from(byte.as_u64()?).ok()?));
    }
    Some(hex)
}

pub(super) fn initialize(conn: &Connection) -> rusqlite::Result<()> {
    let exists: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='lxmf_user_icons')",
        [],
        |row| row.get(0),
    )?;
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS lxmf_user_icons (
            destination_hash TEXT PRIMARY KEY,
            icon_name TEXT NOT NULL,
            foreground_colour TEXT NOT NULL,
            background_colour TEXT NOT NULL,
            updated_at INTEGER NOT NULL
        );",
    )?;
    if !exists {
        backfill(conn)?;
    }
    Ok(())
}

/// One-time import of icons already carried by stored inbound messages.
fn backfill(conn: &Connection) -> rusqlite::Result<()> {
    let mut statement = conn.prepare(
        "SELECT source, fields, timestamp FROM messages
         WHERE direction = 'in' AND json_valid(fields)
         AND json_type(fields, '$.\"4\"') = 'array'",
    )?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let fields: String = row.get(1)?;
        let Ok(fields) = serde_json::from_str::<JsonValue>(&fields) else { continue };
        if let Some(icon) = icon_from_fields(&fields) {
            upsert(conn, &row.get::<_, String>(0)?, &icon, row.get(2)?)?;
        }
    }
    Ok(())
}

fn upsert(conn: &Connection, source: &str, icon: &UserIcon, at: i64) -> rusqlite::Result<()> {
    // A late, older message (e.g. from a propagation node) must not replace a newer icon.
    conn.execute(
        "INSERT INTO lxmf_user_icons
            (destination_hash, icon_name, foreground_colour, background_colour, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5)
         ON CONFLICT(destination_hash) DO UPDATE SET
            icon_name = excluded.icon_name,
            foreground_colour = excluded.foreground_colour,
            background_colour = excluded.background_colour,
            updated_at = excluded.updated_at
         WHERE excluded.updated_at >= lxmf_user_icons.updated_at",
        params![
            source.to_ascii_lowercase(),
            icon.icon_name,
            icon.foreground_colour,
            icon.background_colour,
            at
        ],
    )?;
    Ok(())
}

impl MessagesStore {
    /// Saves the sender's icon when an inbound record carries field 4.
    pub fn remember_user_icon(&self, record: &MessageRecord) -> rusqlite::Result<()> {
        if record.direction != "in" {
            return Ok(());
        }
        let Some(icon) = record.fields.as_ref().and_then(icon_from_fields) else {
            return Ok(());
        };
        self.with_write_conn(|conn| upsert(conn, &record.source, &icon, record.timestamp))
    }

    pub fn lxmf_user_icons(&self) -> rusqlite::Result<HashMap<String, UserIcon>> {
        self.with_read_conn(|conn| {
            let mut statement = conn.prepare(
                "SELECT destination_hash, icon_name, foreground_colour, background_colour
                 FROM lxmf_user_icons",
            )?;
            let rows = statement.query_map([], |row| {
                Ok((
                    row.get(0)?,
                    UserIcon {
                        icon_name: row.get(1)?,
                        foreground_colour: row.get(2)?,
                        background_colour: row.get(3)?,
                    },
                ))
            })?;
            rows.collect()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn inbound(id: &str, source: &str, timestamp: i64, fields: JsonValue) -> MessageRecord {
        MessageRecord {
            id: id.into(),
            source: source.into(),
            destination: "local".into(),
            title: String::new(),
            content: "hi".into(),
            timestamp,
            direction: "in".into(),
            fields: Some(fields),
            receipt_status: None,
        }
    }

    #[test]
    fn parses_meshchat_icon_field() {
        let icon = icon_from_fields(&json!({"4":["account",[255,0,16],[0,0,0]]}));
        assert_eq!(
            icon,
            Some(UserIcon {
                icon_name: "account".into(),
                foreground_colour: "#ff0010".into(),
                background_colour: "#000000".into(),
            })
        );
    }

    #[test]
    fn rejects_malformed_icon_fields() {
        for fields in [
            json!({}),
            json!({"4":"account"}),
            json!({"4":["",[1,2,3],[1,2,3]]}),
            json!({"4":["account",[1,2],[1,2,3]]}),
            json!({"4":["account",[1,2,256],[1,2,3]]}),
            json!({"4":["account",[1,2,3]]}),
        ] {
            assert_eq!(icon_from_fields(&fields), None, "{fields}");
        }
    }

    #[test]
    fn stores_latest_inbound_icon_per_source_and_backfills_history() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("messages.db");
        {
            let store = MessagesStore::open(&path).expect("open");
            let old = json!({"4":["old",[1,1,1],[2,2,2]]});
            store.insert_message(&inbound("a", "AABB", 10, old)).expect("insert");
            store
                .with_write_conn(|conn| conn.execute("DROP TABLE lxmf_user_icons", []))
                .expect("drop");
        }
        let store = MessagesStore::open(&path).expect("reopen backfills");
        assert_eq!(store.lxmf_user_icons().expect("icons")["aabb"].icon_name, "old");

        let new = inbound("b", "aabb", 20, json!({"4":["new",[1,1,1],[2,2,2]]}));
        store.remember_user_icon(&new).expect("new icon");
        let late = inbound("c", "aabb", 15, json!({"4":["late",[1,1,1],[2,2,2]]}));
        store.remember_user_icon(&late).expect("late icon");
        let mut outbound = inbound("d", "aabb", 30, json!({"4":["ours",[1,1,1],[2,2,2]]}));
        outbound.direction = "out".into();
        store.remember_user_icon(&outbound).expect("outbound ignored");
        assert_eq!(store.lxmf_user_icons().expect("icons")["aabb"].icon_name, "new");
    }
}
