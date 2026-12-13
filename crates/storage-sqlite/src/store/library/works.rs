use super::discover::SyncPlan;
use crate::store::SqliteTransferStore;
use mypikpak_domain::{
    error::DomainError,
    library::{FacetFilter, LibraryWork, WorkSort, WorkState},
};
use rusqlite::{Connection, Transaction, params, params_from_iter, types::Value};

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

const INSERT_WORK_SQL: &str = "INSERT INTO library_works(account_scope,folder_id,root_id,state,visible,code,manual_code,last_parent_id,discovered_at,updated_at) VALUES(?1,?2,?3,?4,1,?5,NULL,?6,?7,?7) ON CONFLICT(account_scope,folder_id) DO NOTHING";
const UPDATE_WORK_SQL: &str = "UPDATE library_works SET root_id=?3,visible=1,state=?4,code=COALESCE(code,?5),last_parent_id=?6,updated_at=?7 WHERE account_scope=?1 AND folder_id=?2";
const HIDE_OUTSIDE_SQL: &str = "UPDATE library_works SET state='outside',visible=0,last_parent_id=COALESCE(?3,last_parent_id),updated_at=?4 WHERE account_scope=?1 AND folder_id=?2 AND (state<>'outside' OR visible<>0)";
const HIDE_MISSING_SQL: &str = "UPDATE library_works SET state='missing',visible=0,updated_at=?3 WHERE account_scope=?1 AND folder_id=?2 AND (state<>'missing' OR visible<>0)";
const REFRESH_PARENT_SQL: &str = "UPDATE library_works SET last_parent_id=?3,updated_at=?4 WHERE account_scope=?1 AND folder_id=?2";

const EXISTING_WORKS_SQL: &str = "SELECT folder_id,root_id,state,visible,code,manual_code,title,release_date,discovered_at,last_parent_id,(nfo_entry_id IS NOT NULL),(scraped_at IS NOT NULL OR source IS NOT NULL) FROM library_works WHERE account_scope=?1";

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

fn read_existing_works(conn: &Connection, account: &str) -> Result<Vec<LibraryWork>, DomainError> {
    let mut stmt = conn
        .prepare(EXISTING_WORKS_SQL)
        .map_err(|_| DomainError::StorageFailed)?;
    let rows = stmt
        .query_map([account], |row| {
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
            )| {
                Ok(LibraryWork {
                    folder_id,
                    root_id,
                    state: parse_state(&state)?,
                    visible,
                    code,
                    manual_code,
                    title,
                    release_date,
                    discovered_at_ms,
                    last_parent_id,
                    has_nfo,
                    has_scraped_metadata,
                })
            },
        )
        .collect()
}

pub(super) fn existing(
    store: &SqliteTransferStore,
    account: &str,
) -> Result<Vec<LibraryWork>, DomainError> {
    let account = account.to_owned();
    store.call_search_read(move |conn| read_existing_works(conn, &account))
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
    omit_kind: Option<&str>,
) -> (String, Vec<Value>) {
    let mut sql = "w.account_scope=? AND w.visible=1".to_string();
    let mut values = vec![Value::Text(account.to_owned())];
    sql.push_str(&state_clause(filter, &mut values));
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
) -> Result<(Vec<LibraryWork>, Option<String>, u64), DomainError> {
    let account = account.to_owned();
    let filter = filter.clone();
    let cursor = after.map(str::to_owned);
    store.call_search_read(move |conn| {
        let (mut where_sql, mut values) = filtered_where(&account, &filter, None);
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
        let sql = format!("SELECT w.folder_id,w.root_id,w.state,w.visible,w.code,w.manual_code,w.title,w.release_date,w.discovered_at,{key_expr} FROM library_works AS w WHERE {where_sql} ORDER BY {order} LIMIT ?");
        values.push(Value::Integer(i64::from(limit) + 1));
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
                    row.get::<_, String>(9)?,
                ))
            })
            .map_err(|_| DomainError::StorageFailed)?;
        let mut keyed = rows
            .collect::<Result<Vec<_>, _>>()
            .map_err(|_| DomainError::StorageFailed)?;
        drop(stmt);
        let has_more = keyed.len() > limit as usize;
        if has_more {
            keyed.pop();
        }
        let next = if has_more {
            keyed.last().map(|row| format!("{}\0{}", row.9, row.0))
        } else {
            None
        };
        let works = keyed
            .into_iter()
            .map(
                |(folder_id, root_id, state, visible, code, manual_code, title, release_date, discovered_at, _)| {
                    Ok(LibraryWork {
                        folder_id,
                        root_id,
                        state: parse_state(&state)?,
                        visible,
                        code,
                        manual_code,
                        title,
                        release_date,
                        discovered_at_ms: discovered_at,
                        last_parent_id: None,
                        has_nfo: false,
                        has_scraped_metadata: false,
                    })
                },
            )
            .collect::<Result<Vec<_>, DomainError>>()?;
        let (count_where, count_values) = filtered_where(&account, &filter, None);
        let count_sql = format!("SELECT count(*) FROM library_works AS w WHERE {count_where}");
        let total: i64 = conn
            .query_row(&count_sql, params_from_iter(count_values.iter()), |row| {
                row.get(0)
            })
            .map_err(|_| DomainError::StorageFailed)?;
        Ok((works, next, total as u64))
    })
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
        .map(str::to_owned);
    store.call_search(move |conn| {
        let changed = conn
            .execute(
                "UPDATE library_works SET manual_code=?3,updated_at=?4 WHERE account_scope=?1 AND folder_id=?2",
                params![account, folder, code, now],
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
