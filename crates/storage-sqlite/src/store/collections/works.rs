use super::{SqliteTransferStore, fail};
use mypikpak_core::collections::works::{
    SUMMARY_CHILD_LIMIT, WorkCoverage, WorkRead, WorkStore, is_cover_image,
};
use mypikpak_domain::{
    drive::{DriveEntry, EntryCategory, EntryId, EntryKind},
    error::DomainError,
    time::format_rfc3339_utc_ms,
};
use rusqlite::{Connection, OptionalExtension, params};

// BE-R2: use the parent range and sort its children instead of scanning the generation.
const SUMMARY_CHILDREN_SQL: &str = "SELECT entry_id, display_name, category, size_bytes, width, height, modified_at, entry_kind FROM search_index_entries INDEXED BY idx_search_entries_parent WHERE account_scope=?1 AND generation=?2 AND parent_id=?3 ORDER BY entry_id LIMIT 201";
const DETAIL_CHILDREN_SQL: &str = "SELECT entry_id, display_name, category, size_bytes, width, height, modified_at, entry_kind FROM search_index_entries INDEXED BY idx_search_entries_parent WHERE account_scope=?1 AND generation=?2 AND parent_id=?3";
const WORK_COLLECTIONS_FOR_ENTRY_SQL: &str = "SELECT collection_id FROM local_collection_items WHERE account_scope = ?1 AND entry_id = ?2 ORDER BY collection_id";

fn category(value: &str) -> Result<EntryCategory, DomainError> {
    match value {
        "folder" => Ok(EntryCategory::Folder),
        "video" => Ok(EntryCategory::Video),
        "image" => Ok(EntryCategory::Image),
        "audio" => Ok(EntryCategory::Audio),
        "doc" => Ok(EntryCategory::Doc),
        "archive" => Ok(EntryCategory::Archive),
        "other" => Ok(EntryCategory::Other),
        _ => Err(DomainError::StorageFailed),
    }
}

fn entry(row: &rusqlite::Row<'_>) -> rusqlite::Result<DriveEntry> {
    let kind = if row.get::<_, String>(7)? == "folder" {
        EntryKind::Folder
    } else {
        EntryKind::File
    };
    Ok(DriveEntry {
        width: row.get(4)?,
        height: row.get(5)?,
        id: EntryId(row.get(0)?),
        name: row.get(1)?,
        kind,
        category: category(&row.get::<_, String>(2)?).map_err(|_| rusqlite::Error::InvalidQuery)?,
        size_bytes: row
            .get::<_, Option<i64>>(3)?
            .map(|value| value.max(0) as u64),
        content_hash: None,
        modified_at: row.get::<_, Option<i64>>(6)?.map(format_rfc3339_utc_ms),
        created_at: None,
        starred: false,
    })
}

/// The one write of `local_work_covers`: 设为封面 and a write that replaced the
/// cover of a work (LC-80).
pub(in crate::store) fn save_manual_cover(
    conn: &Connection,
    account: &str,
    folder_id: &str,
    image_id: &str,
) -> Result<(), DomainError> {
    conn.execute(
        "INSERT INTO local_work_covers(account_scope,folder_id,image_entry_id,updated_at) VALUES(?1,?2,?3,?4) ON CONFLICT(account_scope,folder_id) DO UPDATE SET image_entry_id=excluded.image_entry_id,updated_at=excluded.updated_at",
        params![account, folder_id, image_id, crate::store::now_ms() as i64],
    )
    .map(|_| ())
    .map_err(fail)
}

impl SqliteTransferStore {
    #[doc(hidden)]
    pub fn work_summary_query_for_test() -> &'static str {
        SUMMARY_CHILDREN_SQL
    }
}

impl WorkStore for SqliteTransferStore {
    fn read_works(
        &self,
        account: &str,
        folder_ids: &[String],
        detail: bool,
    ) -> Result<Vec<WorkRead>, DomainError> {
        let account = account.to_owned();
        let ids = folder_ids.to_vec();
        self.call_search_read(move |conn| {
            let tx = conn.unchecked_transaction().map_err(fail)?;
            let generation: Option<i64> = tx
                .query_row(
                    "SELECT generation FROM search_index_generations WHERE account_scope=?1 AND state IN ('active','building') ORDER BY CASE state WHEN 'active' THEN 0 ELSE 1 END,generation DESC LIMIT 1",
                    params![account],
                    |row| row.get(0),
                )
                .optional()
                .map_err(fail)?;
            let Some(generation) = generation else {
                return Ok(ids
                    .iter()
                    .map(|folder_id| WorkRead {
                        folder_id: folder_id.clone(),
                        folder_name: String::new(),
                        coverage: WorkCoverage::None,
                        children: Vec::new(),
                        manual_cover: None,
                        manual_cover_outside_sample: None,
                        also_in: Vec::new(),
                        truncated: false,
                    })
                    .collect());
            };
            let mut out = Vec::with_capacity(ids.len());
            {
                let mut parent_stmt = tx
                    .prepare("SELECT display_name FROM search_index_entries WHERE account_scope=?1 AND generation=?2 AND entry_id=?3 AND entry_kind='folder'")
                    .map_err(fail)?;
                let mut coverage_stmt = tx
                    .prepare("SELECT c.complete,g.coverage FROM search_folder_coverage c JOIN search_index_generations g ON g.account_scope=c.account_scope AND g.generation=c.generation WHERE c.account_scope=?1 AND c.generation=?2 AND c.parent_id=?3")
                    .map_err(fail)?;
                let mut cover_stmt = tx
                    .prepare("SELECT image_entry_id FROM local_work_covers WHERE account_scope=?1 AND folder_id=?2")
                    .map_err(fail)?;
                let mut also_stmt = tx
                    .prepare(WORK_COLLECTIONS_FOR_ENTRY_SQL)
                    .map_err(fail)?;
                let mut children_stmt = tx
                    .prepare(if detail {
                        DETAIL_CHILDREN_SQL
                    } else {
                        SUMMARY_CHILDREN_SQL
                    })
                    .map_err(fail)?;
                for folder_id in ids {
                    let folder_name = parent_stmt
                        .query_row(params![account, generation, folder_id], |row| row.get(0))
                        .optional()
                        .map_err(fail)?
                        .unwrap_or_default();
                    let coverage = coverage_stmt
                        .query_row(params![account, generation, folder_id], |row| {
                            Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
                        })
                        .optional()
                        .map_err(fail)?
                        .map(|(complete, generation_coverage)| {
                            if complete != 0 && generation_coverage == "complete" {
                                WorkCoverage::Complete
                            } else {
                                WorkCoverage::Partial
                            }
                        })
                        .unwrap_or(WorkCoverage::None);
                    let manual_cover: Option<String> = cover_stmt
                        .query_row(params![account, folder_id], |row| row.get(0))
                        .optional()
                        .map_err(fail)?;
                    let also_in = also_stmt
                        .query_map(params![account, folder_id], |row| row.get(0))
                        .map_err(fail)?
                        .collect::<Result<Vec<String>, _>>()
                        .map_err(fail)?;
                    let rows = children_stmt
                        .query_map(params![account, generation, folder_id], entry)
                        .map_err(fail)?
                        .collect::<Result<Vec<_>, _>>()
                        .map_err(fail)?;
                    let truncated = !detail && rows.len() > SUMMARY_CHILD_LIMIT;
                    let manual_cover_outside_sample = if truncated
                        && let Some(id) = &manual_cover
                        && !rows.iter().take(SUMMARY_CHILD_LIMIT).any(|row| &row.id.0 == id)
                    {
                        tx.query_row(
                            "SELECT entry_id, display_name, category, size_bytes, width, height, modified_at, entry_kind FROM search_index_entries WHERE account_scope=?1 AND generation=?2 AND parent_id=?3 AND entry_id=?4 AND entry_kind='file' AND category='image'",
                            params![account, generation, folder_id, id],
                            entry,
                        )
                        .optional()
                        .map_err(fail)?
                        .filter(is_cover_image)
                    } else {
                        None
                    };
                    let children = if detail {
                        rows
                    } else {
                        rows.into_iter()
                            .filter(|entry| entry.kind != EntryKind::Folder)
                            .collect()
                    };
                    out.push(WorkRead {
                        folder_id,
                        folder_name,
                        coverage,
                        children,
                        manual_cover,
                        manual_cover_outside_sample,
                        also_in,
                        truncated,
                    });
                }
            }
            tx.commit().map_err(fail)?;
            Ok(out)
        })
    }
    fn set_manual_cover(
        &self,
        account: &str,
        folder_id: &str,
        image_id: Option<&str>,
    ) -> Result<(), DomainError> {
        let account = account.to_owned();
        let folder_id = folder_id.to_owned();
        let image_id = image_id.map(str::to_owned);
        self.call_search(move |conn| {
            let tx = conn.transaction().map_err(fail)?;
            if let Some(image_id) = image_id {
                let child: bool = tx
                    .query_row(
                        "SELECT EXISTS(SELECT 1 FROM search_index_entries WHERE account_scope=?1 AND generation=(SELECT generation FROM search_index_generations WHERE account_scope=?1 AND state IN ('active','building') ORDER BY CASE state WHEN 'active' THEN 0 ELSE 1 END,generation DESC LIMIT 1) AND entry_id=?2 AND parent_id=?3 AND entry_kind='file' AND category='image')",
                        params![account, image_id, folder_id],
                        |row| row.get(0),
                    )
                    .map_err(fail)?;
                if !child {
                    return Err(DomainError::InvalidInput);
                }
                save_manual_cover(&tx, &account, &folder_id, &image_id)?;
            } else {
                tx.execute(
                    "DELETE FROM local_work_covers WHERE account_scope=?1 AND folder_id=?2",
                    params![account, folder_id],
                )
                .map_err(fail)?;
            }
            tx.commit().map_err(fail)
        })
    }
}
