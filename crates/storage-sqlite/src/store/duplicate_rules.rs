use mypikpak_core::duplicates::{DuplicateRulesStore, decode_keep_rules, encode_keep_rules};
use mypikpak_domain::{duplicates::KeepRule, error::DomainError};
use rusqlite::{OptionalExtension, params};

use super::SqliteTransferStore;

impl SqliteTransferStore {
    fn read_duplicate_keep_rules(&self, account: &str) -> Result<Vec<KeepRule>, DomainError> {
        let account = account.to_owned();
        self.call_read(move |conn| {
            let stored = conn
                .query_row(
                    "SELECT rules_json FROM duplicate_keep_rules WHERE account_scope=?1",
                    params![account],
                    |row| {
                        Ok(match row.get_ref(0)? {
                            rusqlite::types::ValueRef::Text(bytes) => {
                                std::str::from_utf8(bytes).ok().map(str::to_owned)
                            }
                            _ => None,
                        })
                    },
                )
                .optional()
                .map_err(|_| crate::transfers_storage_failed())?;
            Ok(stored
                .flatten()
                .as_deref()
                .and_then(decode_keep_rules)
                .unwrap_or_else(mypikpak_domain::duplicates::default_keep_rules))
        })
        .map_err(|_| DomainError::StorageFailed)
    }

    fn write_duplicate_keep_rules(
        &self,
        account: &str,
        rules: &[KeepRule],
    ) -> Result<(), DomainError> {
        let account = account.to_owned();
        let rules = rules.to_vec();
        self.call(move |conn| {
            let json = encode_keep_rules(&rules).map_err(|_| crate::transfers_storage_failed())?;
            conn.execute(
                "INSERT INTO duplicate_keep_rules(account_scope,rules_json,updated_at)
                 VALUES (?1,?2,?3)
                 ON CONFLICT(account_scope) DO UPDATE SET
                   rules_json=excluded.rules_json,updated_at=excluded.updated_at",
                params![account, json, super::now_ms() as i64],
            )
            .map_err(|_| crate::transfers_storage_failed())?;
            Ok(())
        })
        .map_err(|_| DomainError::StorageFailed)
    }
}

impl DuplicateRulesStore for SqliteTransferStore {
    fn keep_rules(&self, account: &str) -> Result<Vec<KeepRule>, DomainError> {
        self.read_duplicate_keep_rules(account)
    }

    fn set_keep_rules(&self, account: &str, rules: &[KeepRule]) -> Result<(), DomainError> {
        self.write_duplicate_keep_rules(account, rules)
    }
}
