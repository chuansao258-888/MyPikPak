use super::{SqliteTransferStore, db, metadata, write_ops};
use mypikpak_core::library::{fold_facet_query as fold, tag_names::tag_name};
use mypikpak_domain::{
    error::DomainError,
    library::{
        CoverSource, ScrapeCandidate, ScrapeSourceKind, TagCount, TagDeleteResult, TagEditResult,
        TagMergeRequired, TagRenameResult, WriteOp, WriteOpPayload, WriteOpStep,
    },
};
use rusqlite::{Connection, OptionalExtension, params, params_from_iter, types::Value};
use std::collections::BTreeSet;

const TAG_BY_FOLD_SQL: &str = "SELECT entity_id,name FROM library_entities WHERE account_scope=?1 AND kind='tag' AND folded_name=?2";
const TAG_BY_ID_SQL: &str = "SELECT entity_id,name,folded_name FROM library_entities WHERE account_scope=?1 AND kind='tag' AND entity_id=?2";
const INSERT_TAG_SQL: &str =
    "INSERT INTO library_entities(account_scope,kind,name,folded_name) VALUES(?1,'tag',?2,?3)";
const WORK_SQL: &str =
    "SELECT 1 FROM library_works WHERE account_scope=?1 AND folder_id=?2 AND visible=1";
const ROOT_SQL: &str =
    "SELECT root_id FROM library_works WHERE account_scope=?1 AND folder_id=?2 AND visible=1";
const TAG_ORD_SQL: &str = "SELECT coalesce(max(ord),-1)+1 FROM library_work_entities WHERE account_scope=?1 AND folder_id=?2 AND kind='tag'";
const LINK_SQL: &str = "INSERT OR IGNORE INTO library_work_entities(account_scope,folder_id,entity_id,kind,ord) VALUES(?1,?2,?3,'tag',?4)";
const UNLINK_SQL: &str = "DELETE FROM library_work_entities WHERE account_scope=?1 AND folder_id=?2 AND entity_id=?3 AND kind='tag'";
const UNLINK_ALL_SQL: &str =
    "DELETE FROM library_work_entities WHERE account_scope=?1 AND entity_id=?2 AND kind='tag'";
const TOMBSTONE_ADD_SQL: &str = "INSERT OR REPLACE INTO library_removed_values(account_scope,folder_id,kind,folded_name,removed_at) VALUES(?1,?2,'tag',?3,?4)";
const TOMBSTONE_CLEAR_SQL: &str = "DELETE FROM library_removed_values WHERE account_scope=?1 AND folder_id=?2 AND kind='tag' AND folded_name=?3";
const GC_SQL: &str = "DELETE FROM library_entities WHERE account_scope=?1 AND entity_id=?2 AND kind='tag' AND NOT EXISTS(SELECT 1 FROM library_work_entities WHERE account_scope=?1 AND entity_id=?2)";
const FOLDERS_SQL: &str = "SELECT folder_id FROM library_work_entities WHERE account_scope=?1 AND entity_id=?2 AND kind='tag'";

const VISIBLE_TAG_WORKS_SQL: &str = "SELECT count(*) FROM library_work_entities we JOIN library_works w ON w.account_scope=we.account_scope AND w.folder_id=we.folder_id AND w.visible=1 WHERE we.account_scope=?1 AND we.entity_id=?2 AND we.kind='tag'";
const RENAME_SQL: &str = "UPDATE library_entities SET name=?3,folded_name=?4 WHERE account_scope=?1 AND entity_id=?2 AND kind='tag'";
const MOVE_SQL: &str = "INSERT OR IGNORE INTO library_work_entities(account_scope,folder_id,entity_id,kind,ord) SELECT ?1,folder_id,?3,'tag',ord FROM library_work_entities WHERE account_scope=?1 AND entity_id=?2 AND kind='tag'";
const DELETE_SQL: &str =
    "DELETE FROM library_entities WHERE account_scope=?1 AND entity_id=?2 AND kind='tag'";
const PENDING_NFO_SQL: &str = "SELECT op_id FROM library_write_ops WHERE account_scope=?1 AND folder_id=?2 AND step<>'done' AND payload_json LIKE '%\"nfoOnly\":true%' ORDER BY updated_at,op_id LIMIT 1";

const TAG_NAMES_SQL: &str =
    "SELECT entity_id,name FROM library_entities WHERE account_scope=?1 AND kind='tag'";
const REMOVED_NAMES_SQL: &str =
    "SELECT DISTINCT folded_name FROM library_removed_values WHERE account_scope=?1 AND kind='tag'";
const REMOVED_RENAME_SQL: &str = "UPDATE OR REPLACE library_removed_values SET folded_name=?3 WHERE account_scope=?1 AND kind='tag' AND folded_name=?2";

fn placeholders(count: usize) -> String {
    vec!["?"; count].join(",")
}

fn ensure_folder(tx: &Connection, account: &str, folder: &str) -> Result<(), DomainError> {
    tx.query_row(WORK_SQL, params![account, folder], |_| Ok(()))
        .optional()
        .map_err(db)?
        .ok_or(DomainError::DriveNotFound)
}

fn tag_by_fold(
    tx: &Connection,
    account: &str,
    folded: &str,
) -> Result<Option<(i64, String)>, DomainError> {
    tx.query_row(TAG_BY_FOLD_SQL, params![account, folded], |row| {
        Ok((row.get(0)?, row.get(1)?))
    })
    .optional()
    .map_err(db)
}

fn ensure_tag(
    tx: &Connection,
    account: &str,
    name: &str,
    folded: &str,
) -> Result<i64, DomainError> {
    if let Some((id, _)) = tag_by_fold(tx, account, folded)? {
        return Ok(id);
    }
    tx.execute(INSERT_TAG_SQL, params![account, name, folded])
        .map_err(db)?;
    tag_by_fold(tx, account, folded)?
        .map(|(id, _)| id)
        .ok_or(DomainError::StorageFailed)
}

fn tag_counts(
    tx: &Connection,
    account: &str,
    folders: &[String],
) -> Result<Vec<TagCount>, DomainError> {
    let sql = format!(
        "SELECT e.entity_id,e.name,count(we.folder_id) AS cnt,min(we.ord) AS first_ord
FROM library_work_entities AS we
JOIN library_entities AS e ON e.account_scope=we.account_scope AND e.entity_id=we.entity_id AND e.kind='tag'
WHERE we.account_scope=? AND we.kind='tag' AND we.folder_id IN ({})
GROUP BY e.entity_id
ORDER BY first_ord,e.name COLLATE NOCASE,e.entity_id",
        placeholders(folders.len())
    );
    let mut values = vec![Value::Text(account.to_owned())];
    values.extend(folders.iter().cloned().map(Value::Text));
    let mut stmt = tx.prepare(&sql).map_err(db)?;
    let rows = stmt
        .query_map(params_from_iter(values.iter()), |row| {
            let (entity_id, name, work_count) = super::entity_id_name_count(row)?;
            Ok(TagCount {
                entity_id,
                name,
                work_count,
            })
        })
        .map_err(db)?;
    rows.collect::<Result<Vec<_>, _>>().map_err(db)
}

fn affected_folders(
    tx: &Connection,
    account: &str,
    entity_id: i64,
) -> Result<Vec<String>, DomainError> {
    let mut stmt = tx.prepare(FOLDERS_SQL).map_err(db)?;
    let rows = stmt
        .query_map(params![account, entity_id], |row| row.get(0))
        .map_err(db)?;
    rows.collect::<Result<Vec<_>, _>>().map_err(db)
}

fn nfo_op_id(folder: &str, now: i64) -> String {
    let digest = mypikpak_domain::ids::random_tag(folder.as_bytes(), &[]);
    format!("nfo-{digest}-{now}")
}

/// LIB-B20: coalesce every tag edit in the same per-work rewrite. The payload
/// is rebuilt from the tag-edit transaction so the NFO carries the fresh set.
fn schedule_rewrites(
    tx: &Connection,
    account: &str,
    folders: &[String],
    now: i64,
) -> Result<Vec<String>, DomainError> {
    let mut scheduled = Vec::new();
    for folder in folders {
        if let Some(existing) = tx
            .query_row(PENDING_NFO_SQL, params![account, folder], |row| {
                row.get::<_, String>(0)
            })
            .optional()
            .map_err(db)?
        {
            scheduled.push(existing);
            continue;
        }
        let Some(root_id) = tx
            .query_row(ROOT_SQL, params![account, folder], |row| {
                row.get::<_, String>(0)
            })
            .optional()
            .map_err(db)?
        else {
            continue;
        };
        let mut metadata = metadata::load(tx, account, folder)?;
        metadata.fanart.clear();
        metadata.landscape.clear();
        metadata.actor_thumbs.clear();
        let op = WriteOp {
            op_id: nfo_op_id(folder, now),
            folder_id: folder.clone(),
            step: WriteOpStep::Upload,
            attempt: 0,
            payload: WriteOpPayload {
                root_id,
                video_id: None,
                candidate: ScrapeCandidate {
                    candidate_id: "tag-edit".into(),
                    source: ScrapeSourceKind::Dmm,
                    metadata,
                    cover: CoverSource::NoOfficialCover,
                    diff: Default::default(),
                },
                overwrite_cover: false,
                files: vec![],
                prepared: false,
                nfo_only: true,
                failed_pictures: vec![],
                records_replaced: false,
                old_cover: None,
            },
            error_code: None,
            updated_at: now,
        };
        write_ops::save(tx, account, &op)?;
        scheduled.push(op.op_id);
    }
    scheduled.sort();
    scheduled.dedup();
    Ok(scheduled)
}

pub(super) fn tags_edit(
    store: &SqliteTransferStore,
    account: &str,
    folder_ids: &[String],
    add: &[String],
    remove: &[i64],
    now: i64,
) -> Result<TagEditResult, DomainError> {
    let account = account.to_owned();
    let folders: Vec<String> = folder_ids.iter().map(|id| id.trim().to_owned()).collect();
    if folders.iter().any(|id| id.is_empty()) {
        return Err(DomainError::InvalidInput);
    }
    let mut add_values: Vec<(String, String)> = Vec::new();
    let mut seen = BTreeSet::new();
    for name in add {
        let name = name.trim();
        let folded = fold(name);
        if folded.is_empty() || name.chars().count() > 80 {
            return Err(DomainError::InvalidInput);
        }
        if seen.insert(folded.clone()) {
            add_values.push((name.to_owned(), folded));
        }
    }
    let remove = remove.to_vec();
    store.call_search(move |conn| {
        let tx = conn.transaction().map_err(db)?;
        for folder in &folders {
            ensure_folder(&tx, &account, folder)?;
        }
        let mut affected = BTreeSet::new();
        for (name, folded) in &add_values {
            for folder in &folders {
                let entity = ensure_tag(&tx, &account, name, folded)?;
                let ord: i64 = tx
                    .query_row(TAG_ORD_SQL, params![account, folder], |row| row.get(0))
                    .map_err(db)?;
                let linked = tx
                    .execute(LINK_SQL, params![account, folder, entity, ord])
                    .map_err(db)?;
                let cleared = tx
                    .execute(TOMBSTONE_CLEAR_SQL, params![account, folder, folded])
                    .map_err(db)?;
                if linked > 0 || cleared > 0 {
                    affected.insert(folder.clone());
                }
            }
        }
        for entity_id in &remove {
            let Some((_, folded)) = tag_by_fold_by_id(&tx, &account, *entity_id)? else {
                continue;
            };
            for folder in &folders {
                let changed = tx
                    .execute(UNLINK_SQL, params![account, folder, entity_id])
                    .map_err(db)?;
                if changed > 0 {
                    tx.execute(TOMBSTONE_ADD_SQL, params![account, folder, folded, now])
                        .map_err(db)?;
                    affected.insert(folder.clone());
                }
            }
            tx.execute(GC_SQL, params![account, entity_id])
                .map_err(db)?;
        }
        let tags = tag_counts(&tx, &account, &folders)?;
        let affected: Vec<String> = affected.into_iter().collect();
        let op_ids = schedule_rewrites(&tx, &account, &affected, now)?;
        tx.commit().map_err(db)?;
        Ok(TagEditResult { tags, op_ids })
    })
}

fn tag_by_fold_by_id(
    tx: &Connection,
    account: &str,
    entity_id: i64,
) -> Result<Option<(String, String)>, DomainError> {
    tx.query_row(TAG_BY_ID_SQL, params![account, entity_id], |row| {
        Ok((row.get(1)?, row.get(2)?))
    })
    .optional()
    .map_err(db)
}

/// Moves the works of one tag to another and drops the first.
fn merge_tag(tx: &Connection, account: &str, from: i64, to: i64) -> Result<(), DomainError> {
    tx.execute(MOVE_SQL, params![account, from, to])
        .map_err(db)?;
    drop_tag(tx, account, from)
}

fn drop_tag(tx: &Connection, account: &str, entity_id: i64) -> Result<(), DomainError> {
    tx.execute(UNLINK_ALL_SQL, params![account, entity_id])
        .map_err(db)?;
    tx.execute(DELETE_SQL, params![account, entity_id])
        .map_err(db)?;
    Ok(())
}

/// Stored tags and removals that the table gives another name, or none.
struct OtherNames {
    tags: Vec<(i64, Option<String>)>,
    removed: Vec<(String, String)>,
}

fn other_names(c: &Connection, account: &str) -> Result<OtherNames, DomainError> {
    let tags = c
        .prepare(TAG_NAMES_SQL)
        .map_err(db)?
        .query_map([account], |row| {
            Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
        })
        .map_err(db)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(db)?
        .into_iter()
        .filter(|(_, name)| tag_name(name) != Some(name.as_str()))
        .map(|(id, name)| (id, tag_name(&name).map(str::to_owned)))
        .collect();
    let removed = c
        .prepare(REMOVED_NAMES_SQL)
        .map_err(db)?
        .query_map([account], |row| row.get::<_, String>(0))
        .map_err(db)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(db)?
        .into_iter()
        .filter_map(|old| {
            let new = fold(tag_name(&old)?);
            (new != old).then_some((old, new))
        })
        .collect();
    Ok(OtherNames { tags, removed })
}

/// LIB-B73: database only, no NFO rewrite; nothing to do writes nothing.
pub(super) fn merge_tag_names(
    store: &SqliteTransferStore,
    account: &str,
) -> Result<u64, DomainError> {
    let (read_account, write_account) = (account.to_owned(), account.to_owned());
    let found = store.call_search_read(move |c| other_names(c, &read_account))?;
    if found.tags.is_empty() && found.removed.is_empty() {
        return Ok(0);
    }
    store.call_search_background(move |conn| {
        let account = write_account;
        let tx = conn.transaction().map_err(db)?;
        let found = other_names(&tx, &account)?;
        for (entity_id, name) in &found.tags {
            let Some(name) = name else {
                drop_tag(&tx, &account, *entity_id)?;
                continue;
            };
            let folded = fold(name);
            match tag_by_fold(&tx, &account, &folded)? {
                Some((target, _)) if target != *entity_id => {
                    merge_tag(&tx, &account, *entity_id, target)?
                }
                _ => {
                    tx.execute(RENAME_SQL, params![account, entity_id, name, folded])
                        .map_err(db)?;
                }
            }
        }
        for (old, new) in &found.removed {
            tx.execute(REMOVED_RENAME_SQL, params![account, old, new])
                .map_err(db)?;
        }
        tx.commit().map_err(db)?;
        Ok((found.tags.len() + found.removed.len()) as u64)
    })
}

pub(super) fn tag_rename(
    store: &SqliteTransferStore,
    account: &str,
    entity_id: i64,
    name: &str,
    confirm_merge: bool,
    now: i64,
) -> Result<TagRenameResult, DomainError> {
    let account = account.to_owned();
    let name = name.trim().to_owned();
    let folded = fold(&name);
    if folded.is_empty() || name.chars().count() > 80 {
        return Err(DomainError::InvalidInput);
    }
    store.call_search(move |conn| {
        let tx = conn.transaction().map_err(db)?;
        let Some((current_name, current_folded)) = tag_by_fold_by_id(&tx, &account, entity_id)?
        else {
            return Err(DomainError::DriveNotFound);
        };
        let folders = affected_folders(&tx, &account, entity_id)?;
        if folded == current_folded {
            if name != current_name {
                for folder in &folders {
                    tx.execute(TOMBSTONE_CLEAR_SQL, params![account, folder, folded])
                        .map_err(db)?;
                }
                tx.execute(RENAME_SQL, params![account, entity_id, name, folded])
                    .map_err(db)?;
            }
            let op_ids = schedule_rewrites(&tx, &account, &folders, now)?;
            tx.commit().map_err(db)?;
            return Ok(TagRenameResult::Renamed {
                affected_works: folders.len() as u64,
                op_ids,
            });
        }
        if let Some((target_id, target_name)) = tag_by_fold(&tx, &account, &folded)? {
            let target_work_count: i64 = tx
                .query_row(VISIBLE_TAG_WORKS_SQL, params![account, target_id], |row| {
                    row.get(0)
                })
                .map_err(db)?;
            if !confirm_merge {
                tx.commit().map_err(db)?;
                return Ok(TagRenameResult::MergeRequired(TagMergeRequired {
                    target_entity_id: target_id,
                    target_name,
                    target_work_count: target_work_count.max(0) as u64,
                }));
            }
            merge_tag(&tx, &account, entity_id, target_id)?;
            for folder in &folders {
                tx.execute(TOMBSTONE_CLEAR_SQL, params![account, folder, folded])
                    .map_err(db)?;
            }
            let op_ids = schedule_rewrites(&tx, &account, &folders, now)?;
            tx.commit().map_err(db)?;
            return Ok(TagRenameResult::Merged {
                target_entity_id: target_id,
                target_name,
                affected_works: folders.len() as u64,
                op_ids,
            });
        }
        tx.execute(RENAME_SQL, params![account, entity_id, name, folded])
            .map_err(db)?;
        for folder in &folders {
            tx.execute(TOMBSTONE_CLEAR_SQL, params![account, folder, folded])
                .map_err(db)?;
        }
        let op_ids = schedule_rewrites(&tx, &account, &folders, now)?;
        tx.commit().map_err(db)?;
        Ok(TagRenameResult::Renamed {
            affected_works: folders.len() as u64,
            op_ids,
        })
    })
}

pub(super) fn tag_delete(
    store: &SqliteTransferStore,
    account: &str,
    entity_id: i64,
    now: i64,
) -> Result<TagDeleteResult, DomainError> {
    let account = account.to_owned();
    store.call_search(move |conn| {
        let tx = conn.transaction().map_err(db)?;
        let Some((_, folded)) = tag_by_fold_by_id(&tx, &account, entity_id)? else {
            return Err(DomainError::DriveNotFound);
        };
        let folders = affected_folders(&tx, &account, entity_id)?;
        for folder in &folders {
            tx.execute(TOMBSTONE_ADD_SQL, params![account, folder, folded, now])
                .map_err(db)?;
        }
        tx.execute(UNLINK_ALL_SQL, params![account, entity_id])
            .map_err(db)?;
        tx.execute(DELETE_SQL, params![account, entity_id])
            .map_err(db)?;
        let op_ids = schedule_rewrites(&tx, &account, &folders, now)?;
        tx.commit().map_err(db)?;
        Ok(TagDeleteResult {
            affected_works: folders.len() as u64,
            op_ids,
        })
    })
}

#[cfg(test)]
mod tests {
    use super::nfo_op_id;

    #[test]
    fn nfo_op_id_keeps_shape_and_coalesces_same_folder_and_timestamp() {
        let first = nfo_op_id("folder-a", 1_700_000_000_000);
        assert_eq!(first, nfo_op_id("folder-a", 1_700_000_000_000));
        assert_ne!(first, nfo_op_id("folder-b", 1_700_000_000_000));
        assert_eq!(first.len(), 34);
        assert!(first.starts_with("nfo-"));
        assert!(
            first[4..20]
                .bytes()
                .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
        );
        assert_eq!(&first[20..], "-1700000000000");
    }
}
