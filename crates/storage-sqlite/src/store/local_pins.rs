use mypikpak_core::drive::LocalPinStore;
use mypikpak_domain::{
    drive::{EntryKind, LocalPin},
    error::DomainError,
};
use rusqlite::params;

use super::{SqliteTransferStore, category_from, category_str};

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
}
