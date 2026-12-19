use mypikpak_domain::{
    drive::{DriveEntry, DriveFacet, DriveFacetQuery, DrivePage},
    drive_sort::sort_entries,
    error::DomainError,
    session::AccountScope,
};

use crate::search::{
    SearchService,
    local::cursor::{
        decode_local_facet_cursor, decode_local_recent_cursor, encode_local_facet_cursor,
        encode_local_recent_cursor,
    },
    local::rows::{filter_entries, row_to_entry},
    ports::{IndexPatch, IndexedEntry},
};

use crate::limits::LOCAL_FACET_FIRST_PAGE;
use crate::limits::RECENT_WINDOW_MS;
const LOCAL_FACET_NEXT_PAGE: usize = mypikpak_domain::limits::API_PAGE_SCAN_ITEMS as usize;

impl SearchService {
    pub fn local_facet_page_for_session(
        &self,
        expected_session_id: &str,
        query: &DriveFacetQuery,
    ) -> Result<DrivePage, DomainError> {
        let account = self.with_account(expected_session_id, |_, account| Ok(account.clone()))?;
        let page = self.local_facet(&account, query)?;
        self.remember_facet_page(&account, query, &page);
        Ok(page)
    }

    pub(crate) fn local_facet(
        &self,
        account: &AccountScope,
        query: &DriveFacetQuery,
    ) -> Result<DrivePage, DomainError> {
        if query.facet == DriveFacet::Recent
            && !self.store_ref()?.recent_created_at_complete(account)?
        {
            return Err(DomainError::UnsupportedCapability);
        }
        if self.store_ref()?.supports_facet_paging() {
            return self.local_facet_sql(account, query);
        }
        let is_recent = query.facet == DriveFacet::Recent;
        let (cutoff, offset, chain_id) = if is_recent {
            match query.cursor.as_deref() {
                None => (
                    self.clock.now_ms().saturating_sub(RECENT_WINDOW_MS),
                    0usize,
                    None,
                ),
                Some(cursor) => decode_local_recent_cursor(cursor)?,
            }
        } else {
            (0, 0, None)
        };
        let limit = if offset == 0 {
            LOCAL_FACET_FIRST_PAGE
        } else {
            LOCAL_FACET_NEXT_PAGE
        };
        if let Some(chain_id) = chain_id
            && let Some(page) = self.recent_chain_page(account, chain_id, cutoff, offset, limit)?
        {
            // BRW-B08a: page 1 already filtered and sorted the whole window, so
            // this page loads only its own slice of entry ids.
            return Ok(page);
        }
        let mut items: Vec<DriveEntry> = self
            .store_ref()?
            .facet_entries(account, query.facet, is_recent.then_some(cutoff))?
            .into_iter()
            .map(row_to_entry)
            .collect();
        filter_entries(&mut items, query.filter_category);
        sort_entries(&mut items, query.sort_field, query.sort_direction, true);
        if !is_recent {
            return Ok(DrivePage {
                items,
                next_cursor: None,
            });
        }
        let total = items.len();
        let chain = self.remember_recent_chain(
            account,
            items.iter().map(|entry| entry.id.0.clone()).collect(),
        );
        let end = offset.saturating_add(limit).min(total);
        let next_cursor = (end < total).then(|| encode_local_recent_cursor(cutoff, end, chain));
        Ok(DrivePage {
            items: items.into_iter().skip(offset).take(limit).collect(),
            next_cursor,
        })
    }

    /// BRW-B17 / BRW-B17a: both facets page in SQL with one bounded query per
    /// page, so page 1 never materialises the whole match set. The cursor
    /// carries the offset and the generation page 1 observed; a generation
    /// change rejects the continuation instead of silently re-ordering.
    fn local_facet_sql(
        &self,
        account: &AccountScope,
        query: &DriveFacetQuery,
    ) -> Result<DrivePage, DomainError> {
        let is_recent = query.facet == DriveFacet::Recent;
        let (cutoff, offset, expected_generation) = match query.cursor.as_deref() {
            None => (
                if is_recent {
                    self.clock.now_ms().saturating_sub(RECENT_WINDOW_MS)
                } else {
                    0
                },
                0usize,
                None,
            ),
            Some(cursor) => {
                let (cutoff, offset, generation) = decode_local_facet_cursor(cursor, query.facet)?;
                (cutoff, offset, Some(generation))
            }
        };
        let limit = if offset == 0 {
            LOCAL_FACET_FIRST_PAGE
        } else {
            LOCAL_FACET_NEXT_PAGE
        };
        let page = self.store_ref()?.facet_page(
            account,
            &crate::search::ports::FacetPageRequest {
                facet: query.facet,
                created_after_ms: is_recent.then_some(cutoff),
                filter_category: query.filter_category,
                sort_field: query.sort_field,
                sort_direction: query.sort_direction,
                offset,
                limit,
                expected_generation,
            },
        )?;
        let generation = page.generation.unwrap_or_default();
        let items: Vec<DriveEntry> = page
            .rows
            .into_iter()
            .map(row_to_entry)
            .filter(|entry| !mypikpak_domain::drive::is_internal_staging_name(&entry.name))
            .collect();
        let end = offset.saturating_add(items.len());
        let next_cursor = page
            .has_more
            .then(|| encode_local_facet_cursor(query.facet, cutoff, end, generation));
        Ok(DrivePage { items, next_cursor })
    }

    pub(crate) fn reconcile_starred(
        &self,
        account: &AccountScope,
        entries: &[DriveEntry],
    ) -> Result<(), DomainError> {
        let existing = self
            .store_ref()?
            .facet_entries(account, DriveFacet::Starred, None)?;
        let seen: std::collections::HashSet<&str> =
            entries.iter().map(|entry| entry.id.0.as_str()).collect();
        let mut patches: Vec<IndexPatch> = existing
            .into_iter()
            .filter(|row| !seen.contains(row.entry_id.as_str()))
            .map(|row| IndexPatch::SetStarred {
                entry_id: row.entry_id,
                starred: false,
            })
            .collect();
        let ids: Vec<String> = entries.iter().map(|entry| entry.id.0.clone()).collect();
        let existing_by_id: std::collections::HashSet<String> = self
            .store_ref()?
            .entries_by_ids(account, &ids)?
            .into_iter()
            .map(|row| row.entry_id)
            .collect();
        for entry in entries {
            if existing_by_id.contains(&entry.id.0) {
                patches.push(IndexPatch::SetStarred {
                    entry_id: entry.id.0.clone(),
                    starred: true,
                });
            } else {
                patches.push(IndexPatch::Upsert(IndexedEntry {
                    width: entry.width,
                    height: entry.height,
                    entry_id: entry.id.0.clone(),
                    parent_id: None,
                    display_name: entry.name.clone(),
                    folded_name: crate::search::fold_name(&entry.name),
                    entry_kind: entry.kind,
                    category: entry.category,
                    size_bytes: entry.size_bytes,
                    content_hash: entry.content_hash.clone(),
                    modified_at_ms: mypikpak_domain::time::parse_rfc3339_utc_ms(
                        entry.modified_at.as_deref(),
                    ),
                    created_at_ms: mypikpak_domain::time::parse_rfc3339_utc_ms(
                        entry.created_at.as_deref(),
                    ),
                    starred: true,
                    shared: None,
                    uploaded: None,
                }));
            }
        }
        self.apply_changes(account, patches);
        Ok(())
    }
}
