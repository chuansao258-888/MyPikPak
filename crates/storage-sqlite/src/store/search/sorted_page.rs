use std::cmp::Ordering;

use mypikpak_core::search::{escape_like_pattern, ports::IndexedRow, sort_key_to_drive_entry};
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
        RawEntryRow, build_query_sql, candidate_rowids_json, collect_candidate_rowids,
        exclude_generations_clause, execute_page_query, generation_is_live, raw_to_indexed,
    },
    rows::{ROW_COLUMNS, filter_clause, kind_from, newest_first_key, storage_error},
};

pub(super) type SortedPageResult = (Vec<IndexedRow>, bool);

pub(super) fn raw_to_drive_entry(raw: &RawEntryRow) -> Result<DriveEntry, DomainError> {
    Ok(DriveEntry {
        width: raw.width,
        height: raw.height,
        id: EntryId(raw.entry_id.clone()),
        name: raw.display_name.clone(),
        kind: kind_from(&raw.entry_kind)?,
        category: category_from(&raw.category).map_err(|_| storage_error())?,
        size_bytes: raw.size_bytes.map(|value| value.max(0) as u64),
        content_hash: raw.content_hash.clone(),
        modified_at: raw.modified_at_ms.map(format_rfc3339_utc_ms),
        created_at: raw.created_at_ms.map(format_rfc3339_utc_ms),
        starred: raw.starred != 0,
    })
}

/// FB-09b: the bounded candidate list drives the join so every row is fetched
/// by rowid primary key. A literal `rowid IN (...)` list made SQLite scan the
/// whole `(account_scope, generation)` range and test the list per row.
pub(super) fn build_bounded_candidates_sql(
    exclude_generations: &[i64],
    filter: Option<SearchFilter>,
) -> String {
    let exclude_clause = exclude_generations_clause(exclude_generations);
    let filter_sql = filter.map_or(String::new(), |value| filter_clause(value).to_owned());
    format!(
        "SELECT {ROW_COLUMNS} FROM json_each(?4) AS candidate_rowids
         CROSS JOIN search_index_entries
         ON search_index_entries.rowid = candidate_rowids.value
         WHERE account_scope = ?1 AND generation = ?2
           {exclude_clause}
           AND folded_name LIKE '%' || ?3 || '%' ESCAPE '\\'
           {filter_sql}"
    )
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
    let sql = build_bounded_candidates_sql(exclude_generations, filter);
    let candidate_json = candidate_rowids_json(candidate_rowids);
    let mut statement = conn.prepare(&sql).map_err(|_| storage_error())?;
    let rows = statement
        .query_map(
            params![account, generation, escaped_pattern, candidate_json],
            RawEntryRow::from_row,
        )
        .map_err(|_| storage_error())?;
    rows.collect::<Result<Vec<_>, _>>()
        .map_err(|_| storage_error())
}

/// SRC-B07a: the single order one query pages every generation in. Two orders
/// may never be mixed inside one query: the merge of a user-sorted prefix and a
/// newest-first prefix is not a prefix of any order, so hits go missing on one
/// page and repeat on the next.
#[derive(Clone, Copy, PartialEq, Eq)]
enum PageOrder {
    /// Complete bounded candidate set, ordered by the caller's sort.
    UserSort,
    /// SQLite keyset order: `COALESCE(modified_at, -1) DESC, entry_id ASC`.
    NewestFirst,
}

/// One generation's candidate facts, read before any generation is paged.
struct GenerationPlan {
    live: bool,
    candidate_rowids: Option<Vec<i64>>,
}

impl GenerationPlan {
    fn read(
        conn: &rusqlite::Connection,
        account: &str,
        generation: i64,
        folded_keyword: &str,
        escaped_pattern: &str,
    ) -> Result<Self, DomainError> {
        if !generation_is_live(conn, account, generation)? {
            return Ok(Self {
                live: false,
                candidate_rowids: None,
            });
        }
        Ok(Self {
            live: true,
            candidate_rowids: collect_candidate_rowids(
                conn,
                account,
                generation,
                folded_keyword,
                escaped_pattern,
            )?,
        })
    }

    /// A generation that returns no rows cannot influence the query's order.
    fn contributes(&self) -> bool {
        self.live && !self.candidate_rowids.as_ref().is_some_and(Vec::is_empty)
    }

    /// True when this generation cannot be paged completely in the user's sort:
    /// no candidate set, or a candidate set over the bounded limit.
    fn degrades(&self, sort: SearchSortSpec) -> bool {
        self.contributes() && (self.candidate_rowids.is_none() || sort.is_sql_default())
    }

    fn sort_applied(&self, order: PageOrder) -> bool {
        match order {
            PageOrder::UserSort => true,
            PageOrder::NewestFirst => !self.live || self.candidate_rowids.is_some(),
        }
    }
}

fn hydrate_rows(
    conn: &rusqlite::Connection,
    account: &str,
    generation: i64,
    raw_rows: Vec<RawEntryRow>,
) -> Result<Vec<IndexedRow>, DomainError> {
    let parent_ids: Vec<Option<String>> =
        raw_rows.iter().map(|row| row.parent_id.clone()).collect();
    let labels = resolve_location_labels(conn, account, generation, &parent_ids)?;
    raw_rows
        .into_iter()
        .zip(labels)
        .map(|(raw, location_label)| raw_to_indexed(raw, location_label))
        .collect()
}

#[allow(clippy::too_many_arguments)]
fn page_in_order(
    conn: &rusqlite::Connection,
    account: &str,
    generation: i64,
    plan: &GenerationPlan,
    exclude_generations: &[i64],
    escaped_pattern: &str,
    filter: Option<SearchFilter>,
    sort: SearchSortSpec,
    after: Option<&SearchSortKey>,
    limit: u64,
    order: PageOrder,
) -> Result<Vec<IndexedRow>, DomainError> {
    if !plan.contributes() {
        return Ok(Vec::new());
    }
    if order == PageOrder::NewestFirst {
        let limit_i64 = i64::try_from(limit).map_err(|_| storage_error())?;
        let sql_after = after.map(|key| (key.modified_at_ms.unwrap_or(-1), key.entry_id.as_str()));
        let sql = build_query_sql(
            plan.candidate_rowids.as_deref(),
            exclude_generations,
            filter,
            sql_after.is_some(),
        );
        let raw_rows = execute_page_query(
            conn,
            &sql,
            account,
            generation,
            escaped_pattern,
            sql_after,
            limit_i64,
            plan.candidate_rowids.as_deref(),
        )?;
        return hydrate_rows(conn, account, generation, raw_rows);
    }

    let Some(rowids) = plan.candidate_rowids.as_deref() else {
        return Err(storage_error());
    };
    let raw_rows = load_bounded_candidates(
        conn,
        account,
        generation,
        rowids,
        exclude_generations,
        escaped_pattern,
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
    hydrate_rows(conn, account, generation, page_raw)
}

fn indexed_category_rank(category: mypikpak_domain::drive::EntryCategory) -> u8 {
    use mypikpak_domain::drive::EntryCategory;
    match category {
        EntryCategory::Folder => 0,
        EntryCategory::Video => 1,
        EntryCategory::Image => 2,
        EntryCategory::Audio => 3,
        EntryCategory::Doc => 4,
        EntryCategory::Archive => 5,
        EntryCategory::Other => 6,
    }
}

fn compare_indexed(left: &IndexedRow, right: &IndexedRow, sort: SearchSortSpec) -> Ordering {
    use mypikpak_domain::drive::{EntryKind, SortDirection, SortField};
    let folder_order = if sort.folders_first {
        match (left.entry_kind, right.entry_kind) {
            (EntryKind::Folder, EntryKind::File) => Ordering::Less,
            (EntryKind::File, EntryKind::Folder) => Ordering::Greater,
            _ => Ordering::Equal,
        }
    } else {
        Ordering::Equal
    };
    if folder_order != Ordering::Equal {
        return folder_order;
    }
    let field_order = match sort.field {
        SortField::Name => mypikpak_domain::drive_sort::natural_case_insensitive_cmp(
            &left.display_name,
            &right.display_name,
        ),
        SortField::ModifiedAt => left.modified_at_ms.cmp(&right.modified_at_ms),
        SortField::SizeBytes => left.size_bytes.cmp(&right.size_bytes),
    };
    let field_order = if sort.direction == SortDirection::Asc {
        field_order
    } else {
        field_order.reverse()
    };
    field_order
        .then_with(|| {
            indexed_category_rank(left.category).cmp(&indexed_category_rank(right.category))
        })
        .then_with(|| {
            mypikpak_domain::drive_sort::natural_case_insensitive_cmp(
                &left.display_name,
                &right.display_name,
            )
        })
        .then_with(|| left.entry_id.cmp(&right.entry_id))
}

fn merge_in_order(rows: &mut [IndexedRow], sort: SearchSortSpec, order: PageOrder) {
    match order {
        PageOrder::UserSort => rows.sort_by(|a, b| compare_indexed(a, b, sort)),
        PageOrder::NewestFirst => {
            rows.sort_by(|a, b| newest_first_key(a).cmp(&newest_first_key(b)))
        }
    }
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
) -> Result<SortedPageResult, DomainError> {
    let escaped_pattern = escape_like_pattern(folded_keyword);
    let plan = GenerationPlan::read(conn, account, generation, folded_keyword, &escaped_pattern)?;
    let order = if plan.degrades(sort) {
        PageOrder::NewestFirst
    } else {
        PageOrder::UserSort
    };
    let rows = page_in_order(
        conn,
        account,
        generation,
        &plan,
        exclude_generations,
        &escaped_pattern,
        filter,
        sort,
        after,
        limit,
        order,
    )?;
    Ok((rows, plan.sort_applied(order)))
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
    ) -> Result<SortedPageResult, DomainError> {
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
            let escaped_pattern = escape_like_pattern(&folded);
            let mut plans = Vec::with_capacity(generations.len());
            for &generation in &generations {
                plans.push(GenerationPlan::read(
                    conn,
                    &account,
                    generation,
                    &folded,
                    &escaped_pattern,
                )?);
            }
            // SRC-B07a: the effective order is decided for the whole query
            // before any generation is paged, then every generation uses that
            // order, the same `after` interpretation and the same limit.
            let order = if plans.iter().any(|plan| plan.degrades(sort)) {
                PageOrder::NewestFirst
            } else {
                PageOrder::UserSort
            };
            let sort_applied = plans.iter().all(|plan| plan.sort_applied(order));
            let mut merged = Vec::new();
            for (idx, (&generation, plan)) in generations.iter().zip(&plans).enumerate() {
                merged.extend(page_in_order(
                    conn,
                    &account,
                    generation,
                    plan,
                    &generations[..idx],
                    &escaped_pattern,
                    filter,
                    sort,
                    after.as_ref(),
                    limit,
                    order,
                )?);
            }
            merge_in_order(&mut merged, sort, order);
            merged.truncate(limit as usize);
            Ok((merged, sort_applied))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{GenerationPlan, PageOrder, build_bounded_candidates_sql, page_in_order};
    use crate::store::search::{assert_bounded_rowid_lookup_plan, explain_query_plan};
    use mypikpak_domain::error::DomainError;

    /// FB-09b / STU-B02: the UserSort bounded path (UI default sort has
    /// `folders_first = true`) must fetch the candidate rowids by primary key
    /// instead of scanning the whole generation range per search.
    #[test]
    fn bounded_candidates_sql_loops_json_list_and_probes_rowid_pk() {
        let mut conn = rusqlite::Connection::open_in_memory().unwrap();
        crate::migrations::apply(&mut conn, crate::migrations::MIGRATIONS).unwrap();
        let joined = explain_query_plan(
            &conn,
            &build_bounded_candidates_sql(&[], None),
            rusqlite::params!["acc", 1i64, "ab", "[1,2,3]"],
        );
        assert_bounded_rowid_lookup_plan(&joined);
    }

    #[test]
    fn sorted_page_rejects_user_sort_without_bounded_candidates() {
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        let plan = GenerationPlan {
            live: true,
            candidate_rowids: None,
        };
        let error = page_in_order(
            &conn,
            "a",
            1,
            &plan,
            &[],
            "kw",
            None,
            mypikpak_domain::search::SearchSortSpec::default(),
            None,
            10,
            PageOrder::UserSort,
        )
        .unwrap_err();
        assert_eq!(error, DomainError::StorageFailed);
    }
}
