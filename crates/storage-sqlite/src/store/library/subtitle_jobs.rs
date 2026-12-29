use super::{SqliteTransferStore, db};
use mypikpak_core::library::ports::{MainVideo, SubtitleJob, SubtitleJobState, SubtitleJobUpdate};
use mypikpak_domain::error::DomainError;
use rusqlite::{Connection, OptionalExtension, params, params_from_iter, types::Value};

/// SCRX R4: the largest video in the work folder, or one folder deep.
/// SCRX-CR-8: `parent_id` is the folder the subtitle lands in.
const MAIN_VIDEO_SQL: &str = "SELECT e.entry_id,e.display_name,e.content_hash,e.size_bytes,e.parent_id \
FROM search_index_generations g \
CROSS JOIN search_index_entries e INDEXED BY idx_search_entries_video \
WHERE g.account_scope=?1 AND g.state='active' AND e.account_scope=g.account_scope AND e.generation=g.generation \
AND e.entry_kind='file' AND e.category='video' \
AND e.parent_id IN (SELECT ?2 UNION ALL SELECT c.entry_id FROM search_index_entries c INDEXED BY idx_search_entries_folder \
  WHERE c.account_scope=g.account_scope AND c.generation=g.generation AND c.parent_id=?2 AND c.entry_kind='folder') \
ORDER BY COALESCE(e.size_bytes,0) DESC,e.entry_id LIMIT 1";

const ENQUEUE_SQL: &str = "INSERT INTO library_subtitle_jobs(account_scope,folder_id,state,source,lang,attempts,error_code,updated_at) \
VALUES(?1,?2,'pending',NULL,NULL,0,NULL,?3) \
ON CONFLICT(account_scope,folder_id) DO UPDATE SET state='pending',attempts=0,error_code=NULL,updated_at=excluded.updated_at";

const RESET_SQL: &str =
    "UPDATE library_subtitle_jobs SET state='pending' WHERE account_scope=?1 AND state='running'";

const NEXT_SQL: &str = "SELECT folder_id FROM library_subtitle_jobs WHERE account_scope=?1 AND state='pending' ORDER BY updated_at,folder_id LIMIT 1";
const CLAIM_SQL: &str =
    "UPDATE library_subtitle_jobs SET state='running' WHERE account_scope=?1 AND folder_id=?2";
const ROW_SQL: &str = "SELECT folder_id,state,source,lang,attempts,error_code FROM library_subtitle_jobs WHERE account_scope=?1 AND folder_id=?2";
// SCRX-CR-6: a NULL source/lang keeps the recorded value instead of wiping it.
const SET_SQL: &str = "UPDATE library_subtitle_jobs SET state=?3,source=COALESCE(?4,source),lang=COALESCE(?5,lang),attempts=?6,error_code=?7,updated_at=?8 WHERE account_scope=?1 AND folder_id=?2";
const FAIL_QUOTA_SQL: &str = "UPDATE library_subtitle_jobs SET state='failed',error_code=?3,attempts=CASE WHEN folder_id=?2 THEN attempts+1 ELSE attempts END,updated_at=?4 WHERE account_scope=?1 AND (folder_id=?2 OR state='pending') RETURNING folder_id,state,source,lang,attempts,error_code";

fn read_job(row: &rusqlite::Row<'_>) -> rusqlite::Result<SubtitleJob> {
    let state: String = row.get(1)?;
    Ok(SubtitleJob {
        folder_id: row.get(0)?,
        state: SubtitleJobState::parse(&state).ok_or(rusqlite::Error::InvalidQuery)?,
        source: row.get(2)?,
        lang: row.get(3)?,
        attempts: row.get::<_, i64>(4)?.max(0) as u32,
        error_code: row.get(5)?,
    })
}

pub(super) fn main_video(
    store: &SqliteTransferStore,
    account: &str,
    folder: &str,
) -> Result<Option<MainVideo>, DomainError> {
    let keys = [account.to_owned(), folder.to_owned()];
    store.call_search_read(move |conn| {
        conn.query_row(MAIN_VIDEO_SQL, keys, |row| {
            Ok(MainVideo {
                entry_id: row.get(0)?,
                name: row.get(1)?,
                content_hash: row.get(2)?,
                size: row
                    .get::<_, Option<i64>>(3)?
                    .and_then(|n| u64::try_from(n).ok()),
                parent_id: row.get(4)?,
            })
        })
        .optional()
        .map_err(db)
    })
}

pub(super) fn enqueue(
    store: &SqliteTransferStore,
    account: &str,
    folder: &str,
    now: i64,
) -> Result<(), DomainError> {
    let (a, f) = (account.to_owned(), folder.to_owned());
    store.call_search(move |conn| {
        conn.execute(ENQUEUE_SQL, params![a, f, now]).map_err(db)?;
        Ok(())
    })
}

pub(super) fn reset_running(store: &SqliteTransferStore, account: &str) -> Result<(), DomainError> {
    let a = account.to_owned();
    store.call_search(move |conn| {
        conn.execute(RESET_SQL, [a]).map_err(db)?;
        Ok(())
    })
}

pub(super) fn claim_next_pending(
    store: &SqliteTransferStore,
    account: &str,
) -> Result<Option<SubtitleJob>, DomainError> {
    let a = account.to_owned();
    store.call_search(move |conn| claim_next(conn, &a))
}

fn claim_next(conn: &Connection, account: &str) -> Result<Option<SubtitleJob>, DomainError> {
    let tx = conn.unchecked_transaction().map_err(db)?;
    let folder: Option<String> = tx
        .query_row(NEXT_SQL, [account], |row| row.get(0))
        .optional()
        .map_err(db)?;
    let Some(folder) = folder else {
        tx.commit().map_err(db)?;
        return Ok(None);
    };
    tx.execute(CLAIM_SQL, params![account, folder])
        .map_err(db)?;
    let job = tx
        .query_row(ROW_SQL, params![account, folder], read_job)
        .map_err(db)?;
    tx.commit().map_err(db)?;
    Ok(Some(job))
}

pub(super) fn set(
    store: &SqliteTransferStore,
    account: &str,
    folder: &str,
    update: &SubtitleJobUpdate<'_>,
    now: i64,
) -> Result<(), DomainError> {
    let (a, f) = (account.to_owned(), folder.to_owned());
    let state = update.state.as_str();
    let source = update.source.map(str::to_owned);
    let lang = update.lang.map(str::to_owned);
    let attempts = i64::from(update.attempts);
    let error = update.error_code.map(str::to_owned);
    store.call_search(move |conn| {
        conn.execute(
            SET_SQL,
            params![a, f, state, source, lang, attempts, error, now],
        )
        .map_err(db)?;
        Ok(())
    })
}

pub(super) fn fail_quota(
    store: &SqliteTransferStore,
    account: &str,
    folder: &str,
    error_code: &str,
    now: i64,
) -> Result<Vec<SubtitleJob>, DomainError> {
    let (a, f, code) = (account.to_owned(), folder.to_owned(), error_code.to_owned());
    store.call_search(move |conn| {
        let mut stmt = conn.prepare(FAIL_QUOTA_SQL).map_err(db)?;
        let rows = stmt
            .query_map(params![a, f, code, now], read_job)
            .map_err(db)?;
        rows.collect::<Result<Vec<_>, _>>().map_err(db)
    })
}

pub(super) fn jobs(
    store: &SqliteTransferStore,
    account: &str,
    folders: &[String],
) -> Result<Vec<SubtitleJob>, DomainError> {
    let account = account.to_owned();
    let folders = folders.to_vec();
    store.call_search_read(move |conn| {
        let mut result = vec![];
        for chunk in folders.chunks(500) {
            if chunk.is_empty() {
                continue;
            }
            let marks = vec!["?"; chunk.len()].join(",");
            let sql = format!(
                "SELECT folder_id,state,source,lang,attempts,error_code FROM library_subtitle_jobs WHERE account_scope=? AND folder_id IN ({marks})"
            );
            let mut values = vec![Value::Text(account.clone())];
            values.extend(chunk.iter().cloned().map(Value::Text));
            let mut stmt = conn.prepare(&sql).map_err(db)?;
            let rows = stmt
                .query_map(params_from_iter(values.iter()), read_job)
                .map_err(db)?;
            for row in rows {
                result.push(row.map_err(db)?);
            }
        }
        Ok(result)
    })
}

#[cfg(test)]
mod perf5_plan_tests {
    use super::MAIN_VIDEO_SQL;
    use crate::migrations;
    use rusqlite::Connection;

    #[test]
    fn perf5_main_video_plan_uses_video_and_folder_indexes_on_empty_db() {
        let mut conn = Connection::open_in_memory().unwrap();
        migrations::apply(&mut conn, migrations::MIGRATIONS).unwrap();
        let (account, folder) = ("a", "w");
        let args: Vec<&dyn rusqlite::ToSql> = vec![&account, &folder];
        let access = conn
            .prepare(&format!("EXPLAIN QUERY PLAN {MAIN_VIDEO_SQL}"))
            .unwrap()
            .query_map(args.as_slice(), |row| row.get::<_, String>(3))
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap()
            .join("\n");
        assert!(
            access.contains("USING INDEX idx_search_entries_video"),
            "{access}"
        );
        assert!(
            access.contains("USING INDEX idx_search_entries_folder"),
            "{access}"
        );
        assert!(!access.contains("SCAN search_index_entries"), "{access}");
    }
}
