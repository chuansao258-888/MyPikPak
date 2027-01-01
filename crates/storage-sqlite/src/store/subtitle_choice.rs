use mypikpak_core::playback::ports::{RememberedSubtitleChoice, SubtitleChoiceStore};
use mypikpak_domain::{
    error::DomainError,
    playback::{EntryId, HistoryClearScope},
};
use rusqlite::{OptionalExtension, params};

use super::SqliteTransferStore;

impl SubtitleChoiceStore for SqliteTransferStore {
    fn get(
        &self,
        account: &str,
        entry_id: &EntryId,
    ) -> Result<Option<RememberedSubtitleChoice>, DomainError> {
        let (account, entry) = (account.to_owned(), entry_id.0.clone());
        self.call_read(move |conn| {
            conn.query_row(
                "SELECT kind, choice_key FROM playback_subtitle_choice WHERE account_scope=?1 AND entry_id=?2",
                params![account, entry],
                |row| Ok(RememberedSubtitleChoice { kind: row.get(0)?, key: row.get(1)? }),
            ).optional().map_err(|_| crate::transfers_storage_failed())
        }).map_err(|_| DomainError::StorageFailed)
    }

    fn set(
        &self,
        account: &str,
        entry_id: &EntryId,
        choice: &RememberedSubtitleChoice,
    ) -> Result<(), DomainError> {
        if account.trim().is_empty()
            || entry_id.0.trim().is_empty()
            || !["embedded", "cloud", "server", "off", "ai"].contains(&choice.kind.as_str())
            || ((choice.kind == "off" || choice.kind == "ai") && !choice.key.is_empty())
            || choice.key.len() > 512
        {
            return Err(DomainError::InvalidInput);
        }
        let (account, entry, kind, key) = (
            account.to_owned(),
            entry_id.0.clone(),
            choice.kind.clone(),
            choice.key.clone(),
        );
        self.call(move |conn| {
            conn.execute(
                "INSERT INTO playback_subtitle_choice(account_scope, entry_id, kind, choice_key, updated_at) VALUES (?1, ?2, ?3, ?4, ?5) ON CONFLICT(account_scope, entry_id) DO UPDATE SET kind=excluded.kind, choice_key=excluded.choice_key, updated_at=excluded.updated_at",
                params![account, entry, kind, key, super::now_ms() as i64],
            ).map_err(|_| crate::transfers_storage_failed())?;
            Ok(())
        }).map_err(|_| DomainError::StorageFailed)
    }

    fn clear(&self, account: &str, scope: &HistoryClearScope) -> Result<(), DomainError> {
        let account = account.to_owned();
        let scope = scope.clone();
        self.call(move |conn| {
            match scope {
                HistoryClearScope::Entry(entry) => conn.execute(
                    "DELETE FROM playback_subtitle_choice WHERE account_scope=?1 AND entry_id=?2",
                    params![account, entry.0],
                ),
                HistoryClearScope::All => conn.execute(
                    "DELETE FROM playback_subtitle_choice WHERE account_scope=?1",
                    params![account],
                ),
            }
            .map_err(|_| crate::transfers_storage_failed())?;
            Ok(())
        })
        .map_err(|_| DomainError::StorageFailed)
    }
}
