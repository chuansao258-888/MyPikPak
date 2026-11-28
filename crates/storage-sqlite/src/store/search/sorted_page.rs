use std::cmp::Ordering;

use mypikpak_core::search::{escape_like_pattern, ports::IndexedRow};
use mypikpak_domain::{
    drive::{DriveEntry, EntryId},
    drive_sort::compare_entries,
    error::DomainError,
    search::{SearchFilter, SearchSortKey, SearchSortSpec},
    time::format_rfc3339_utc_ms,
};
use rusqlite::params;

use crate::store::{SqliteTransferStore, category_from};

use super::{
    labels::resolve_location_labels,
    query::{
        RawEntryRow, build_query_sql, collect_candidate_rowids, exclude_generations_clause,
        execute_page_query, generation_is_live, raw_to_indexed,
    },
    rows::{ROW_COLUMNS, filter_clause, kind_from, storage_error},
};

pub(super) fn raw_to_drive_entry(raw: &RawEntryRow) -> Result<DriveEntry, DomainError> {
    Ok(DriveEntry {
        id: EntryId(raw.entry_id.clone()),
        name: raw.display_name.clone(),
        kind: kind_from(&raw.entry_kind)?,
        category: category_from(&raw.category).map_err(|_| storage_error())?,
        size_bytes: raw.size_bytes.map(|value| value.max(0) as u64),
        modified_at: raw.modified_at_ms.map(format_rfc3339_utc_ms),
        created_at: raw.created_at_ms.map(format_rfc3339_utc_ms),
        starred: raw.starred != 0,
    })
}

fn sort_key_to_drive_entry(key: &SearchSortKey) -> DriveEntry {
    DriveEntry {
        id: EntryId(key.entry_id.clone()),
        name: key.name.clone(),
        kind: key.kind,
        category: key.category,
        size_bytes: key.size_bytes,
        modified_at: key.modified_at_ms.map(format_rfc3339_utc_ms),
        created_at: None,
        starred: false,
    }
}

fn indexed_to_drive_entry(row: &IndexedRow) -> DriveEntry {
    DriveEntry {
        id: EntryId(row.entry_id.clone()),
        name: row.display_name.clone(),
        kind: row.entry_kind,
        category: row.category,
        size_bytes: row.size_bytes,
        modified_at: row.modified_at_ms.map(format_rfc3339_utc_ms),
        created_at: None,
        starred: row.starred,
    }
}

fn load_bounded_candidates(
    conn: &rusqlite::Connection,
    account: &str,
    generation: i64,
    candidate_rowids: &[i64],
    exclude_generations: &[i64],
    escaped_pattern: &str,
    filter: Option<SearchFilter>,
) -> Result<Vec<RawEntryRow>, DomainError> {
    let joined_rowids = candidate_rowids
        .iter()
        .map(i64::to_string)
        .collect::<Vec<_>>()
        .join(",");
    let exclude_clause = exclude_generations_clause(exclude_generations);
    let filter_sql = filter.map_or(String::new(), |value| filter_clause(value).to_owned());
    let sql = format!(
        "SELECT {ROW_COLUMNS} FROM search_index_entries
         WHERE account_scope = ?1 AND generation = ?2
           AND rowid IN ({joined_rowids})
           {exclude_clause}
           AND folded_name LIKE '%' || ?3 || '%' ESCAPE '\\'
           {filter_sql}"
    );
    let mut statement = conn.prepare(&sql).map_err(|_| storage_error())?;
    let rows = statement
        .query_map(
            params![account, generation, escaped_pattern],
            RawEntryRow::from_row,
        )
        .map_err(|_| storage_error())?;
    rows.collect::<Result<Vec<_>, _>>()
        .map_err(|_| storage_error())
}

#[allow(clippy::too_many_arguments)]
fn search_query_page_sorted(
    conn: &rusqlite::Connection,
    account: &str,
    generation: i64,
    exclude_generations: &[i64],
    folded_keyword: &str,
    filter: Option<SearchFilter>,
    sort: SearchSortSpec,
    after: Option<&SearchSortKey>,
    limit: u64,
) -> Result<(Vec<IndexedRow>, bool), DomainError> {
    let limit_i64 = i64::try_from(limit).map_err(|_| storage_error())?;
    if !generation_is_live(conn, account, generation)? {
        return Ok((Vec::new(), true));
    }
    let escaped_pattern = escape_like_pattern(folded_keyword);
    let candidate_rowids =
        collect_candidate_rowids(conn, account, generation, folded_keyword, &escaped_pattern)?;
    if let Some(rowids) = candidate_rowids.as_ref()
        && rowids.is_empty()
    {
        return Ok((Vec::new(), true));
    }

    if candidate_rowids.is_none() || sort.is_sql_default() {
        let sort_applied = candidate_rowids.is_some();
        let sql_after = after.map(|key| (key.modified_at_ms.unwrap_or(-1), key.entry_id.as_str()));
        let sql = build_query_sql(
            candidate_rowids.as_deref(),
            exclude_generations,
            filter,
            sql_after.is_some(),
        );
        let raw_rows = execute_page_query(
            conn,
            &sql,
            account,
            generation,
            &escaped_pattern,
            sql_after,
            limit_i64,
        )?;
        let parent_ids: Vec<Option<String>> =
            raw_rows.iter().map(|row| row.parent_id.clone()).collect();
        let labels = resolve_location_labels(conn, account, generation, &parent_ids)?;
        let mut out = Vec::with_capacity(raw_rows.len());
        for (raw, location_label) in raw_rows.into_iter().zip(labels) {
            out.push(raw_to_indexed(raw, location_label)?);
        }
        return Ok((out, sort_applied));
    }

    let rowids = candidate_rowids.expect("checked is_some above");
    let raw_rows = load_bounded_candidates(
        conn,
        account,
        generation,
        &rowids,
        exclude_generations,
        &escaped_pattern,
        filter,
    )?;

    let mut pairs: Vec<(RawEntryRow, DriveEntry)> = Vec::with_capacity(raw_rows.len());
    for raw in raw_rows {
        let entry = raw_to_drive_entry(&raw)?;
        pairs.push((raw, entry));
    }
    pairs.sort_by(|left, right| {
        compare_entries(
            &left.1,
            &right.1,
            sort.field,
            sort.direction,
            sort.folders_first,
        )
    });

    let after_entry = after.map(sort_key_to_drive_entry);
    let page_raw: Vec<RawEntryRow> = pairs
        .into_iter()
        .filter(|(_, entry)| match &after_entry {
            Some(after_ref) => {
                compare_entries(
                    entry,
                    after_ref,
                    sort.field,
                    sort.direction,
                    sort.folders_first,
                ) == Ordering::Greater
            }
            None => true,
        })
        .take(limit as usize)
        .map(|(raw, _)| raw)
        .collect();

    let parent_ids: Vec<Option<String>> =
        page_raw.iter().map(|row| row.parent_id.clone()).collect();
    let labels = resolve_location_labels(conn, account, generation, &parent_ids)?;
    let mut out = Vec::with_capacity(page_raw.len());
    for (raw, location_label) in page_raw.into_iter().zip(labels) {
        out.push(raw_to_indexed(raw, location_label)?);
    }
    Ok((out, true))
}

impl SqliteTransferStore {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn store_query_generations_sorted(
        &self,
        account: &str,
        generations: &[i64],
        folded_keyword: &str,
        filter: Option<SearchFilter>,
        sort: SearchSortSpec,
        after: Option<&SearchSortKey>,
        limit: u64,
    ) -> Result<(Vec<IndexedRow>, bool), DomainError> {
        if generations.is_empty() {
            return Ok((Vec::new(), true));
        }
        let account = account.to_owned();
        let generations = generations.to_vec();
        let folded = folded_keyword.to_owned();
        let after = after.cloned();
        self.call_search_read(move |conn| {
            if generations.len() == 1 {
                return search_query_page_sorted(
                    conn,
                    &account,
                    generations[0],
                    &[],
                    &folded,
                    filter,
                    sort,
                    after.as_ref(),
                    limit,
                );
            }
            let mut merged = Vec::new();
            let mut all_sorted = true;
            for (idx, &generation) in generations.iter().enumerate() {
                let (rows, sort_applied) = search_query_page_sorted(
                    conn,
                    &account,
                    generation,
                    &generations[..idx],
                    &folded,
                    filter,
                    sort,
                    after.as_ref(),
                    limit,
                )?;
                all_sorted &= sort_applied;
                merged.extend(rows);
            }
            if all_sorted {
                merged.sort_by(|a, b| {
                    compare_entries(
                        &indexed_to_drive_entry(a),
                        &indexed_to_drive_entry(b),
                        sort.field,
                        sort.direction,
                        sort.folders_first,
                    )
                });
            } else {
                merged.sort_by(|a, b| {
                    b.modified_at_ms
                        .unwrap_or(-1)
                        .cmp(&a.modified_at_ms.unwrap_or(-1))
                        .then_with(|| a.entry_id.cmp(&b.entry_id))
                });
            }
            merged.truncate(limit as usize);
            Ok((merged, all_sorted))
        })
    }
}
