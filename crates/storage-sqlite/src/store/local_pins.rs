use mypikpak_core::drive::{DEFAULT_LOCAL_PIN_NAMES, DefaultPins, LocalPinStore};
use mypikpak_core::transfers::ports::StorageError;
use mypikpak_domain::{
    drive::{EntryKind, LocalPin},
    error::DomainError,
};
use rusqlite::{Connection, OptionalExtension, params};
use std::collections::HashSet;

use super::{SqliteTransferStore, category_from, category_str};
use crate::transfers_storage_failed as storage_failed;

const DEFAULT_PIN_FOLDER_SQL: &str = "SELECT e.entry_id
    FROM search_index_generations g
    CROSS JOIN search_index_entries e INDEXED BY idx_search_entries_folder
    WHERE g.account_scope = ?1
      AND g.state = 'active'
      AND e.account_scope = g.account_scope
      AND e.generation = g.generation
      AND e.parent_id IS NULL
      AND e.entry_kind = 'folder'
      AND e.display_name = ?2
    ORDER BY e.entry_id
    LIMIT 1";

fn default_pin_hits(
    conn: &Connection,
    account: &str,
) -> Result<(Vec<(String, String)>, usize), StorageError> {
    let mut marked_statement = conn
        .prepare(
            "SELECT name FROM local_pin_defaults
             WHERE account_scope = ?1 AND name IN (?2, ?3)",
        )
        .map_err(|_| storage_failed())?;
    let marked = marked_statement
        .query_map(
            params![
                account,
                DEFAULT_LOCAL_PIN_NAMES[0],
                DEFAULT_LOCAL_PIN_NAMES[1]
            ],
            |row| row.get::<_, String>(0),
        )
        .map_err(|_| storage_failed())?
        .collect::<Result<HashSet<_>, _>>()
        .map_err(|_| storage_failed())?;

    let mut hits = Vec::new();
    for name in DEFAULT_LOCAL_PIN_NAMES {
        if marked.contains(name) {
            continue;
        }
        let entry_id = conn
            .query_row(DEFAULT_PIN_FOLDER_SQL, params![account, name], |row| {
                row.get::<_, String>(0)
            })
            .optional()
            .map_err(|_| storage_failed())?;
        if let Some(entry_id) = entry_id {
            hits.push((name.to_owned(), entry_id));
        }
    }
    Ok((hits, marked.len()))
}

fn insert_default_pins(
    conn: &mut Connection,
    account: &str,
    hits: &[(String, String)],
) -> Result<bool, StorageError> {
    let tx = conn.transaction().map_err(|_| storage_failed())?;
    let mut missing = Vec::new();
    for (name, entry_id) in hits {
        let marked = tx
            .execute(
                "INSERT OR IGNORE INTO local_pin_defaults (account_scope, name) VALUES (?1, ?2)",
                params![account, name],
            )
            .map_err(|_| storage_failed())?;
        if marked == 0 {
            continue;
        }
        let already_pinned: bool = tx
            .query_row(
                "SELECT EXISTS(
                    SELECT 1 FROM local_pins WHERE account_scope = ?1 AND entry_id = ?2
                 )",
                params![account, entry_id],
                |row| row.get(0),
            )
            .map_err(|_| storage_failed())?;
        if !already_pinned {
            missing.push((name.as_str(), entry_id.as_str()));
        }
    }

    if missing.is_empty() {
        tx.commit().map_err(|_| storage_failed())?;
        return Ok(false);
    }

    let minimum: Option<i64> = tx
        .query_row(
            "SELECT MIN(pinned_at) FROM local_pins WHERE account_scope = ?1",
            [account],
            |row| row.get(0),
        )
        .map_err(|_| storage_failed())?;
    let anchor = minimum.unwrap_or_else(|| crate::store::now_ms() as i64);
    let mut changed = false;
    for (index, (name, entry_id)) in missing.into_iter().enumerate() {
        let pinned_at = anchor.saturating_sub(index as i64 + 1);
        let inserted = tx
            .execute(
                "INSERT OR IGNORE INTO local_pins
                    (account_scope, entry_id, parent_id, name, entry_kind, category, pinned_at)
                 VALUES (?1, ?2, NULL, ?3, 'folder', 'folder', ?4)",
                params![account, entry_id, name, pinned_at],
            )
            .map_err(|_| storage_failed())?;
        changed |= inserted == 1;
    }
    tx.commit().map_err(|_| storage_failed())?;
    Ok(changed)
}

impl LocalPinStore for SqliteTransferStore {
    fn list(&self, account: &str) -> Result<Vec<LocalPin>, DomainError> {
        let account = account.to_owned();
        self.call_read(move |conn| {
            let mut stmt = conn.prepare("SELECT entry_id, parent_id, name, entry_kind, category, pinned_at FROM local_pins WHERE account_scope = ?1 ORDER BY pinned_at DESC")
                .map_err(|_| crate::transfers_storage_failed())?;
            let rows = stmt.query_map([account], |row| {
                let kind: String = row.get(3)?;
                let entry_kind = match kind.as_str() {
                    "folder" => EntryKind::Folder,
                    "file" => EntryKind::File,
                    _ => return Err(rusqlite::Error::InvalidColumnType(3, "entry_kind".into(), rusqlite::types::Type::Text)),
                };
                Ok(LocalPin { entry_id: row.get(0)?, parent_id: row.get(1)?, name: row.get(2)?, entry_kind, category: category_from(&row.get::<_, String>(4)?)?, pinned_at: row.get(5)? })
            }).map_err(|_| crate::transfers_storage_failed())?;
            rows.collect::<Result<Vec<_>, _>>().map_err(|_| crate::transfers_storage_failed())
        }).map_err(|_| DomainError::StorageFailed)
    }

    fn pin(&self, account: &str, pin: &LocalPin) -> Result<(), DomainError> {
        if account.trim().is_empty() || pin.entry_id.trim().is_empty() || pin.name.trim().is_empty()
        {
            return Err(DomainError::InvalidInput);
        }
        let account = account.to_owned();
        let pin = pin.clone();
        self.call(move |conn| {
            let kind = match pin.entry_kind { EntryKind::Folder => "folder", EntryKind::File => "file" };
            conn.execute("INSERT INTO local_pins (account_scope, entry_id, parent_id, name, entry_kind, category, pinned_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7) ON CONFLICT(account_scope, entry_id) DO UPDATE SET parent_id=excluded.parent_id, name=excluded.name, entry_kind=excluded.entry_kind, category=excluded.category, pinned_at=excluded.pinned_at", params![account, pin.entry_id, pin.parent_id, pin.name, kind, category_str(pin.category), pin.pinned_at]).map_err(|_| crate::transfers_storage_failed())?;
            Ok(())
        }).map_err(|_| DomainError::StorageFailed)
    }

    fn unpin(&self, account: &str, entry_id: &str) -> Result<(), DomainError> {
        let account = account.to_owned();
        let entry_id = entry_id.to_owned();
        self.call(move |conn| {
            conn.execute(
                "DELETE FROM local_pins WHERE account_scope = ?1 AND entry_id = ?2",
                params![account, entry_id],
            )
            .map_err(|_| crate::transfers_storage_failed())?;
            Ok(())
        })
        .map_err(|_| DomainError::StorageFailed)
    }

    fn rename(&self, account: &str, entry_id: &str, name: &str) -> Result<(), DomainError> {
        let (account, entry_id, name) = (account.to_owned(), entry_id.to_owned(), name.to_owned());
        self.call(move |conn| {
            conn.execute(
                "UPDATE local_pins SET name = ?3 WHERE account_scope = ?1 AND entry_id = ?2",
                params![account, entry_id, name],
            )
            .map_err(|_| crate::transfers_storage_failed())?;
            Ok(())
        })
        .map_err(|_| DomainError::StorageFailed)
    }

    fn move_to(
        &self,
        account: &str,
        entry_id: &str,
        parent_id: Option<&str>,
    ) -> Result<(), DomainError> {
        let (account, entry_id, parent_id) = (
            account.to_owned(),
            entry_id.to_owned(),
            parent_id.map(str::to_owned),
        );
        self.call(move |conn| {
            conn.execute(
                "UPDATE local_pins SET parent_id = ?3 WHERE account_scope = ?1 AND entry_id = ?2",
                params![account, entry_id, parent_id],
            )
            .map_err(|_| crate::transfers_storage_failed())?;
            Ok(())
        })
        .map_err(|_| DomainError::StorageFailed)
    }
    fn apply_defaults(&self, account: &str) -> Result<DefaultPins, DomainError> {
        if account.trim().is_empty() {
            return Err(DomainError::InvalidInput);
        }
        let read_account = account.to_owned();
        let (hits, marked) = self
            .call_read(move |conn| default_pin_hits(conn, &read_account))
            .map_err(|_| DomainError::StorageFailed)?;
        if hits.is_empty() {
            return Ok(DefaultPins {
                changed: false,
                pending: marked < DEFAULT_LOCAL_PIN_NAMES.len(),
            });
        }
        let write_account = account.to_owned();
        let changed = self
            .call(move |conn| insert_default_pins(conn, &write_account, &hits))
            .map_err(|_| DomainError::StorageFailed)?;
        let read_account = account.to_owned();
        let (_, marked) = self
            .call_read(move |conn| default_pin_hits(conn, &read_account))
            .map_err(|_| DomainError::StorageFailed)?;
        Ok(DefaultPins {
            changed,
            pending: marked < DEFAULT_LOCAL_PIN_NAMES.len(),
        })
    }
}
