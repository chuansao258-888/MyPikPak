use rusqlite::params;

use mypikpak_domain::error::DomainError;

use crate::store::SqliteTransferStore;

use super::rows::storage_error;

impl SqliteTransferStore {
    fn search_history_list(
        conn: &rusqlite::Connection,
        account: &str,
        limit: usize,
    ) -> Result<Vec<(String, i64)>, DomainError> {
        let limit = i64::try_from(limit).map_err(|_| storage_error())?;
        let mut statement = match conn.prepare(
            "SELECT keyword, last_used_at FROM search_history
             WHERE account_scope = ?1 ORDER BY last_used_at DESC, keyword ASC LIMIT ?2",
        ) {
            Ok(statement) => statement,
            Err(_) => return Err(storage_error()),
        };
        let rows = match statement.query_map(params![account, limit], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
        }) {
            Ok(rows) => rows,
            Err(_) => return Err(storage_error()),
        };
        rows.map(|row| row.map_err(|_| storage_error())).collect()
    }

    fn search_history_record(
        conn: &rusqlite::Connection,
        account: &str,
        folded_keyword: &str,
        keyword: &str,
        used_at_ms: i64,
    ) -> Result<(), DomainError> {
        // Dedupe on the folded keyword; the newest spelling and usage win.
        conn.execute(
            "INSERT INTO search_history(account_scope, folded_keyword, keyword, last_used_at)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(account_scope, folded_keyword)
             DO UPDATE SET keyword = excluded.keyword, last_used_at = excluded.last_used_at",
            params![account, folded_keyword, keyword, used_at_ms],
        )
        .map_err(|_| storage_error())?;
        Ok(())
    }

    fn search_history_remove(
        conn: &rusqlite::Connection,
        account: &str,
        folded_keyword: &str,
    ) -> Result<(), DomainError> {
        conn.execute(
            "DELETE FROM search_history WHERE account_scope = ?1 AND folded_keyword = ?2",
            params![account, folded_keyword],
        )
        .map_err(|_| storage_error())?;
        Ok(())
    }

    fn search_history_remove_if_used(
        conn: &rusqlite::Connection,
        account: &str,
        folded_keyword: &str,
        used_at_ms: i64,
    ) -> Result<(), DomainError> {
        conn.execute(
            "DELETE FROM search_history
             WHERE account_scope = ?1 AND folded_keyword = ?2 AND last_used_at = ?3",
            params![account, folded_keyword, used_at_ms],
        )
        .map_err(|_| storage_error())?;
        Ok(())
    }

    fn search_history_clear(conn: &rusqlite::Connection, account: &str) -> Result<(), DomainError> {
        conn.execute(
            "DELETE FROM search_history WHERE account_scope = ?1",
            params![account],
        )
        .map_err(|_| storage_error())?;
        Ok(())
    }
}

impl SqliteTransferStore {
    pub(super) fn store_history_list(
        &self,
        account: &str,
        limit: usize,
    ) -> Result<Vec<(String, i64)>, DomainError> {
        let account = account.to_owned();
        self.call_search_read(move |conn| Self::search_history_list(conn, &account, limit))
    }

    pub(super) fn store_history_record(
        &self,
        account: &str,
        folded_keyword: &str,
        keyword: &str,
        used_at_ms: i64,
    ) -> Result<(), DomainError> {
        let account = account.to_owned();
        let folded = folded_keyword.to_owned();
        let keyword = keyword.to_owned();
        self.call_search(move |conn| {
            Self::search_history_record(conn, &account, &folded, &keyword, used_at_ms)
        })
    }

    pub(super) fn store_history_remove(
        &self,
        account: &str,
        folded_keyword: &str,
    ) -> Result<(), DomainError> {
        let account = account.to_owned();
        let folded = folded_keyword.to_owned();
        self.call_search(move |conn| Self::search_history_remove(conn, &account, &folded))
    }

    pub(super) fn store_history_remove_if_used(
        &self,
        account: &str,
        folded_keyword: &str,
        used_at_ms: i64,
    ) -> Result<(), DomainError> {
        let account = account.to_owned();
        let folded = folded_keyword.to_owned();
        self.call_search(move |conn| {
            Self::search_history_remove_if_used(conn, &account, &folded, used_at_ms)
        })
    }

    pub(super) fn store_history_clear(&self, account: &str) -> Result<(), DomainError> {
        let account = account.to_owned();
        self.call_search(move |conn| Self::search_history_clear(conn, &account))
    }
}
