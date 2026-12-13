use super::works::{existing, upsert_discovered};
use crate::store::SqliteTransferStore;
use mypikpak_domain::{
    error::DomainError,
    library::{LibraryRoot, LibraryWork, WorkState},
};
use rusqlite::{OptionalExtension, params_from_iter, types::Value};
use std::collections::HashSet;

type FolderSnapshot = (
    Vec<(String, String, bool, bool, Vec<String>)>,
    HashSet<String>,
    HashSet<String>,
    HashSet<String>,
    HashSet<String>,
);

fn active_root_snapshot(
    store: &SqliteTransferStore,
    account: &str,
    root_id: &str,
    candidates: &[String],
) -> Result<Option<FolderSnapshot>, DomainError> {
    let account = account.to_owned();
    let root = root_id.to_owned();
    let candidates = candidates.to_vec();
    store.call_search_read(move|c|{
        let generation:Option<i64>=c.query_row("SELECT generation FROM search_index_generations WHERE account_scope=?1 AND state='active'",[&account],|r|r.get(0)).optional().map_err(|_|DomainError::StorageFailed)?;
        let Some(generation)=generation else{return Ok(None)};
        const ACTIVE_ROOT_SQL: &str = "WITH RECURSIVE tree(id,depth) AS (SELECT ?2,0 UNION ALL SELECT e.entry_id,t.depth+1 FROM search_index_entries e JOIN tree t ON e.parent_id=t.id WHERE e.account_scope=?1 AND e.generation=?3 AND e.entry_kind='folder' AND t.depth<8) SELECT f.entry_id,f.display_name,EXISTS(SELECT 1 FROM search_index_entries v WHERE v.account_scope=?1 AND v.generation=?3 AND v.parent_id=f.entry_id AND v.category='video'),EXISTS(SELECT 1 FROM search_folder_coverage cv WHERE cv.account_scope=?1 AND cv.generation=?3 AND cv.parent_id=f.entry_id AND cv.complete=1),v.display_name FROM tree t JOIN search_index_entries f ON f.account_scope=?1 AND f.generation=?3 AND f.entry_id=t.id LEFT JOIN search_index_entries v ON v.account_scope=f.account_scope AND v.generation=f.generation AND v.parent_id=f.entry_id AND v.category='video' WHERE f.entry_kind='folder' ORDER BY f.entry_id,COALESCE(v.size_bytes,0) DESC,v.entry_id";
        let mut stmt = c.prepare(ACTIVE_ROOT_SQL).map_err(|_| DomainError::StorageFailed)?;
        let rows = stmt.query_map(rusqlite::params![account, root, generation], |r| Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?,r.get::<_,bool>(2)?,r.get::<_,bool>(3)?,r.get::<_,Option<String>>(4)?))).map_err(|_|DomainError::StorageFailed)?.collect::<Result<Vec<_>,_>>().map_err(|_|DomainError::StorageFailed)?;
        let mut folders: Vec<(String, String, bool, bool, Vec<String>)> = Vec::new();
        let mut indexed = HashSet::with_capacity(rows.len());
        let mut confirmed_outside = HashSet::new();
        for (id, name, is_work, folder_complete, video_name) in rows {
            if folders.last().is_none_or(|row| row.0 != id) {
                indexed.insert(id.clone());
                folders.push((id, name, is_work, folder_complete, Vec::new()));
            }
            if let Some(video_name) = video_name { folders.last_mut().unwrap().4.push(video_name); }
        }
        for (id, _, is_work, folder_complete, _) in &folders {
            if *folder_complete && !*is_work { confirmed_outside.insert(id.clone()); }
        }
        let mut global=HashSet::new();
        for chunk in candidates.chunks(500){if chunk.is_empty(){continue}let placeholders=std::iter::repeat_n("?",chunk.len()).collect::<Vec<_>>().join(",");let sql=format!("SELECT entry_id FROM search_index_entries WHERE account_scope=? AND generation=? AND entry_kind='folder' AND entry_id IN ({placeholders})");let mut values=vec![Value::Text(account.clone()),Value::Integer(generation)];values.extend(chunk.iter().cloned().map(Value::Text));let mut q=c.prepare(&sql).map_err(|_|DomainError::StorageFailed)?;let rows=q.query_map(params_from_iter(values.iter()),|r|r.get::<_,String>(0)).map_err(|_|DomainError::StorageFailed)?;for id in rows{global.insert(id.map_err(|_|DomainError::StorageFailed)?);}}
        let mut confirmed_missing = HashSet::new();
        for chunk in candidates.chunks(500) {
            if chunk.is_empty() { continue; }
            let placeholders = std::iter::repeat_n("?", chunk.len()).collect::<Vec<_>>().join(",");
            let sql = format!("SELECT prior.entry_id FROM search_index_entries prior JOIN search_folder_coverage cv ON cv.account_scope=?1 AND cv.generation=?2 AND cv.parent_id=prior.parent_id AND cv.complete=1 WHERE prior.account_scope=?1 AND prior.generation=(SELECT MAX(generation) FROM search_index_generations WHERE account_scope=?1 AND generation<?2 AND (state IN ('active','retired') OR (state='failed' AND error_code='retiring'))) AND prior.entry_id IN ({placeholders})");
            let mut values = vec![Value::Text(account.clone()), Value::Integer(generation)];
            values.extend(chunk.iter().cloned().map(Value::Text));
            let mut query = c.prepare(&sql).map_err(|_| DomainError::StorageFailed)?;
            let rows = query.query_map(params_from_iter(values.iter()), |row| row.get::<_, String>(0)).map_err(|_| DomainError::StorageFailed)?;
            for id in rows { confirmed_missing.insert(id.map_err(|_| DomainError::StorageFailed)?); }
        }
        Ok(Some((folders,indexed,confirmed_outside,global,confirmed_missing)))
    })
}

pub(super) fn sync_now(
    store: &SqliteTransferStore,
    account: &str,
) -> Result<(u64, u64), DomainError> {
    sync_roots(store, account, None, None, None)
}

fn sync_roots(
    store: &SqliteTransferStore,
    account: &str,
    selected: Option<&HashSet<String>>,
    only_ids: Option<&HashSet<String>>,
    touched_parents: Option<&[String]>,
) -> Result<(u64, u64), DomainError> {
    let roots: Vec<LibraryRoot> = super::roots::roots(store, account)?;
    let existing = existing(store, account)?;
    let mut discovered = Vec::new();
    let mut outside = HashSet::new();
    let mut missing = HashSet::new();
    for root in roots {
        if selected.is_some_and(|ids| !ids.contains(&root.root_id)) {
            continue;
        }
        let candidates = existing
            .iter()
            .filter(|w| {
                w.root_id == root.root_id && only_ids.is_none_or(|ids| ids.contains(&w.folder_id))
            })
            .map(|w| w.folder_id.clone())
            .collect::<Vec<_>>();
        let Some((folders, indexed, confirmed_outside, global, confirmed_missing)) =
            active_root_snapshot(store, account, &root.root_id, &candidates)?
        else {
            continue;
        };
        let covered_ids = folders
            .iter()
            .filter(|folder| folder.3)
            .map(|folder| folder.0.clone())
            .collect::<HashSet<_>>();
        for (folder, name, is_work, _, video_names) in folders {
            if is_work && only_ids.is_none_or(|ids| ids.contains(&folder)) {
                discovered.push(LibraryWork {
                    folder_id: folder,
                    root_id: root.root_id.clone(),
                    state: WorkState::Unscraped,
                    visible: true,
                    code: mypikpak_core::library::extract_code(&name, &video_names),
                    manual_code: None,
                    title: None,
                    release_date: None,
                    discovered_at_ms: now_ms(),
                });
            }
        }
        for old in existing.iter().filter(|w| {
            w.root_id == root.root_id && only_ids.is_none_or(|ids| ids.contains(&w.folder_id))
        }) {
            if discovered.iter().any(|w| w.folder_id == old.folder_id) {
                continue;
            }
            if (indexed.contains(&old.folder_id) && confirmed_outside.contains(&old.folder_id))
                || (global.contains(&old.folder_id) && !indexed.contains(&old.folder_id))
            {
                outside.insert(old.folder_id.clone());
            } else if (!global.contains(&old.folder_id)
                && confirmed_missing.contains(&old.folder_id))
                || touched_parents.is_some_and(|parents| {
                    parents.contains(&old.folder_id)
                        && parents.iter().any(|parent| covered_ids.contains(parent))
                })
            {
                missing.insert(old.folder_id.clone());
            }
        }
    }
    let discovered_ids = discovered
        .iter()
        .map(|w| w.folder_id.as_str())
        .collect::<HashSet<_>>();
    outside.retain(|id| !discovered_ids.contains(id.as_str()));
    missing.retain(|id| !discovered_ids.contains(id.as_str()));
    let old_ids = existing
        .iter()
        .map(|w| w.folder_id.as_str())
        .collect::<HashSet<_>>();
    let added = discovered
        .iter()
        .filter(|w| !old_ids.contains(w.folder_id.as_str()))
        .count() as u64;
    let count = discovered.len() as u64;
    upsert_discovered(
        store,
        account,
        &discovered,
        &outside.into_iter().collect::<Vec<_>>(),
        &missing.into_iter().collect::<Vec<_>>(),
        now_ms(),
    )?;
    Ok((count, added))
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

pub(super) fn sync_parents(
    store: &SqliteTransferStore,
    account: &str,
    parent_ids: &[String],
) -> Result<(u64, u64), DomainError> {
    if parent_ids.is_empty() {
        return Ok((0, 0));
    }
    let roots = super::roots::roots(store, account)?;
    let root_ids = roots
        .iter()
        .map(|r| r.root_id.clone())
        .collect::<HashSet<_>>();
    let known_works = existing(store, account)?;
    let account_owned = account.to_owned();
    let parents = parent_ids.to_vec();
    let (affected, direct_children)=store.call_search_read(move|c|{
        let generation:Option<i64>=c.query_row("SELECT generation FROM search_index_generations WHERE account_scope=?1 AND state='active'",[&account_owned],|r|r.get(0)).optional().map_err(|_|DomainError::StorageFailed)?;
        let Some(generation)=generation else{return Ok((HashSet::new(), HashSet::new()))};let mut found=HashSet::new();
        for parent in parents{let mut q=c.prepare("WITH RECURSIVE chain(id,parent_id,depth) AS (SELECT entry_id,parent_id,0 FROM search_index_entries WHERE account_scope=?1 AND generation=?2 AND entry_id=?3 UNION ALL SELECT p.entry_id,p.parent_id,c.depth+1 FROM search_index_entries p JOIN chain c ON c.parent_id=p.entry_id WHERE p.account_scope=?1 AND p.generation=?2 AND c.depth<64) SELECT id FROM chain").map_err(|_|DomainError::StorageFailed)?;let rows=q.query_map(rusqlite::params![account_owned,generation,parent],|r|r.get::<_,String>(0)).map_err(|_|DomainError::StorageFailed)?;for id in rows{found.insert(id.map_err(|_|DomainError::StorageFailed)?);}}
        let mut direct_children = HashSet::new();
        for parent in &found {
            let mut query = c.prepare("SELECT entry_id FROM search_index_entries WHERE account_scope=?1 AND generation=?2 AND parent_id=?3 AND entry_kind='folder'").map_err(|_| DomainError::StorageFailed)?;
            let rows = query.query_map(rusqlite::params![account_owned, generation, parent], |row| row.get::<_, String>(0)).map_err(|_| DomainError::StorageFailed)?;
            for id in rows { direct_children.insert(id.map_err(|_| DomainError::StorageFailed)?); }
        }
        Ok((found, direct_children))
    })?;
    let mut selected = root_ids
        .into_iter()
        .filter(|root| affected.contains(root))
        .collect::<HashSet<_>>();
    let mut targets = affected.clone();
    targets.extend(direct_children);
    targets.extend(parent_ids.iter().cloned());
    selected.extend(
        known_works
            .into_iter()
            .filter(|work| targets.contains(&work.folder_id))
            .map(|work| work.root_id),
    );
    sync_roots(
        store,
        account,
        Some(&selected),
        Some(&targets),
        Some(parent_ids),
    )
}
