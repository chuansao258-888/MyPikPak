use crate::store::SqliteTransferStore;
use mypikpak_domain::{
    error::DomainError,
    library::{FacetFilter, LibraryWork, WorkSort, WorkState},
};
use rusqlite::{params, params_from_iter, types::Value};

fn parse_state(s: &str) -> Result<WorkState, DomainError> {
    Ok(match s {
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

fn state_clause(filter: &FacetFilter, values: &mut Vec<Value>) -> String {
    match filter.state {
        Some(WorkState::Unscraped) => " AND w.state IN ('unscraped','no_code')".into(),
        Some(state) => {
            values.push(Value::Text(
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
                .into(),
            ));
            " AND w.state=?".into()
        }
        None => String::new(),
    }
}

fn add_dimension(sql: &mut String, values: &mut Vec<Value>, kind: &str, ids: &[i64]) {
    for id in ids {
        sql.push_str(&format!(" AND EXISTS(SELECT 1 FROM library_work_entities we INDEXED BY idx_library_we_entity WHERE we.account_scope=w.account_scope AND we.folder_id=w.folder_id AND we.kind='{kind}' AND we.entity_id=?)"));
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
    if omit_kind != Some("label")
        && let Some(id) = filter.label_id
    {
        add_dimension(&mut sql, &mut values, "label", &[id]);
    }
    (sql, values)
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
    store.call_search_read(move |c| {
        let (where_sql, mut values) = filtered_where(&account, &filter, None);
        let (order, key_expr, descending) = match sort {
            WorkSort::Added => ("w.discovered_at DESC,w.folder_id ASC", "CAST(w.discovered_at AS TEXT)", true),
            WorkSort::ReleaseDate => ("COALESCE(w.release_date,'') DESC,w.folder_id ASC", "COALESCE(w.release_date,'')", true),
            WorkSort::Code => ("COALESCE(w.manual_code,w.code,'') COLLATE NOCASE ASC,w.folder_id ASC", "COALESCE(w.manual_code,w.code,'') COLLATE NOCASE", false),
            WorkSort::Title => ("COALESCE(w.title,'') COLLATE NOCASE ASC,w.folder_id ASC", "COALESCE(w.title,'') COLLATE NOCASE", false),
        };
        let mut cursor_clause = String::new();
        let mut cursor_value = None;
        let mut cursor_id = None;
        if let Some(cursor) = cursor
            && let Some((value, id)) = cursor.split_once('\0')
        {
            cursor_value = Some(value.to_owned());
            cursor_id = Some(id.to_owned());
        }
        if let (Some(value),Some(id)) = (cursor_value,cursor_id) {
            let op = if descending { "<" } else { ">" };
            cursor_clause = format!(" AND (({key_expr}){op}? OR (({key_expr})=? AND w.folder_id>?))");
            values.push(Value::Text(value.clone())); values.push(Value::Text(value)); values.push(Value::Text(id));
        }
        let sql = format!("SELECT w.folder_id,w.root_id,w.state,w.visible,w.code,w.manual_code,w.title,w.release_date,w.discovered_at,{key_expr} FROM library_works AS w WHERE {where_sql}{cursor_clause} ORDER BY {order} LIMIT ?");
        values.push(Value::Integer(i64::from(limit)+1));
        let mut stmt = c.prepare(&sql).map_err(|_|DomainError::StorageFailed)?;
        let rows = stmt.query_map(params_from_iter(values.iter()), |r| Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?,r.get::<_,String>(2)?,r.get::<_,bool>(3)?,r.get::<_,Option<String>>(4)?,r.get::<_,Option<String>>(5)?,r.get::<_,Option<String>>(6)?,r.get::<_,Option<String>>(7)?,r.get::<_,i64>(8)?,r.get::<_,String>(9)?))).map_err(|_|DomainError::StorageFailed)?;
        let mut keyed = rows.map(|r| r.map_err(|_|DomainError::StorageFailed)).collect::<Result<Vec<_>,_>>()?;
        let has_more = keyed.len() > limit as usize;
        if has_more { keyed.pop(); }
        let next = if has_more { keyed.last().map(|row| format!("{}\0{}", row.9, row.0)) } else { None };
        let works = keyed.into_iter().map(|(folder_id,root_id,state,visible,code,manual_code,title,release_date,discovered_at,_)| Ok(LibraryWork { folder_id,root_id,state:parse_state(&state)?,visible,code,manual_code,title,release_date,discovered_at_ms:discovered_at })).collect::<Result<Vec<_>,DomainError>>()?;
        let (count_where,count_values) = filtered_where(&account,&filter,None);
        let total: i64 = c.query_row(&format!("SELECT count(*) FROM library_works AS w WHERE {count_where}"),params_from_iter(count_values.iter()),|r|r.get(0)).map_err(|_|DomainError::StorageFailed)?;
        Ok((works,next,total as u64))
    })
}

pub(super) fn set_manual_code(
    store: &SqliteTransferStore,
    account: &str,
    folder: &str,
    code: Option<&str>,
    now: i64,
) -> Result<(), DomainError> {
    let a = account.to_owned();
    let f = folder.to_owned();
    let v = code
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    store.call_search(move|c|{let n=c.execute("UPDATE library_works SET manual_code=?3,updated_at=?4 WHERE account_scope=?1 AND folder_id=?2",params![a,f,v,now]).map_err(|_|DomainError::StorageFailed)?;if n==0{return Err(DomainError::DriveNotFound)}Ok(())})
}

pub(super) fn upsert_discovered(
    store: &SqliteTransferStore,
    account: &str,
    works: &[LibraryWork],
    outside: &[String],
    missing: &[String],
    now: i64,
) -> Result<(), DomainError> {
    for (offset, chunk) in works.chunks(500).enumerate() {
        let a = account.to_owned();
        let rows = chunk.to_vec();
        let now = now.saturating_add(offset as i64);
        store.call_search_background(move |c| {
            let tx = c.transaction().map_err(|_| DomainError::StorageFailed)?;
            for w in rows {
                tx.execute(
                    "INSERT INTO library_works(account_scope,folder_id,root_id,state,visible,code,manual_code,discovered_at,updated_at) VALUES(?1,?2,?3,?4,1,?5,NULL,?6,?7) ON CONFLICT(account_scope,folder_id) DO UPDATE SET root_id=excluded.root_id,visible=1,state=CASE WHEN library_works.state IN ('missing','outside') THEN CASE WHEN library_works.nfo_entry_id IS NOT NULL THEN 'nfo' WHEN library_works.scraped_at IS NOT NULL OR library_works.source IS NOT NULL THEN 'scraped' WHEN excluded.code IS NULL THEN 'no_code' ELSE 'unscraped' END ELSE library_works.state END,code=COALESCE(library_works.code,excluded.code),updated_at=excluded.updated_at WHERE library_works.root_id IS NOT excluded.root_id OR library_works.visible<>1 OR (library_works.code IS NULL AND excluded.code IS NOT NULL) OR (library_works.state IN ('missing','outside') AND library_works.state<>CASE WHEN library_works.nfo_entry_id IS NOT NULL THEN 'nfo' WHEN library_works.scraped_at IS NOT NULL OR library_works.source IS NOT NULL THEN 'scraped' WHEN excluded.code IS NULL THEN 'no_code' ELSE 'unscraped' END)",
                    params![a, w.folder_id, w.root_id, if w.code.is_some() { "unscraped" } else { "no_code" }, w.code, w.discovered_at_ms, now],
                )
                .map_err(|_| DomainError::StorageFailed)?;
            }
            tx.commit().map_err(|_| DomainError::StorageFailed)?;
            Ok(())
        })?;
    }
    for ids in outside.chunks(500) {
        let a = account.to_owned();
        let rows = ids.to_vec();
        store.call_search_background(move|c|{let tx=c.transaction().map_err(|_|DomainError::StorageFailed)?;for id in rows{tx.execute("UPDATE library_works SET state='outside',visible=0,updated_at=?3 WHERE account_scope=?1 AND folder_id=?2 AND (state<>'outside' OR visible<>0)",params![a,id,now]).map_err(|_|DomainError::StorageFailed)?;}tx.commit().map_err(|_|DomainError::StorageFailed)?;Ok(())})?;
    }
    for ids in missing.chunks(500) {
        let a = account.to_owned();
        let rows = ids.to_vec();
        store.call_search_background(move|c|{let tx=c.transaction().map_err(|_|DomainError::StorageFailed)?;for id in rows{tx.execute("UPDATE library_works SET state='missing',visible=0,updated_at=?3 WHERE account_scope=?1 AND folder_id=?2 AND (state<>'missing' OR visible<>0)",params![a,id,now]).map_err(|_|DomainError::StorageFailed)?;}tx.commit().map_err(|_|DomainError::StorageFailed)?;Ok(())})?;
    }
    Ok(())
}

pub(super) fn existing(
    store: &SqliteTransferStore,
    account: &str,
) -> Result<Vec<LibraryWork>, DomainError> {
    let a = account.to_owned();
    store.call_search_read(move|c|{let mut q=c.prepare("SELECT folder_id,root_id,state,visible,code,manual_code,title,release_date,discovered_at FROM library_works WHERE account_scope=?1").map_err(|_|DomainError::StorageFailed)?;q.query_map([a],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?,r.get::<_,String>(2)?,r.get::<_,bool>(3)?,r.get::<_,Option<String>>(4)?,r.get::<_,Option<String>>(5)?,r.get::<_,Option<String>>(6)?,r.get::<_,Option<String>>(7)?,r.get::<_,i64>(8)?))).map_err(|_|DomainError::StorageFailed)?.map(|r|{let(id,root,state,visible,code,manual,title,date,at)=r.map_err(|_|DomainError::StorageFailed)?;Ok(LibraryWork{folder_id:id,root_id:root,state:parse_state(&state)?,visible,code,manual_code:manual,title,release_date:date,discovered_at_ms:at})}).collect()})
}
