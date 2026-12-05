//! STU-B01/B06: persisted first page of the Recent/Starred facets.
//!
//! Row data only (no URLs, grants or other secrets), keyed by account scope and
//! facet query. Removed with the account's local index (`store_clear_account`).

use rusqlite::params;

use mypikpak_domain::{
    drive::{
        DriveEntry, DriveFacet, DriveFacetQuery, EntryId, EntryKind, FilterCategory, SortDirection,
        SortField,
    },
    error::DomainError,
    time::format_rfc3339_utc_ms,
};

use crate::store::SqliteTransferStore;

use super::rows::{category_from, category_str};

fn storage_error() -> DomainError {
    DomainError::StorageFailed
}

fn kind_str(kind: EntryKind) -> &'static str {
    match kind {
        EntryKind::Folder => "folder",
        EntryKind::File => "file",
    }
}

fn kind_from(value: &str) -> Result<EntryKind, DomainError> {
    match value {
        "folder" => Ok(EntryKind::Folder),
        "file" => Ok(EntryKind::File),
        _ => Err(storage_error()),
    }
}

/// Persist no more than one bounded first page.
const MAX_SNAPSHOT_ROWS: usize = 100;

struct SnapshotRow {
    entry_id: String,
    display_name: String,
    entry_kind: &'static str,
    category: &'static str,
    size_bytes: Option<i64>,
    modified_at_ms: Option<i64>,
    created_at_ms: Option<i64>,
    starred: i64,
}

struct SnapshotKey {
    facet: &'static str,
    filter_category: &'static str,
    sort_field: &'static str,
    sort_direction: &'static str,
}

fn snapshot_key(query: &DriveFacetQuery) -> SnapshotKey {
    SnapshotKey {
        facet: match query.facet {
            DriveFacet::Recent => "recent",
            DriveFacet::Starred => "starred",
        },
        filter_category: match query.filter_category {
            FilterCategory::All => "all",
            FilterCategory::Folder => "folder",
            FilterCategory::Video => "video",
            FilterCategory::File => "file",
        },
        sort_field: match query.sort_field {
            SortField::Name => "name",
            SortField::ModifiedAt => "modifiedAt",
            SortField::SizeBytes => "sizeBytes",
        },
        sort_direction: match query.sort_direction {
            SortDirection::Asc => "asc",
            SortDirection::Desc => "desc",
        },
    }
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_millis() as i64)
        .unwrap_or(0)
}

impl SqliteTransferStore {
    pub(super) fn store_save_facet_page_snapshot(
        &self,
        account: &str,
        query: &DriveFacetQuery,
        entries: &[DriveEntry],
    ) -> Result<(), DomainError> {
        let account = account.to_owned();
        let key = snapshot_key(query);
        let updated_at = now_ms();
        let rows: Vec<SnapshotRow> = entries
            .iter()
            .take(MAX_SNAPSHOT_ROWS)
            .map(|entry| SnapshotRow {
                entry_id: entry.id.0.clone(),
                display_name: entry.name.clone(),
                entry_kind: kind_str(entry.kind),
                category: category_str(entry.category),
                size_bytes: entry
                    .size_bytes
                    .map(|value| i64::try_from(value).unwrap_or(i64::MAX)),
                modified_at_ms: mypikpak_domain::time::parse_rfc3339_utc_ms(
                    entry.modified_at.as_deref(),
                ),
                created_at_ms: mypikpak_domain::time::parse_rfc3339_utc_ms(
                    entry.created_at.as_deref(),
                ),
                starred: i64::from(entry.starred),
            })
            .collect();
        self.call_search_background(move |conn| {
            let tx = conn.transaction().map_err(|_| storage_error())?;
            tx.execute(
                "DELETE FROM drive_facet_page_snapshots
                 WHERE account_scope = ?1 AND facet = ?2 AND filter_category = ?3
                   AND sort_field = ?4 AND sort_direction = ?5",
                params![
                    account,
                    key.facet,
                    key.filter_category,
                    key.sort_field,
                    key.sort_direction,
                ],
            )
            .map_err(|_| storage_error())?;
            {
                let mut statement = tx
                    .prepare(
                        "INSERT INTO drive_facet_page_snapshots (
                           account_scope, facet, filter_category, sort_field, sort_direction,
                           position, entry_id, entry_kind, category, display_name, size_bytes,
                           modified_at, created_at, starred, updated_at
                         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)",
                    )
                    .map_err(|_| storage_error())?;
                for (position, row) in rows.iter().enumerate() {
                    statement
                        .execute(params![
                            account,
                            key.facet,
                            key.filter_category,
                            key.sort_field,
                            key.sort_direction,
                            i64::try_from(position).unwrap_or(i64::MAX),
                            row.entry_id,
                            row.entry_kind,
                            row.category,
                            row.display_name,
                            row.size_bytes,
                            row.modified_at_ms,
                            row.created_at_ms,
                            row.starred,
                            updated_at,
                        ])
                        .map_err(|_| storage_error())?;
                }
            }
            tx.commit().map_err(|_| storage_error())
        })
    }

    pub(super) fn store_load_facet_page_snapshot(
        &self,
        account: &str,
        query: &DriveFacetQuery,
    ) -> Result<Option<Vec<DriveEntry>>, DomainError> {
        let account = account.to_owned();
        let key = snapshot_key(query);
        let rows = self.call_search_read(move |conn| {
            let mut statement = conn
                .prepare(
                    "SELECT entry_id, display_name, entry_kind, category, size_bytes,
                            modified_at, created_at, starred
                     FROM drive_facet_page_snapshots
                     WHERE account_scope = ?1 AND facet = ?2 AND filter_category = ?3
                       AND sort_field = ?4 AND sort_direction = ?5
                     ORDER BY position ASC",
                )
                .map_err(|_| storage_error())?;
            let rows = statement
                .query_map(
                    params![
                        account,
                        key.facet,
                        key.filter_category,
                        key.sort_field,
                        key.sort_direction,
                    ],
                    |row| {
                        Ok((
                            row.get::<_, String>(0)?,
                            row.get::<_, String>(1)?,
                            row.get::<_, String>(2)?,
                            row.get::<_, String>(3)?,
                            row.get::<_, Option<i64>>(4)?,
                            row.get::<_, Option<i64>>(5)?,
                            row.get::<_, Option<i64>>(6)?,
                            row.get::<_, i64>(7)?,
                        ))
                    },
                )
                .map_err(|_| storage_error())?;
            rows.collect::<Result<Vec<_>, _>>()
                .map_err(|_| storage_error())
        })?;
        if rows.is_empty() {
            return Ok(None);
        }
        let entries = rows
            .into_iter()
            .map(|row| {
                let (
                    entry_id,
                    display_name,
                    entry_kind,
                    category,
                    size_bytes,
                    modified_at,
                    created_at,
                    starred,
                ) = row;
                Ok(DriveEntry {
                    width: None,
                    height: None,
                    id: EntryId(entry_id),
                    name: display_name,
                    kind: kind_from(&entry_kind)?,
                    category: category_from(&category).map_err(|_| storage_error())?,
                    size_bytes: size_bytes.map(|value| u64::try_from(value).unwrap_or_default()),
                    content_hash: None,
                    modified_at: modified_at.map(format_rfc3339_utc_ms),
                    created_at: created_at.map(format_rfc3339_utc_ms),
                    starred: starred != 0,
                })
            })
            .collect::<Result<Vec<_>, DomainError>>()?;
        Ok(Some(entries))
    }
}
