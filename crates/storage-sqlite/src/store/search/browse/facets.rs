use super::super::{
    query::{RawEntryRow, raw_to_indexed, selected_generation},
    rows::{ROW_COLUMNS, storage_error},
};
use crate::store::{FACET_NAME_COLLATION, SqliteTransferStore};
use mypikpak_core::search::ports::{FacetPageRequest, FacetPageRows, IndexedRow};
use mypikpak_domain::{
    drive::{DriveFacet, FilterCategory, SortDirection, SortField},
    error::DomainError,
};
use rusqlite::{params, params_from_iter, types::Value};

/// Category order used by `drive_sort::compare_entries`'s tie-breaker.
const CATEGORY_RANK_SQL: &str = "CASE category \
    WHEN 'folder' THEN 0 WHEN 'video' THEN 1 WHEN 'image' THEN 2 \
    WHEN 'audio' THEN 3 WHEN 'doc' THEN 4 WHEN 'archive' THEN 5 ELSE 6 END";

impl SqliteTransferStore {
    pub(in crate::store::search) fn store_facet_entries(
        &self,
        account: &str,
        facet: mypikpak_domain::drive::DriveFacet,
        created_after_ms: Option<i64>,
    ) -> Result<Vec<IndexedRow>, DomainError> {
        let account = account.to_owned();
        self.call_search_read(move |conn| {
            let Some(generation) = selected_generation(conn, &account)? else {
                return Ok(Vec::new());
            };
            let predicate = match facet {
                mypikpak_domain::drive::DriveFacet::Starred => "starred = 1",
                // BRW-B20a: Recent lists what was added, not its contents —
                // a row is hidden when its parent is itself in the window.
                mypikpak_domain::drive::DriveFacet::Recent => {
                    "created_at >= ?3 AND NOT EXISTS (SELECT 1 FROM search_index_entries p WHERE p.account_scope = e.account_scope AND p.generation = e.generation AND p.entry_id = e.parent_id AND p.created_at >= ?3)"
                }
            };
            let sql = format!(
                "SELECT {ROW_COLUMNS} FROM search_index_entries e WHERE account_scope=?1 AND generation=?2 AND {predicate}"
            );
            let mut statement = conn.prepare(&sql).map_err(|_| storage_error())?;
            let raw = match facet {
                mypikpak_domain::drive::DriveFacet::Starred => {
                    statement.query_map(params![account, generation], RawEntryRow::from_row)
                }
                mypikpak_domain::drive::DriveFacet::Recent => statement.query_map(
                    params![account, generation, created_after_ms.unwrap_or(i64::MIN)],
                    RawEntryRow::from_row,
                ),
            }
            .map_err(|_| storage_error())?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|_| storage_error())?;
            raw.into_iter()
                .map(|row| raw_to_indexed(row, Default::default()))
                .collect()
        })
    }

    /// BRW-B17: one bounded facet page computed in SQL. The `ORDER BY` is the
    /// exact `drive_sort::compare_entries(..., folders_first = true)` order:
    /// folders first, primary key + direction, category rank, natural name,
    /// entry id. Name comparison rides [`FACET_NAME_COLLATION`].
    pub(in crate::store::search) fn store_facet_page(
        &self,
        account: &str,
        request: &FacetPageRequest,
    ) -> Result<FacetPageRows, DomainError> {
        let account = account.to_owned();
        let request = request.clone();
        self.call_search_read(move |conn| {
            let Some(generation) = selected_generation(conn, &account)? else {
                return Ok(FacetPageRows {
                    rows: Vec::new(),
                    has_more: false,
                    generation: None,
                });
            };
            if request
                .expected_generation
                .is_some_and(|expected| expected != generation)
            {
                return Err(DomainError::InvalidCursor);
            }
            let mut values = vec![Value::Text(account), Value::Integer(generation)];
            let mut predicates = vec![
                "account_scope = ?1".to_owned(),
                "generation = ?2".to_owned(),
            ];
            match request.facet {
                DriveFacet::Recent => {
                    values.push(Value::Integer(request.created_after_ms.unwrap_or(i64::MIN)));
                    // BRW-B20a: roots only — hide rows whose parent is itself
                    // in the Recent window (same cutoff placeholder).
                    let cutoff = values.len();
                    predicates.push(format!(
                        "created_at >= ?{cutoff} AND NOT EXISTS (SELECT 1 FROM search_index_entries p WHERE p.account_scope = e.account_scope AND p.generation = e.generation AND p.entry_id = e.parent_id AND p.created_at >= ?{cutoff})"
                    ));
                }
                DriveFacet::Starred => predicates.push("starred = 1".to_owned()),
            }
            match request.filter_category {
                FilterCategory::All => {}
                FilterCategory::Folder => predicates.push("entry_kind = 'folder'".to_owned()),
                FilterCategory::File => predicates.push("entry_kind = 'file'".to_owned()),
                FilterCategory::Video => predicates.push("category = 'video'".to_owned()),
            }
            let direction = match request.sort_direction {
                SortDirection::Asc => "ASC",
                SortDirection::Desc => "DESC",
            };
            // Rust `Option` orders `None < Some`, so ASC puts nulls first and
            // DESC (the reversed comparison) puts them last.
            let nulls = match request.sort_direction {
                SortDirection::Asc => "FIRST",
                SortDirection::Desc => "LAST",
            };
            let primary = match request.sort_field {
                SortField::Name => {
                    format!("display_name COLLATE {FACET_NAME_COLLATION} {direction}")
                }
                SortField::ModifiedAt => format!("modified_at {direction} NULLS {nulls}"),
                SortField::SizeBytes => format!("size_bytes {direction} NULLS {nulls}"),
            };
            let limit_placeholder = values.len() + 1;
            let offset_placeholder = values.len() + 2;
            let sql = format!(
                "SELECT {ROW_COLUMNS} FROM search_index_entries e
                 WHERE {predicates}
                 ORDER BY (entry_kind = 'file') ASC, {primary}, \
                          {CATEGORY_RANK_SQL} ASC, \
                          display_name COLLATE {FACET_NAME_COLLATION} ASC, entry_id ASC
                 LIMIT ?{limit_placeholder} OFFSET ?{offset_placeholder}",
                predicates = predicates.join(" AND "),
            );
            let limit = request.limit;
            values.push(Value::Integer(
                i64::try_from(limit.saturating_add(1)).unwrap_or(i64::MAX),
            ));
            values.push(Value::Integer(
                i64::try_from(request.offset).unwrap_or(i64::MAX),
            ));
            let mut statement = conn.prepare(&sql).map_err(|_| storage_error())?;
            let mut rows: Vec<IndexedRow> = statement
                .query_map(params_from_iter(values), RawEntryRow::from_row)
                .map_err(|_| storage_error())?
                .map(|raw| {
                    raw.map_err(|_| storage_error())
                        .and_then(|raw| raw_to_indexed(raw, Default::default()))
                })
                .collect::<Result<_, _>>()?;
            let has_more = rows.len() > limit;
            rows.truncate(limit);
            Ok(FacetPageRows {
                rows,
                has_more,
                generation: Some(generation),
            })
        })
    }
}
