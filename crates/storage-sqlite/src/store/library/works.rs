use super::discover::{self, SyncPlan};
use super::metadata;
use crate::store::SqliteTransferStore;
use mypikpak_core::library::{WorkCode, WorkVideo, WorksPage, folder_code, work_code};
use mypikpak_domain::{
    error::DomainError,
    library::{FacetFilter, LibraryWork, WorkSort, WorkState},
};
use rusqlite::{
    Connection, OptionalExtension, Transaction, params, params_from_iter, types::Value,
};

/// One write of the LIB-B02 sync pass; applied inside ≤ 500-row transactions.
#[derive(Clone)]
enum SyncWrite {
    Insert(LibraryWork),
    Update(LibraryWork),
    HideOutside {
        folder_id: String,
        last_parent_id: Option<String>,
    },
    HideMissing {
        folder_id: String,
    },
    RefreshParent {
        folder_id: String,
        last_parent_id: Option<String>,
    },
}

const INSERT_WORK_SQL: &str = "INSERT INTO library_works(account_scope,folder_id,root_id,state,visible,code,manual_code,last_parent_id,discovered_at,updated_at,code_kind) VALUES(?1,?2,?3,?4,1,?5,NULL,?6,?7,?7,?8) ON CONFLICT(account_scope,folder_id) DO NOTHING";
/// A NULL `?5` clears the stored number, except on a work with a manual number,
/// NFO or scraped data (it may have got them after the sync read its snapshot).
const UPDATE_WORK_SQL: &str = "UPDATE library_works SET root_id=?3,visible=1,state=CASE WHEN ?5 IS NULL AND state NOT IN ('missing','outside') AND (coalesce(manual_code,'')<>'' OR nfo_entry_id IS NOT NULL OR scraped_at IS NOT NULL OR source IS NOT NULL) THEN state ELSE ?4 END,code=CASE WHEN ?5 IS NULL AND coalesce(manual_code,'')='' AND nfo_entry_id IS NULL AND scraped_at IS NULL AND source IS NULL THEN NULL ELSE COALESCE(code,?5) END,last_parent_id=?6,updated_at=?7,code_kind=CASE WHEN ?5 IS NULL AND (coalesce(manual_code,'')<>'' OR nfo_entry_id IS NOT NULL OR scraped_at IS NOT NULL OR source IS NOT NULL) THEN code_kind ELSE ?8 END WHERE account_scope=?1 AND folder_id=?2";
/// `?7`: the folder has several numbers, so no number stays without NFO or scraped data.
const SET_MANUAL_CODE_SQL: &str = "UPDATE library_works SET manual_code=?3,code=CASE WHEN ?7 AND nfo_entry_id IS NULL AND scraped_at IS NULL AND source IS NULL THEN NULL ELSE ?4 END,code_kind=CASE WHEN ?7 AND nfo_entry_id IS NULL AND scraped_at IS NULL AND source IS NULL THEN NULL ELSE ?5 END,state=CASE WHEN ?7 AND nfo_entry_id IS NULL AND scraped_at IS NULL AND source IS NULL THEN 'no_code' ELSE state END,updated_at=?6 WHERE account_scope=?1 AND folder_id=?2";
const DISCOVERED_FOLDER_SQL: &str = "SELECT e.display_name,g.generation FROM search_index_entries e JOIN search_index_generations g ON g.account_scope=e.account_scope AND g.generation=e.generation WHERE e.account_scope=?1 AND g.state='active' AND e.entry_id=?2 AND e.entry_kind='folder'";
const DISCOVERED_SOURCE_SQL: &str = "SELECT v.display_name,v.size_bytes,v.entry_id FROM search_index_entries v INDEXED BY idx_search_entries_video WHERE v.account_scope=?1 AND v.generation=?2 AND v.parent_id=?3 AND v.entry_kind='file' AND v.category='video' ORDER BY COALESCE(v.size_bytes,0) DESC,v.entry_id";
const HIDE_OUTSIDE_SQL: &str = "UPDATE library_works SET state='outside',visible=0,last_parent_id=COALESCE(?3,last_parent_id),updated_at=?4 WHERE account_scope=?1 AND folder_id=?2 AND (state<>'outside' OR visible<>0)";
const HIDE_MISSING_SQL: &str = "UPDATE library_works SET state='missing',visible=0,updated_at=?3 WHERE account_scope=?1 AND folder_id=?2 AND (state<>'missing' OR visible<>0)";
const REFRESH_PARENT_SQL: &str = "UPDATE library_works SET last_parent_id=?3,updated_at=?4 WHERE account_scope=?1 AND folder_id=?2";

const EXISTING_WORKS_COLUMNS: &str = "folder_id,root_id,state,visible,code,manual_code,title,release_date,discovered_at,last_parent_id,(nfo_entry_id IS NOT NULL),(scraped_at IS NOT NULL OR source IS NOT NULL),code_kind FROM library_works WHERE account_scope=?";

/// LIB2-5: a subtitle is a file ending .srt/.ass/.ssa/.vtt (case-insensitive)
/// in the work folder. Works are folders holding their direct videos
/// (LIB-B02 discovery), so `parent_id = w.folder_id` is both the work folder
/// and the folder holding those videos. `__GEN__` is the active generation.
const SUBTITLE_EXISTS_SQL: &str = "EXISTS(SELECT 1 FROM search_index_entries s INDEXED BY idx_search_entries_sidecar WHERE s.account_scope=w.account_scope AND s.generation=__GEN__ AND s.parent_id=w.folder_id AND s.entry_kind='file' AND substr(lower(s.display_name),-4) IN ('.srt','.ass','.ssa','.vtt','.nfo') AND substr(lower(s.display_name),-4)<>'.nfo')";
const SUBTITLE_COUNT_SQL: &str = "(SELECT count(*) FROM search_index_entries s INDEXED BY idx_search_entries_sidecar WHERE s.account_scope=w.account_scope AND s.generation=__GEN__ AND s.parent_id=w.folder_id AND s.entry_kind='file' AND substr(lower(s.display_name),-4) IN ('.srt','.ass','.ssa','.vtt','.nfo') AND substr(lower(s.display_name),-4)<>'.nfo')";

fn fill_generation(sql: &str, generation: i64) -> String {
    sql.replace("__GEN__", &generation.to_string())
}

pub(super) fn parse_state(value: &str) -> Result<WorkState, DomainError> {
    Ok(match value {
        "unscraped" => WorkState::Unscraped,
        "no_code" => WorkState::NoCode,
        "scraped" => WorkState::Scraped,
        "nfo" => WorkState::Nfo,
        "nfo_invalid" => WorkState::NfoInvalid,
        "failed" => WorkState::Failed,
        "missing" => WorkState::Missing,
        "outside" => WorkState::Outside,
        _ => return Err(DomainError::StorageFailed),
    })
}

fn encode_state(state: WorkState) -> &'static str {
    match state {
        WorkState::Unscraped => "unscraped",
        WorkState::NoCode => "no_code",
        WorkState::Scraped => "scraped",
        WorkState::Nfo => "nfo",
        WorkState::NfoInvalid => "nfo_invalid",
        WorkState::Failed => "failed",
        WorkState::Missing => "missing",
        WorkState::Outside => "outside",
    }
}

fn read_existing_works(
    conn: &Connection,
    account: &str,
    ids: Option<&[String]>,
) -> Result<Vec<LibraryWork>, DomainError> {
    let mut works = Vec::new();
    match ids {
        None => works.extend(query_existing_works(conn, account, None)?),
        Some(ids) => {
            for chunk in ids.chunks(500) {
                works.extend(query_existing_works(conn, account, Some(chunk))?);
            }
        }
    }
    Ok(works)
}

fn query_existing_works(
    conn: &Connection,
    account: &str,
    ids: Option<&[String]>,
) -> Result<Vec<LibraryWork>, DomainError> {
    let scope = match ids {
        None => "1=1".to_owned(),
        Some(chunk) => format!("folder_id IN ({})", vec!["?"; chunk.len()].join(",")),
    };
    let sql = format!("SELECT {EXISTING_WORKS_COLUMNS} AND {scope}");
    let mut values = vec![Value::Text(account.to_owned())];
    if let Some(chunk) = ids {
        values.extend(chunk.iter().cloned().map(Value::Text));
    }
    let mut stmt = conn.prepare(&sql).map_err(|_| DomainError::StorageFailed)?;
    let rows = stmt
        .query_map(params_from_iter(values.iter()), |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, bool>(3)?,
                row.get::<_, Option<String>>(4)?,
                row.get::<_, Option<String>>(5)?,
                row.get::<_, Option<String>>(6)?,
                row.get::<_, Option<String>>(7)?,
                row.get::<_, i64>(8)?,
                row.get::<_, Option<String>>(9)?,
                row.get::<_, bool>(10)?,
                row.get::<_, bool>(11)?,
                row.get::<_, Option<String>>(12)?,
            ))
        })
        .map_err(|_| DomainError::StorageFailed)?;
    rows.collect::<Result<Vec<_>, _>>()
        .map_err(|_| DomainError::StorageFailed)?
        .into_iter()
        .map(
            |(
                folder_id,
                root_id,
                state,
                visible,
                code,
                manual_code,
                title,
                release_date,
                discovered_at_ms,
                last_parent_id,
                has_nfo,
                has_scraped_metadata,
                code_kind,
            )| {
                Ok(LibraryWork {
                    folder_id,
                    root_id,
                    state: parse_state(&state)?,
                    visible,
                    code,
                    code_kind,
                    manual_code,
                    title,
                    folder_name: None,
                    release_date,
                    discovered_at_ms,
                    last_parent_id,
                    has_nfo,
                    has_scraped_metadata,
                    has_subtitle: false,
                    subtitle_count: 0,
                })
            },
        )
        .collect()
}

/// Full-table read for a full sync and the scoped read for a patch sync (L10).
pub(super) fn read_existing(
    conn: &Connection,
    account: &str,
    ids: Option<&[String]>,
) -> Result<Vec<LibraryWork>, DomainError> {
    read_existing_works(conn, account, ids)
}

fn state_clause(filter: &FacetFilter, values: &mut Vec<Value>) -> String {
    let Some(state) = filter.state else {
        return String::new();
    };
    if state == WorkState::Unscraped {
        return " AND w.state IN ('unscraped','no_code')".to_string();
    }
    values.push(Value::Text(encode_state(state).to_string()));
    " AND w.state=?".to_string()
}

fn add_dimension(sql: &mut String, values: &mut Vec<Value>, kind: &str, ids: &[i64]) {
    for id in ids {
        sql.push_str(" AND EXISTS(SELECT 1 FROM library_work_entities we INDEXED BY idx_library_we_entity WHERE we.account_scope=w.account_scope AND we.folder_id=w.folder_id AND we.kind='");
        sql.push_str(kind);
        sql.push_str("' AND we.entity_id=?)");
        values.push(Value::Integer(*id));
    }
}

pub(super) fn filtered_where(
    account: &str,
    filter: &FacetFilter,
    generation: i64,
    omit_kind: Option<&str>,
) -> (String, Vec<Value>) {
    let mut sql = "w.account_scope=? AND w.visible=1".to_string();
    let mut values = vec![Value::Text(account.to_owned())];
    sql.push_str(&state_clause(filter, &mut values));
    if let Some(query) = &filter.query {
        super::work_query::append(&mut sql, &mut values, account, generation, query);
    }
    if let Some(want) = filter.subtitle {
        sql.push_str(if want { " AND " } else { " AND NOT " });
        sql.push_str(&fill_generation(SUBTITLE_EXISTS_SQL, generation));
    }
    if omit_kind != Some("actor") {
        add_dimension(&mut sql, &mut values, "actor", &filter.actor_ids);
    }
    if omit_kind != Some("series")
        && let Some(id) = filter.series_id
    {
        add_dimension(&mut sql, &mut values, "series", &[id]);
    }
    if omit_kind != Some("studio")
        && let Some(id) = filter.studio_id
    {
        add_dimension(&mut sql, &mut values, "studio", &[id]);
    }
    if omit_kind != Some("tag") {
        add_dimension(&mut sql, &mut values, "tag", &filter.tag_ids);
    }
    if omit_kind != Some("director") {
        add_dimension(&mut sql, &mut values, "director", &filter.director_ids);
    }
    if omit_kind != Some("label")
        && let Some(id) = filter.label_id
    {
        add_dimension(&mut sql, &mut values, "label", &[id]);
    }
    (sql, values)
}

fn sort_key(sort: WorkSort) -> (&'static str, &'static str, bool) {
    match sort {
        WorkSort::Added => (
            "w.discovered_at DESC,w.folder_id ASC",
            "CAST(w.discovered_at AS TEXT)",
            true,
        ),
        WorkSort::ReleaseDate => (
            "COALESCE(w.release_date,'') DESC,w.folder_id ASC",
            "COALESCE(w.release_date,'')",
            true,
        ),
        WorkSort::Code => (
            "COALESCE(w.manual_code,w.code,'') COLLATE NOCASE ASC,w.folder_id ASC",
            "COALESCE(w.manual_code,w.code,'') COLLATE NOCASE",
            false,
        ),
        WorkSort::Title => (
            "COALESCE(w.title,'') COLLATE NOCASE ASC,w.folder_id ASC",
            "COALESCE(w.title,'') COLLATE NOCASE",
            false,
        ),
    }
}

pub(super) fn works_page(
    store: &SqliteTransferStore,
    account: &str,
    filter: &FacetFilter,
    sort: WorkSort,
    after: Option<&str>,
    limit: u32,
) -> Result<WorksPage, DomainError> {
    let account = account.to_owned();
    let filter = filter.clone();
    let cursor = after.map(str::to_owned);
    store.call_search_read(move |conn| {
        let generation = discover::active_generation(conn, &account)?.unwrap_or(0);
        let (mut where_sql, mut values) = filtered_where(&account, &filter, generation, None);
        let (order, key_expr, descending) = sort_key(sort);
        if let Some(cursor) = cursor.as_deref()
            && let Some((value, id)) = cursor.split_once('\0')
        {
            let op = if descending { "<" } else { ">" };
            where_sql.push_str(&format!(
                " AND (({key_expr}){op}? OR (({key_expr})=? AND w.folder_id>?))"
            ));
            values.push(Value::Text(value.to_owned()));
            values.push(Value::Text(value.to_owned()));
            values.push(Value::Text(id.to_owned()));
        }
        let subtitle_count = fill_generation(SUBTITLE_COUNT_SQL, generation);
        let sql = format!("SELECT w.folder_id,w.root_id,w.state,w.visible,w.code,w.manual_code,w.title,w.release_date,w.discovered_at,{key_expr},{subtitle_count} FROM library_works AS w WHERE {where_sql} ORDER BY {order} LIMIT ?");
        values.push(Value::Integer(i64::from(limit) + 1));
        let mut keyed = super::query_rows(conn, &sql, &values, |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, bool>(3)?,
                row.get::<_, Option<String>>(4)?,
                row.get::<_, Option<String>>(5)?,
                row.get::<_, Option<String>>(6)?,
                row.get::<_, Option<String>>(7)?,
                row.get::<_, i64>(8)?,
                row.get::<_, String>(9)?,
                row.get::<_, i64>(10)?,
            ))
        })?;
        let has_more = keyed.len() > limit as usize;
        if has_more {
            keyed.pop();
        }
        let next = if has_more {
            keyed.last().map(|row| format!("{}\0{}", row.9, row.0))
        } else {
            None
        };
        // LC-14: after the limit, so only the rows of this page are looked up.
        let ids: Vec<String> = keyed.iter().map(|row| row.0.clone()).collect();
        let mut names = discover::folder_names(conn, &account, generation, &ids)?;
        let works = keyed
            .into_iter()
            .map(
                |(folder_id, root_id, state, visible, code, manual_code, title, release_date, discovered_at, _, subtitles)| {
                    let subtitle_count = subtitles.max(0) as u32;
                    let folder_name = names.remove(&folder_id);
                    Ok(LibraryWork {
                        folder_id,
                        root_id,
                        state: parse_state(&state)?,
                        visible,
                        code,
                        code_kind: None,
                        manual_code,
                        title,
                        folder_name,
                        release_date,
                        discovered_at_ms: discovered_at,
                        last_parent_id: None,
                        has_nfo: false,
                        has_scraped_metadata: false,
                        has_subtitle: subtitle_count > 0,
                        subtitle_count,
                    })
                },
            )
            .collect::<Result<Vec<_>, DomainError>>()?;
        let total = if cursor.is_none() {
            let (count_where, count_values) = filtered_where(&account, &filter, generation, None);
            let count_sql = format!("SELECT count(*) FROM library_works AS w WHERE {count_where}");
            let total: i64 = conn
                .query_row(&count_sql, params_from_iter(count_values.iter()), |row| {
                    row.get(0)
                })
                .map_err(|_| DomainError::StorageFailed)?;
            Some(total.max(0) as u64)
        } else {
            None
        };
        Ok((works, next, total))
    })
}

fn discovered_code(
    conn: &Connection,
    account: &str,
    folder: &str,
) -> Result<WorkCode, DomainError> {
    let Some((folder_name, generation)) = conn
        .query_row(DISCOVERED_FOLDER_SQL, [account, folder], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?))
        })
        .optional()
        .map_err(|_| DomainError::StorageFailed)?
    else {
        return Ok(WorkCode::None);
    };
    if let Some(code) = folder_code(&folder_name) {
        return Ok(WorkCode::One(code));
    }
    let mut stmt = conn
        .prepare(DISCOVERED_SOURCE_SQL)
        .map_err(|_| DomainError::StorageFailed)?;
    let rows = stmt
        .query_map(params![account, generation, folder], |row| {
            Ok(WorkVideo {
                name: row.get(0)?,
                size: row.get(1)?,
            })
        })
        .map_err(|_| DomainError::StorageFailed)?;
    let videos = rows
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| DomainError::StorageFailed)?;
    Ok(work_code(&folder_name, &videos))
}

pub(super) fn set_manual_code(
    store: &SqliteTransferStore,
    account: &str,
    folder: &str,
    code: Option<&str>,
    now: i64,
) -> Result<(), DomainError> {
    let account = account.to_owned();
    let folder = folder.to_owned();
    let code = code
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(|value| {
            mypikpak_core::library::normalize_bare_code(value).unwrap_or_else(|| value.to_owned())
        });
    store.call_search(move |conn| {
        let Some((_, stored_code, stored_kind)) = metadata::stored_pair(conn, &account, &folder)?
        else {
            return Err(DomainError::DriveNotFound);
        };
        // CR-7/CRX-7: clearing the manual code restores the discovered code and
        // its kind immediately from the active index folder/video.
        let outcome = match code {
            Some(_) => WorkCode::None,
            None => discovered_code(conn, &account, &folder)?,
        };
        let several = matches!(outcome, WorkCode::Several);
        let discovered = match outcome {
            WorkCode::One(found) => Some(found),
            WorkCode::None | WorkCode::Several => None,
        };
        let (new_code, kind) = metadata::code_kind_pair(
            code.as_deref(),
            discovered.as_ref().map(|found| found.value.as_str()),
            discovered.as_ref().map(|found| found.kind),
            stored_code.as_deref(),
            stored_kind.as_deref(),
        );
        let changed = conn
            .execute(
                SET_MANUAL_CODE_SQL,
                params![account, folder, code, new_code, kind, now, several],
            )
            .map_err(|_| DomainError::StorageFailed)?;
        if changed == 0 {
            return Err(DomainError::DriveNotFound);
        }
        Ok(())
    })
}

fn apply_writes(
    tx: &Transaction<'_>,
    account: &str,
    writes: &[SyncWrite],
    now: i64,
) -> Result<u64, DomainError> {
    let mut written = 0_u64;
    for write in writes {
        let changed = match write {
            SyncWrite::Insert(work) => tx
                .execute(
                    INSERT_WORK_SQL,
                    params![
                        account,
                        work.folder_id,
                        work.root_id,
                        encode_state(work.state),
                        work.code,
                        work.last_parent_id,
                        now,
                        work.code_kind,
                    ],
                )
                .map_err(|_| DomainError::StorageFailed)?,
            SyncWrite::Update(work) => tx
                .execute(
                    UPDATE_WORK_SQL,
                    params![
                        account,
                        work.folder_id,
                        work.root_id,
                        encode_state(work.state),
                        work.code,
                        work.last_parent_id,
                        now,
                        work.code_kind,
                    ],
                )
                .map_err(|_| DomainError::StorageFailed)?,
            SyncWrite::HideOutside {
                folder_id,
                last_parent_id,
            } => tx
                .execute(
                    HIDE_OUTSIDE_SQL,
                    params![account, folder_id, last_parent_id, now],
                )
                .map_err(|_| DomainError::StorageFailed)?,
            SyncWrite::HideMissing { folder_id } => tx
                .execute(HIDE_MISSING_SQL, params![account, folder_id, now])
                .map_err(|_| DomainError::StorageFailed)?,
            SyncWrite::RefreshParent {
                folder_id,
                last_parent_id,
            } => tx
                .execute(
                    REFRESH_PARENT_SQL,
                    params![account, folder_id, last_parent_id, now],
                )
                .map_err(|_| DomainError::StorageFailed)?,
        };
        written += changed as u64;
    }
    Ok(written)
}

/// Applies the computed LIB-B02 plan in batches of at most 500 rows on the
/// background writer (STU-B04) and returns the number of rows actually changed.
pub(super) fn apply_sync_plan(
    store: &SqliteTransferStore,
    account: &str,
    plan: &SyncPlan,
    now: i64,
) -> Result<u64, DomainError> {
    let mut writes = Vec::with_capacity(plan.writes_hint());
    for work in &plan.inserts {
        writes.push(SyncWrite::Insert(work.clone()));
    }
    for work in &plan.updates {
        writes.push(SyncWrite::Update(work.clone()));
    }
    for (folder_id, last_parent_id) in &plan.outside {
        writes.push(SyncWrite::HideOutside {
            folder_id: folder_id.clone(),
            last_parent_id: last_parent_id.clone(),
        });
    }
    for folder_id in &plan.missing {
        writes.push(SyncWrite::HideMissing {
            folder_id: folder_id.clone(),
        });
    }
    for (folder_id, last_parent_id) in &plan.parent_refresh {
        writes.push(SyncWrite::RefreshParent {
            folder_id: folder_id.clone(),
            last_parent_id: last_parent_id.clone(),
        });
    }
    let mut written = 0_u64;
    for chunk in writes.chunks(500) {
        let account = account.to_owned();
        let rows = chunk.to_vec();
        written += store.call_search_background(move |conn| {
            let tx = conn.transaction().map_err(|_| DomainError::StorageFailed)?;
            let changed = apply_writes(&tx, &account, &rows, now)?;
            tx.commit().map_err(|_| DomainError::StorageFailed)?;
            Ok(changed)
        })?;
    }
    Ok(written)
}

#[cfg(test)]
mod subtitle_tests {
    use super::{SUBTITLE_COUNT_SQL, SUBTITLE_EXISTS_SQL, fill_generation};
    use crate::store::SqliteTransferStore;
    use mypikpak_core::library::LibraryStore;
    use mypikpak_domain::library::{FacetFilter, WorkSort};
    use rusqlite::{Connection, params};

    fn setup() -> (tempfile::TempDir, SqliteTransferStore, Connection) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("library.sqlite3");
        let store = SqliteTransferStore::open(&path).unwrap();
        let conn = Connection::open(&path).unwrap();
        conn.execute(
            "INSERT INTO search_index_generations(account_scope,generation,state,coverage,started_at) VALUES('a',1,'active','complete',1)",
            [],
        )
        .unwrap();
        (dir, store, conn)
    }

    fn work(conn: &Connection, id: &str, added: i64) {
        conn.execute(
            "INSERT INTO library_works(account_scope,folder_id,root_id,state,visible,code,discovered_at,updated_at) VALUES('a',?1,'r','scraped',1,?2,?3,1)",
            params![id, format!("ABP-{id}"), added],
        )
        .unwrap();
    }

    fn entry(conn: &Connection, id: &str, parent: &str, name: &str, kind: &str, category: &str) {
        conn.execute(
            "INSERT INTO search_index_entries(account_scope,generation,entry_id,parent_id,display_name,folded_name,entry_kind,category) VALUES('a',1,?1,?2,?3,lower(?3),?4,?5)",
            params![id, parent, name, kind, category],
        )
        .unwrap();
    }

    fn plan_with(conn: &Connection, sql: &str, args: &[&dyn rusqlite::ToSql]) -> String {
        let mut stmt = conn.prepare(&format!("EXPLAIN QUERY PLAN {sql}")).unwrap();
        let details = stmt
            .query_map(args, |row| row.get::<_, String>(3))
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap();
        details.join("\n")
    }

    fn plan(conn: &Connection, sql: &str) -> String {
        plan_with(conn, sql, &[])
    }

    fn page_plan(conn: &Connection) -> String {
        let count = fill_generation(SUBTITLE_COUNT_SQL, 1);
        let exists = fill_generation(SUBTITLE_EXISTS_SQL, 1);
        plan(
            conn,
            &format!(
                "SELECT w.folder_id,{count} FROM library_works AS w WHERE w.account_scope='a' AND w.visible=1 AND {exists} ORDER BY w.discovered_at DESC,w.folder_id ASC LIMIT 21"
            ),
        )
    }

    fn page(
        store: &SqliteTransferStore,
        filter: &FacetFilter,
        after: Option<&str>,
        limit: u32,
    ) -> (
        Vec<mypikpak_domain::library::LibraryWork>,
        Option<String>,
        Option<u64>,
    ) {
        LibraryStore::works_page(store, "a", filter, WorkSort::Added, after, limit).unwrap()
    }

    #[test]
    fn lib2_5_has_subtitle_from_folder_files() {
        let (_dir, store, conn) = setup();
        work(&conn, "plain", 1);
        entry(&conn, "plain-v", "plain", "movie.mp4", "file", "video");
        work(&conn, "with-sub", 2);
        entry(&conn, "sub-v", "with-sub", "movie.mp4", "file", "video");
        entry(&conn, "sub-srt", "with-sub", "movie.srt", "file", "other");
        work(&conn, "nested-only", 3);
        entry(
            &conn,
            "nested-v",
            "nested-only",
            "movie.mp4",
            "file",
            "video",
        );
        entry(
            &conn,
            "nested-folder",
            "nested-only",
            "subs",
            "folder",
            "folder",
        );
        entry(
            &conn,
            "nested-srt",
            "nested-folder",
            "movie.srt",
            "file",
            "other",
        );
        let (works, _, total) = page(&store, &FacetFilter::default(), None, 10);
        assert_eq!(total, Some(3));
        let by_id = |id: &str| works.iter().find(|w| w.folder_id == id).unwrap();
        assert!(!by_id("plain").has_subtitle);
        assert_eq!(by_id("plain").subtitle_count, 0);
        assert!(by_id("with-sub").has_subtitle);
        assert_eq!(by_id("with-sub").subtitle_count, 1);
        // Subtitle files in a nested folder are not at the videos' level.
        assert!(!by_id("nested-only").has_subtitle);
    }

    /// LC-14: the page names the folder of each work, so a work without a code
    /// and a title never has to be shown by its id.
    #[test]
    fn lc14_page_carries_the_folder_name_of_the_active_generation() {
        let (_dir, store, conn) = setup();
        work(&conn, "named", 2);
        entry(&conn, "named", "r", "Holiday 2026", "folder", "folder");
        work(&conn, "unindexed", 1);
        // A generation still being built must not name anything yet.
        conn.execute_batch(
            "INSERT INTO search_index_generations(account_scope,generation,state,coverage,started_at) VALUES('a',2,'building','partial',1);
             INSERT INTO search_index_entries(account_scope,generation,entry_id,parent_id,display_name,folded_name,entry_kind,category)
             VALUES('a',2,'named','r','Not yet','not yet','folder','folder'),('a',2,'unindexed','r','Not yet','not yet','folder','folder');",
        )
        .unwrap();
        let names = || -> Vec<(String, Option<String>)> {
            page(&store, &FacetFilter::default(), None, 10)
                .0
                .into_iter()
                .map(|work| (work.folder_id, work.folder_name))
                .collect()
        };
        assert_eq!(
            names(),
            [
                ("named".to_owned(), Some("Holiday 2026".to_owned())),
                ("unindexed".to_owned(), None),
            ]
        );
        conn.execute(
            "UPDATE search_index_entries SET display_name='Renamed' WHERE generation=1 AND entry_id='named'",
            [],
        )
        .unwrap();
        assert_eq!(names()[0], ("named".to_owned(), Some("Renamed".to_owned())));
    }

    #[test]
    fn h0_l09_total_first_page_only() {
        let (_dir, store, conn) = setup();
        for (id, added) in [("w1", 1_i64), ("w2", 2), ("w3", 3)] {
            work(&conn, id, added);
        }
        let (first, cursor, first_total) = page(&store, &FacetFilter::default(), None, 2);
        assert_eq!(first.len(), 2);
        assert_eq!(first_total, Some(3));
        let cursor = cursor.expect("first page has a next cursor");
        let (second, next, second_total) = page(&store, &FacetFilter::default(), Some(&cursor), 2);
        assert_eq!(second.len(), 1);
        assert!(next.is_none());
        assert_eq!(second_total, None);
        // The keyset cursor keeps paging stable when the total is skipped.
        assert_eq!(
            first
                .iter()
                .chain(&second)
                .map(|w| w.folder_id.as_str())
                .collect::<Vec<_>>(),
            ["w3", "w2", "w1"]
        );
    }

    #[test]
    fn lib2_5_subtitle_counts_case_insensitive_ext() {
        let (_dir, store, conn) = setup();
        work(&conn, "w", 1);
        entry(&conn, "v", "w", "movie.mp4", "file", "video");
        entry(&conn, "s1", "w", "a.SRT", "file", "other");
        entry(&conn, "s2", "w", "b.Ass", "file", "other");
        entry(&conn, "s3", "w", "c.sSa", "file", "other");
        entry(&conn, "s4", "w", "d.VTT", "file", "other");
        entry(&conn, "s5", "w", "e.srt.txt", "file", "other");
        entry(&conn, "s6", "w", "f.ass.backup", "file", "doc");
        entry(&conn, "s7", "w", "README", "file", "doc");
        let (works, _, _) = page(&store, &FacetFilter::default(), None, 10);
        let fetched = works.iter().find(|w| w.folder_id == "w").unwrap();
        assert!(fetched.has_subtitle);
        assert_eq!(fetched.subtitle_count, 4);
    }

    #[test]
    fn lib2_5_subtitle_filter_page_and_count_agree() {
        let (_dir, store, conn) = setup();
        for (id, added) in [("w1", 1_i64), ("w2", 2), ("w3", 3)] {
            work(&conn, id, added);
            entry(&conn, &format!("{id}-v"), id, "movie.mp4", "file", "video");
        }
        entry(&conn, "w1-a", "w1", "a.srt", "file", "other");
        entry(&conn, "w1-b", "w1", "b.ass", "file", "other");
        entry(&conn, "w3-a", "w3", "c.vtt", "file", "other");
        let filter = |subtitle: bool| FacetFilter {
            subtitle: Some(subtitle),
            ..FacetFilter::default()
        };
        let (with, _, with_total) = page(&store, &filter(true), None, 2);
        assert_eq!(
            with.iter()
                .map(|w| w.folder_id.as_str())
                .collect::<Vec<_>>(),
            ["w3", "w1"]
        );
        assert_eq!(with_total, Some(2));
        let (without, _, without_total) = page(&store, &filter(false), None, 10);
        assert_eq!(
            without
                .iter()
                .map(|w| w.folder_id.as_str())
                .collect::<Vec<_>>(),
            ["w2"]
        );
        assert_eq!(without_total, Some(1));
        // Cursor paging keeps the filter; L09/H1 only counts the first page.
        let (_, cursor, first_total) = page(&store, &filter(true), None, 1);
        assert_eq!(first_total, Some(2));
        let cursor = cursor.expect("first page has a next cursor");
        let (second, _, second_total) = page(&store, &filter(true), Some(&cursor), 1);
        assert_eq!(second.len(), 1);
        assert_eq!(second_total, None);
    }

    #[test]
    fn perf5_subtitle_plan_uses_sidecar_index() {
        let mut conn = Connection::open_in_memory().unwrap();
        crate::migrations::apply(&mut conn, crate::migrations::MIGRATIONS).unwrap();
        let page = page_plan(&conn);
        assert_eq!(
            page.matches("USING INDEX idx_search_entries_sidecar")
                .count(),
            2,
            "{page}"
        );
        assert!(!page.contains("SCAN search_index_entries"), "{page}");
        let exists = fill_generation(SUBTITLE_EXISTS_SQL, 1);
        let exists = plan(
            &conn,
            &format!(
                "SELECT w.folder_id FROM library_works AS w WHERE w.account_scope='a' AND w.visible=1 AND {exists}"
            ),
        );
        assert!(
            exists.contains("USING INDEX idx_search_entries_sidecar"),
            "{exists}"
        );
        assert!(!exists.contains("SCAN search_index_entries"), "{exists}");
        let count = fill_generation(SUBTITLE_COUNT_SQL, 1);
        let count = plan(
            &conn,
            &format!(
                "SELECT w.folder_id,{count} FROM library_works AS w WHERE w.account_scope='a' AND w.visible=1"
            ),
        );
        assert!(
            count.contains("USING INDEX idx_search_entries_sidecar"),
            "{count}"
        );
        assert!(!count.contains("SCAN search_index_entries"), "{count}");
    }

    #[test]
    fn perf5_subtitle_edges_match_old_rules() {
        let (_dir, store, conn) = setup();
        work(&conn, "w", 1);
        entry(&conn, "v", "w", "movie.mp4", "file", "video");
        for (id, name) in [
            ("s1", "A.SRT"),
            ("s2", ".srt"),
            ("s3", "a.srt"),
            ("n1", "x.nfo"),
            ("n2", "nfo"),
            ("d1", "abc"),
            ("d2", "a"),
        ] {
            entry(&conn, id, "w", name, "file", "other");
        }
        let (works, _, _) = page(&store, &FacetFilter::default(), None, 10);
        let fetched = works.iter().find(|w| w.folder_id == "w").unwrap();
        assert!(fetched.has_subtitle);
        assert_eq!(fetched.subtitle_count, 3);
    }

    #[test]
    fn perf5_discovered_source_uses_video_index_on_empty_db() {
        let mut conn = Connection::open_in_memory().unwrap();
        crate::migrations::apply(&mut conn, crate::migrations::MIGRATIONS).unwrap();
        let (account, generation, folder) = ("a", 1_i64, "w");
        let args: Vec<&dyn rusqlite::ToSql> = vec![&account, &generation, &folder];
        let access = plan_with(&conn, super::DISCOVERED_SOURCE_SQL, &args);
        assert!(
            access.contains("USING INDEX idx_search_entries_video"),
            "{access}"
        );
        assert!(!access.contains("SCAN search_index_entries"), "{access}");
    }

    #[test]
    #[ignore = "perf: 1M-row index, 20k works"]
    fn perf5_subtitle_count_scale_1m_rows() {
        let (_dir, store, conn) = setup();
        let tx = conn.unchecked_transaction().unwrap();
        {
            let mut work = tx
                .prepare("INSERT INTO library_works(account_scope,folder_id,root_id,state,visible,code,discovered_at,updated_at) VALUES('a',?1,'r','scraped',1,?2,?3,1)")
                .unwrap();
            let mut entry = tx
                .prepare("INSERT INTO search_index_entries(account_scope,generation,entry_id,parent_id,display_name,folded_name,entry_kind,category) VALUES('a',1,?1,?2,?3,lower(?3),?4,?5)")
                .unwrap();
            for i in 0..20_000_i64 {
                let folder = format!("perf-{i:05}");
                work.execute(params![folder, format!("ABP-{i:05}"), i])
                    .unwrap();
                entry
                    .execute(params![
                        format!("{folder}-v"),
                        folder,
                        format!("ABP-{i:05}.mp4"),
                        "file",
                        "video"
                    ])
                    .unwrap();
                entry
                    .execute(params![
                        format!("{folder}-s"),
                        folder,
                        format!("ABP-{i:05}.srt"),
                        "file",
                        "other"
                    ])
                    .unwrap();
            }
            for i in 0..960_000_i64 {
                entry
                    .execute(params![
                        format!("noise-{i:06}"),
                        "outside",
                        format!("document-{i:06}.txt"),
                        "file",
                        "doc"
                    ])
                    .unwrap();
            }
        }
        tx.commit().unwrap();
        conn.execute_batch("ANALYZE").unwrap();
        let plan = page_plan(&conn);
        assert!(plan.contains("idx_search_entries_sidecar"), "{plan}");
        assert!(!plan.contains("SCAN search_index_entries"), "{plan}");
        page(&store, &FacetFilter::default(), None, 20);
        let mut best = std::time::Duration::MAX;
        for run in 0..3 {
            let start = std::time::Instant::now();
            let (works, _, total) = page(&store, &FacetFilter::default(), None, 20);
            let elapsed = start.elapsed();
            println!("subtitle first page run {}: {elapsed:?}", run + 1);
            assert_eq!(works.len(), 20);
            assert_eq!(total, Some(20_000));
            assert!(
                works
                    .iter()
                    .all(|w| w.has_subtitle && w.subtitle_count == 1)
            );
            best = best.min(elapsed);
        }
        println!("subtitle first page best-of-three: {best:?}; plan: {plan}");
        assert!(
            best <= crate::store::budget_support::budget(std::time::Duration::from_millis(300)),
            "best-of-three {best:?}"
        );
    }
}
