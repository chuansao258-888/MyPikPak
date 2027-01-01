//! Persistence for subtitle translation runs.
use super::SqliteTransferStore;
use mypikpak_core::playback::subtitle_ai::{
    LanguageCode, RunKey, RunState, StoredRun, lines_from_json, lines_to_json, pieces_from_json,
    pieces_to_json, ports::RunStore,
};
use mypikpak_domain::{error::DomainError, playback::EntryId};
use rusqlite::{Row, params};

const LOAD: &str = "SELECT account_scope,entry_id,target_lang,source_lang,audio_track,video_name,parent_id,done_ranges,lines,state,request_id,uploaded_entry_id,updated_at,asked_source_lang,duration_ms,uploaded_name FROM subtitle_ai_runs WHERE account_scope=?1 AND entry_id=?2 AND target_lang=?3";
const LOAD_ENTRY: &str = "SELECT account_scope,entry_id,target_lang,source_lang,audio_track,video_name,parent_id,done_ranges,lines,state,request_id,uploaded_entry_id,updated_at,asked_source_lang,duration_ms,uploaded_name FROM subtitle_ai_runs WHERE account_scope=?1 AND entry_id=?2";
const OPEN: &str = "SELECT account_scope,entry_id,target_lang,source_lang,audio_track,video_name,parent_id,done_ranges,lines,state,request_id,uploaded_entry_id,updated_at,asked_source_lang,duration_ms,uploaded_name FROM subtitle_ai_runs WHERE account_scope=?1 AND state IN ('uploading','upload_failed')";
const SAVE: &str = "INSERT INTO subtitle_ai_runs(account_scope,entry_id,target_lang,source_lang,audio_track,video_name,parent_id,done_ranges,lines,state,request_id,uploaded_entry_id,updated_at,asked_source_lang,duration_ms,uploaded_name) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16) ON CONFLICT(account_scope,entry_id,target_lang) DO UPDATE SET source_lang=excluded.source_lang,audio_track=excluded.audio_track,video_name=excluded.video_name,parent_id=excluded.parent_id,done_ranges=excluded.done_ranges,lines=excluded.lines,state=excluded.state,request_id=excluded.request_id,uploaded_entry_id=excluded.uploaded_entry_id,updated_at=excluded.updated_at,asked_source_lang=excluded.asked_source_lang,duration_ms=excluded.duration_ms,uploaded_name=excluded.uploaded_name";

fn storage_error<E>(_: E) -> DomainError {
    DomainError::StorageFailed
}
/// The reason of a failure lives in memory only, while the app runs.
fn state_name(state: RunState) -> &'static str {
    match state {
        RunState::Waiting => "waiting",
        RunState::Listening => "listening",
        RunState::Translating => "translating",
        RunState::Stopped => "stopped",
        RunState::Uploading => "uploading",
        RunState::UploadFailed => "upload_failed",
        RunState::Done => "done",
        RunState::Failed(_) => "failed",
    }
}
fn parse_state(name: &str) -> Option<RunState> {
    Some(match name {
        "waiting" => RunState::Waiting,
        "listening" => RunState::Listening,
        "translating" => RunState::Translating,
        // SAI-R6: a failed run goes on from its lines, as a stopped one does.
        "stopped" | "failed" => RunState::Stopped,
        "uploading" => RunState::Uploading,
        "upload_failed" => RunState::UploadFailed,
        "done" => RunState::Done,
        _ => return None,
    })
}
// reuse-ignore: reads the columns of `subtitle_ai_runs`, which no other table has
fn read_run(row: &Row<'_>) -> rusqlite::Result<StoredRun> {
    let invalid = || rusqlite::Error::InvalidQuery;
    let target: String = row.get(2)?;
    let language = |index: usize| -> rusqlite::Result<Option<LanguageCode>> {
        row.get::<_, Option<String>>(index)?
            .as_deref()
            .map(LanguageCode::parse)
            .transpose()
            .map_err(|_| invalid())
    };
    let pieces: String = row.get(7)?;
    let lines: String = row.get(8)?;
    let state: String = row.get(9)?;
    Ok(StoredRun {
        key: RunKey {
            account: row.get(0)?,
            entry: EntryId(row.get(1)?),
            target: LanguageCode::parse(&target).map_err(|_| invalid())?,
        },
        asked_source: language(13)?,
        source: language(3)?,
        duration_ms: u64::try_from(row.get::<_, i64>(14)?).map_err(|_| invalid())?,
        audio_track: row.get(4)?,
        video_name: row.get(5)?,
        parent: row.get::<_, Option<String>>(6)?.map(EntryId),
        done_pieces: pieces_from_json(&pieces).ok_or_else(invalid)?,
        lines: lines_from_json(&lines).ok_or_else(invalid)?,
        state: parse_state(&state).ok_or_else(invalid)?,
        request_id: row.get(10)?,
        uploaded: row.get::<_, Option<String>>(11)?.map(EntryId),
        updated_at_ms: row.get(12)?,
        uploaded_name: row.get(15)?,
    })
}
impl RunStore for SqliteTransferStore {
    fn load_run(&self, key: &RunKey) -> Result<Option<StoredRun>, DomainError> {
        let key = key.clone();
        self.call_search_read(move |conn| {
            let mut stmt = conn.prepare(LOAD).map_err(storage_error)?;
            let mut rows = stmt
                .query(params![key.account, key.entry.0, key.target.as_str()])
                .map_err(storage_error)?;
            Ok(rows
                .next()
                .map_err(storage_error)?
                .and_then(|row| read_run(row).ok()))
        })
    }
    fn load_runs_of_entry(
        &self,
        account: &str,
        entry: &EntryId,
    ) -> Result<Vec<StoredRun>, DomainError> {
        let account = account.to_owned();
        let entry = entry.0.clone();
        self.call_search_read(move |conn| {
            let mut stmt = conn.prepare(LOAD_ENTRY).map_err(storage_error)?;
            let mut rows = stmt.query(params![account, entry]).map_err(storage_error)?;
            let mut result = Vec::new();
            while let Some(row) = rows.next().map_err(storage_error)? {
                if let Ok(run) = read_run(row) {
                    result.push(run);
                }
            }
            Ok(result)
        })
    }
    fn save_run(&self, run: &StoredRun) -> Result<(), DomainError> {
        self.write_subtitle_run(run)
    }
    fn delete_runs_before(&self, updated_at_ms: i64) -> Result<(), DomainError> {
        self.write_delete_subtitle_runs_before(updated_at_ms)
    }
    fn list_open_uploads(&self, account: &str) -> Result<Vec<StoredRun>, DomainError> {
        let account = account.to_owned();
        self.call_search_read(move |conn| {
            let mut stmt = conn.prepare(OPEN).map_err(storage_error)?;
            let mut rows = stmt.query([account]).map_err(storage_error)?;
            let mut result = Vec::new();
            while let Some(row) = rows.next().map_err(storage_error)? {
                if let Ok(run) = read_run(row) {
                    result.push(run);
                }
            }
            Ok(result)
        })
    }
}
impl SqliteTransferStore {
    // reuse-ignore: writes the columns of `subtitle_ai_runs`, which no other table has
    fn write_subtitle_run(&self, run: &StoredRun) -> Result<(), DomainError> {
        let run = run.clone();
        let duration = i64::try_from(run.duration_ms).map_err(storage_error)?;
        let pieces = pieces_to_json(&run.done_pieces)?;
        let lines = lines_to_json(&run.lines)?;
        self.call_search(move |conn| {
            conn.execute(
                SAVE,
                params![
                    run.key.account,
                    run.key.entry.0,
                    run.key.target.as_str(),
                    run.source.as_ref().map(LanguageCode::as_str),
                    run.audio_track,
                    run.video_name,
                    run.parent.map(|p| p.0),
                    pieces,
                    lines,
                    state_name(run.state),
                    run.request_id,
                    run.uploaded.map(|p| p.0),
                    run.updated_at_ms,
                    run.asked_source.as_ref().map(LanguageCode::as_str),
                    duration,
                    run.uploaded_name
                ],
            )
            .map_err(storage_error)?;
            Ok(())
        })
    }
    fn write_delete_subtitle_runs_before(&self, before: i64) -> Result<(), DomainError> {
        self.call_search(move |conn| {
            conn.execute(
                "DELETE FROM subtitle_ai_runs WHERE updated_at < ?1",
                [before],
            )
            .map_err(storage_error)?;
            Ok(())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sai_store_query_plan() {
        let mut conn = rusqlite::Connection::open_in_memory().unwrap();
        crate::migrations::apply(&mut conn, crate::migrations::MIGRATIONS).unwrap();
        for (sql, args, index) in [
            (
                LOAD,
                vec!["account", "entry", "zh"],
                "sqlite_autoindex_subtitle_ai_runs_1",
            ),
            (
                LOAD_ENTRY,
                vec!["account", "entry"],
                "sqlite_autoindex_subtitle_ai_runs_1",
            ),
            (OPEN, vec!["account"], "idx_subtitle_ai_open_uploads"),
        ] {
            let mut stmt = conn.prepare(&format!("EXPLAIN QUERY PLAN {sql}")).unwrap();
            let plan: Vec<String> = stmt
                .query_map(rusqlite::params_from_iter(args), |r| r.get(3))
                .unwrap()
                .map(Result::unwrap)
                .collect();
            assert!(
                plan.iter()
                    .any(|line| line.contains("SEARCH") && line.contains(index)),
                "{plan:?}"
            );
        }
    }
}
