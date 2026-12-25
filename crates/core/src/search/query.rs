use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};

use mypikpak_domain::{
    drive::{
        DriveEntry, EntryCategory, EntryId, EntryKind, SortDirection, SortField,
        resolve_folder_sort,
    },
    drive_sort::{compare_entries, natural_case_insensitive_cmp},
    error::DomainError,
    search::{
        CoverageCompleteness, CoverageSource, DriveEntrySummary, SearchCoverage, SearchFilter,
        SearchHit, SearchIndexPhase, SearchIndexState, SearchKeyword, SearchPage, SearchSortKey,
        SearchSortSpec,
    },
    time::format_rfc3339_utc_ms,
};

use super::{
    QUERY_OPERATION, SEARCH_PAGE_SIZE, SearchService,
    fold::{fold_name, keyword_variants, matched_ranges},
    ports::{GenerationState, IndexStatusRecord, IndexedEntry, IndexedRow},
};

impl SearchService {
    pub async fn query(
        &self,
        expected_session_id: &str,
        keyword: &str,
        filter: Option<SearchFilter>,
        cursor: Option<&str>,
    ) -> Result<SearchPage, DomainError> {
        let keyword = SearchKeyword::parse(keyword).ok_or(DomainError::InvalidInput)?;
        let account = self.with_account(expected_session_id, |_, account| Ok(account.clone()))?;
        if self.capability.require_enabled(QUERY_OPERATION).is_ok()
            && let Some(remote) = self.remote.as_ref()
        {
            // Server routing: explicit failures, never a silent fallback.
            let page = remote
                .query_server_files(&account, keyword.as_str(), filter, cursor)
                .await?;
            self.record_history_async(&account, &keyword);
            return Ok(page);
        }
        let page = self.query_local(&account, &keyword, filter, cursor).await?;
        self.record_history_async(&account, &keyword);
        Ok(page)
    }

    async fn query_local(
        &self,
        account: &str,
        keyword: &SearchKeyword,
        filter: Option<SearchFilter>,
        cursor: Option<&str>,
    ) -> Result<SearchPage, DomainError> {
        let store = self.store_ref()?.clone();
        let status_account = account.to_owned();
        let status = crate::tasks::spawn_blocking(move || store.status(&status_account))
            .await
            .map_err(|_| DomainError::StorageFailed)??;
        let active_gen = status.active.as_ref().map(|a| a.generation);
        let building_gen = status
            .latest
            .as_ref()
            .filter(|g| g.state == GenerationState::Building)
            .map(|g| g.generation);
        let l2_snapshot: Vec<IndexedEntry> = if active_gen.is_none() {
            crate::shared::sync::lock(&self.state)
                .l2_entries
                .get(account)
                .map(|map| map.values().cloned().collect())
                .unwrap_or_default()
        } else {
            Vec::new()
        };

        if active_gen.is_none() && building_gen.is_none() && l2_snapshot.is_empty() {
            return Ok(SearchPage {
                hits: Vec::new(),
                next_cursor: None,
                coverage: SearchCoverage::NOT_BUILT,
                sort_applied: true,
            });
        }

        let sort_spec = self.resolve_search_sort(account).await;
        let cursor_gen = building_gen.or(active_gen).unwrap_or(0);
        let folded = fold_name(keyword.as_str());
        let variants = keyword_variants(&folded);
        let digest = query_digest(&folded, filter, sort_spec);
        let (after, cursor_sort_applied) = match cursor {
            None => (None, None),
            Some(cursor) => {
                let (key, sort_applied) = parse_cursor(cursor, cursor_gen, &digest)?;
                (Some(key), Some(sort_applied))
            }
        };

        let mut generations = Vec::with_capacity(2);
        if let Some(b) = building_gen {
            generations.push(b);
        }
        if let Some(a) = active_gen {
            generations.push(a);
        }
        let no_generations = generations.is_empty();

        let (mut rows, mut sort_applied) = if no_generations {
            (Vec::new(), true)
        } else {
            let store = self.store_ref()?.clone();
            let account = account.to_owned();
            let folded = folded.clone();
            let after = after.clone();
            crate::tasks::spawn_blocking(move || {
                store.query_generations_sorted(
                    &account,
                    &generations,
                    &folded,
                    filter,
                    sort_spec,
                    after.as_ref(),
                    SEARCH_PAGE_SIZE,
                )
            })
            .await
            .map_err(|_| DomainError::StorageFailed)??
        };

        // FB-20 / GATE-C1: scrape staging rows never surface in search results.
        rows.retain(|row| !mypikpak_domain::drive::is_internal_staging_name(&row.display_name));

        // SRC-B07a: the effective sort mode decides both the row order and how
        // the keyset tail is read, so a page whose mode flipped (an index that
        // grew past, or dropped under, the bounded candidate limit) restarts at
        // page 1 exactly like a stale generation or digest.
        if cursor_sort_applied.is_some_and(|mode| mode != sort_applied) {
            return Err(DomainError::SearchCursorExpired);
        }

        if !l2_snapshot.is_empty() {
            let mut seen_ids: HashSet<String> =
                rows.iter().map(|row| row.entry_id.clone()).collect();
            let by_id: HashMap<&str, &IndexedEntry> = l2_snapshot
                .iter()
                .map(|entry| (entry.entry_id.as_str(), entry))
                .collect();
            let after_entry = after.as_ref().map(sort_key_to_drive_entry);
            for entry in &l2_snapshot {
                if seen_ids.contains(&entry.entry_id) {
                    continue;
                }
                if !variants
                    .iter()
                    .any(|variant| entry.folded_name.contains(variant))
                    || !matches_l2_filter(entry, filter)
                {
                    continue;
                }
                let (location_label, ancestor_ids) =
                    resolve_l2_location(&by_id, entry.parent_id.as_deref());
                let candidate = IndexedRow {
                    width: entry.width,
                    height: entry.height,
                    entry_id: entry.entry_id.clone(),
                    parent_id: entry.parent_id.clone(),
                    display_name: entry.display_name.clone(),
                    folded_name: entry.folded_name.clone(),
                    entry_kind: entry.entry_kind,
                    category: entry.category,
                    size_bytes: entry.size_bytes,
                    content_hash: entry.content_hash.clone(),
                    modified_at_ms: entry.modified_at_ms,
                    created_at_ms: entry.created_at_ms,
                    starred: entry.starred,
                    location_label,
                    ancestor_ids,
                };
                if let Some(after_key) = &after {
                    if sort_applied {
                        let Some(after_ref) = after_entry.as_ref() else {
                            continue;
                        };
                        let entry_cmp = row_to_drive_entry(&candidate);
                        if compare_entries(
                            &entry_cmp,
                            after_ref,
                            sort_spec.field,
                            sort_spec.direction,
                            sort_spec.folders_first,
                        ) != Ordering::Greater
                        {
                            continue;
                        }
                    } else {
                        let t = candidate.modified_at_ms.unwrap_or(-1);
                        let after_time = after_key.modified_at_ms.unwrap_or(-1);
                        if t > after_time
                            || (t == after_time
                                && candidate.entry_id.as_str() <= after_key.entry_id.as_str())
                        {
                            continue;
                        }
                    }
                }
                seen_ids.insert(candidate.entry_id.clone());
                rows.push(candidate);
            }
            if sort_applied {
                rows.sort_by(|a, b| compare_indexed_rows(a, b, sort_spec));
            } else {
                rows.sort_by(|a, b| {
                    b.modified_at_ms
                        .unwrap_or(-1)
                        .cmp(&a.modified_at_ms.unwrap_or(-1))
                        .then_with(|| a.entry_id.cmp(&b.entry_id))
                });
            }
            rows.truncate(SEARCH_PAGE_SIZE as usize);
            if no_generations {
                sort_applied = true;
            }
        }

        let next_cursor = match (rows.len() as u64, rows.last()) {
            (count, Some(row)) if count >= SEARCH_PAGE_SIZE => Some(encode_cursor(
                cursor_gen,
                &digest,
                sort_applied,
                &SearchSortKey {
                    kind: row.entry_kind,
                    category: row.category,
                    name: row.display_name.clone(),
                    size_bytes: row.size_bytes,
                    modified_at_ms: row.modified_at_ms,
                    entry_id: row.entry_id.clone(),
                },
            )?),
            _ => None,
        };
        let hits = rows
            .into_iter()
            .map(|row| SearchHit {
                entry: DriveEntrySummary {
                    id: row.entry_id,
                    name: row.display_name.clone(),
                    kind: row.entry_kind,
                    category: row.category,
                    size_bytes: row.size_bytes,
                    modified_at: row.modified_at_ms.map(format_rfc3339_utc_ms),
                    starred: row.starred,
                },
                location_label: row.location_label,
                ancestor_ids: row.ancestor_ids,
                matched_ranges: matched_ranges(&row.display_name, &row.folded_name, &variants),
                parent_id: row.parent_id,
            })
            .collect();
        let coverage = status.active.as_ref().map_or(
            SearchCoverage {
                source: CoverageSource::Local,
                completeness: CoverageCompleteness::Partial,
                reason: None,
            },
            |active| active.coverage,
        );
        Ok(SearchPage {
            hits,
            next_cursor,
            coverage,
            sort_applied,
        })
    }

    async fn resolve_search_sort(&self, account: &str) -> SearchSortSpec {
        let Some(display_store) = self.display_store.as_ref() else {
            return SearchSortSpec::default();
        };
        let display_store = display_store.clone();
        let account = account.to_owned();
        let Ok((global, search)) = crate::tasks::spawn_blocking(move || {
            (
                display_store.get(&account, "global").ok().flatten(),
                display_store.get(&account, "search").ok().flatten(),
            )
        })
        .await
        else {
            return SearchSortSpec::default();
        };
        let (field, direction, folders_first) =
            resolve_folder_sort(global.as_ref(), search.as_ref());
        SearchSortSpec {
            field,
            direction,
            folders_first,
        }
    }
}

fn matches_l2_filter(entry: &IndexedEntry, filter: Option<SearchFilter>) -> bool {
    match filter {
        None => true,
        Some(SearchFilter::Starred) => entry.starred,
        Some(SearchFilter::Audio) => entry.category == EntryCategory::Audio,
        Some(SearchFilter::Image) => entry.category == EntryCategory::Image,
        Some(SearchFilter::Video) => entry.category == EntryCategory::Video,
        Some(SearchFilter::Folder) => entry.entry_kind == EntryKind::Folder,
        Some(SearchFilter::Shared) => entry.shared.unwrap_or(false),
        Some(SearchFilter::Uploaded) => entry.uploaded.unwrap_or(false),
    }
}

fn resolve_l2_location(
    by_id: &HashMap<&str, &IndexedEntry>,
    parent_id: Option<&str>,
) -> (String, Vec<String>) {
    let mut chain = Vec::new();
    let mut cursor = parent_id;
    let mut ancestor_ids = Vec::new();
    while let Some(id) = cursor {
        if ancestor_ids.len() >= mypikpak_domain::limits::SEARCH_LOCATION_WALK_DEPTH_CAP
            || ancestor_ids.iter().any(|ancestor| ancestor == id)
        {
            break;
        }
        ancestor_ids.push(id.to_owned());
        let Some(parent) = by_id.get(id) else {
            break;
        };
        chain.push(parent.display_name.as_str());
        cursor = parent.parent_id.as_deref();
    }
    if chain.is_empty() {
        return ("全部文件".to_owned(), ancestor_ids);
    }
    chain.reverse();
    ancestor_ids.reverse();
    (format!("全部文件 / {}", chain.join(" / ")), ancestor_ids)
}

pub(super) fn assemble_state(
    record: &IndexStatusRecord,
    building: bool,
    supported_filters: Vec<SearchFilter>,
) -> SearchIndexState {
    // Phase precedence: the store's newest attempt decides (a failed rebuild
    // keeps the previous active generation serving queries while the status
    // area offers a rebuild, M7-D01/M7-AC-01).: after an explicit cancel the
    // generation already reads `failed`, even if the blocked worker has not
    // released its single-flight guard yet (M7-D01).
    // BA-10: activation is async now, so the store can read `active` while the
    // builder task is still finalizing (activation bookkeeping, late patch
    // replay and cache invalidation). A registered build keeps the index
    // `Building` until that task releases it, so "settled" never races the
    // builder's last steps.
    let latest_state = record.latest.as_ref().map(|latest| latest.state);
    let phase = match latest_state {
        Some(GenerationState::Building) => SearchIndexPhase::Building,
        Some(GenerationState::Failed) => SearchIndexPhase::Failed,
        Some(GenerationState::Active) if building => SearchIndexPhase::Building,
        Some(GenerationState::Active) => SearchIndexPhase::Active,
        None if building => SearchIndexPhase::Building,
        None if record.active.is_some() => SearchIndexPhase::Active,
        _ => SearchIndexPhase::NotBuilt,
    };
    let mut state = SearchIndexState {
        phase,
        generation: record
            .latest
            .as_ref()
            .map(|latest| latest.generation)
            .or(record.active.as_ref().map(|active| active.generation)),
        coverage: record
            .active
            .as_ref()
            .map_or(SearchCoverage::NOT_BUILT, |active| active.coverage),
        scanned_directories: record
            .active
            .as_ref()
            .map_or(0, |active| active.scanned_directories),
        indexed_entries: record
            .active
            .as_ref()
            .map_or(0, |active| active.indexed_entries),
        supported_filters,
        last_error: None,
    };
    if let Some(latest) = &record.latest {
        if state.phase == SearchIndexPhase::Building && building {
            state.scanned_directories = state.scanned_directories.max(latest.scanned_directories);
            state.indexed_entries = state.indexed_entries.max(latest.indexed_entries);
        }
        if state.phase == SearchIndexPhase::Failed {
            state.last_error = latest.error_code.clone();
        }
    }
    state
}

pub(super) fn error_code(error: &DomainError) -> &'static str {
    match error {
        DomainError::NetworkFailed | DomainError::DriveTimeout => "network_failed",
        DomainError::StorageFailed => "storage_failed",
        DomainError::Cancelled => "cancelled",
        DomainError::SessionChanged => "session_changed",
        DomainError::InvalidInput => "invalid_input",
        _ => "build_failed",
    }
}

pub fn sort_key_to_drive_entry(key: &SearchSortKey) -> DriveEntry {
    DriveEntry {
        width: None,
        height: None,
        id: EntryId(key.entry_id.clone()),
        name: key.name.clone(),
        kind: key.kind,
        category: key.category,
        size_bytes: key.size_bytes,
        content_hash: None,
        modified_at: key.modified_at_ms.map(format_rfc3339_utc_ms),
        created_at: None,
        starred: false,
    }
}

fn row_to_drive_entry(row: &IndexedRow) -> DriveEntry {
    DriveEntry {
        width: row.width,
        height: row.height,
        id: EntryId(row.entry_id.clone()),
        name: row.display_name.clone(),
        kind: row.entry_kind,
        category: row.category,
        size_bytes: row.size_bytes,
        content_hash: row.content_hash.clone(),
        modified_at: row.modified_at_ms.map(format_rfc3339_utc_ms),
        created_at: None,
        starred: row.starred,
    }
}

fn compare_indexed_rows(left: &IndexedRow, right: &IndexedRow, sort: SearchSortSpec) -> Ordering {
    if sort.folders_first {
        let folders = match (left.entry_kind, right.entry_kind) {
            (EntryKind::Folder, EntryKind::File) => Ordering::Less,
            (EntryKind::File, EntryKind::Folder) => Ordering::Greater,
            _ => Ordering::Equal,
        };
        if folders != Ordering::Equal {
            return folders;
        }
    }
    let primary = match sort.field {
        SortField::Name => natural_case_insensitive_cmp(&left.display_name, &right.display_name),
        SortField::ModifiedAt => left.modified_at_ms.cmp(&right.modified_at_ms),
        SortField::SizeBytes => left.size_bytes.cmp(&right.size_bytes),
    };
    let primary = if sort.direction == SortDirection::Asc {
        primary
    } else {
        primary.reverse()
    };
    primary
        .then_with(|| category_rank(left.category).cmp(&category_rank(right.category)))
        .then_with(|| natural_case_insensitive_cmp(&left.display_name, &right.display_name))
        .then_with(|| left.entry_id.cmp(&right.entry_id))
}

fn category_rank(category: EntryCategory) -> u8 {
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

fn query_digest(
    folded_keyword: &str,
    filter: Option<SearchFilter>,
    sort: SearchSortSpec,
) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    fn feed(hash: &mut u64, value: &str) {
        for byte in value.as_bytes() {
            *hash ^= u64::from(*byte);
            *hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
        *hash ^= u64::from(b'|');
        *hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    feed(&mut hash, folded_keyword);
    feed(
        &mut hash,
        match filter {
            None => "",
            Some(SearchFilter::Starred) => "starred",
            Some(SearchFilter::Audio) => "audio",
            Some(SearchFilter::Image) => "image",
            Some(SearchFilter::Video) => "video",
            Some(SearchFilter::Folder) => "folder",
            Some(SearchFilter::Shared) => "shared",
            Some(SearchFilter::Uploaded) => "uploaded",
        },
    );
    feed(
        &mut hash,
        match sort.field {
            SortField::Name => "name",
            SortField::ModifiedAt => "modified_at",
            SortField::SizeBytes => "size_bytes",
        },
    );
    feed(
        &mut hash,
        match sort.direction {
            SortDirection::Asc => "asc",
            SortDirection::Desc => "desc",
        },
    );
    feed(&mut hash, if sort.folders_first { "ff1" } else { "ff0" });
    format!("{hash:016x}")
}

fn encode_hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &byte in bytes {
        out.push(HEX[(byte >> 4) as usize] as char);
        out.push(HEX[(byte & 0x0f) as usize] as char);
    }
    out
}

fn decode_hex(hex: &str) -> Option<Vec<u8>> {
    if !hex.len().is_multiple_of(2) {
        return None;
    }
    let mut out = Vec::with_capacity(hex.len() / 2);
    for chunk in hex.as_bytes().as_chunks::<2>().0 {
        let hi = (chunk[0] as char).to_digit(16)? as u8;
        let lo = (chunk[1] as char).to_digit(16)? as u8;
        out.push((hi << 4) | lo);
    }
    Some(out)
}

/// Opaque page cursor: generation + query/sort digest + effective sort mode +
/// keyset tail. Clients may only reload the first page when any of them changes
/// (M7-D01, SRC-B07, SRC-B07a).
fn encode_cursor(
    generation: i64,
    digest: &str,
    sort_applied: bool,
    key: &SearchSortKey,
) -> Result<String, DomainError> {
    let encoded = encode_hex(
        &serde_json::to_vec(&(key, sort_applied)).map_err(|_| DomainError::StorageFailed)?,
    );
    Ok(format!("sc2:{generation}:{digest}:{encoded}"))
}

/// Returns the keyset tail together with the sort mode the page was produced in.
fn parse_cursor(
    cursor: &str,
    active_generation: i64,
    digest: &str,
) -> Result<(SearchSortKey, bool), DomainError> {
    if cursor.starts_with("sc1:") {
        let mut parts = cursor.splitn(5, ':');
        let (Some(tag), Some(generation), Some(query), Some(time), Some(id)) = (
            parts.next(),
            parts.next(),
            parts.next(),
            parts.next(),
            parts.next(),
        ) else {
            return Err(DomainError::InvalidInput);
        };
        if tag != "sc1" || id.trim().is_empty() {
            return Err(DomainError::InvalidInput);
        }
        let Ok(generation) = generation.parse::<i64>() else {
            return Err(DomainError::InvalidInput);
        };
        let Ok(_time) = time.parse::<i64>() else {
            return Err(DomainError::InvalidInput);
        };
        if generation != active_generation || query != digest {
            return Err(DomainError::SearchCursorExpired);
        }
        return Err(DomainError::SearchCursorExpired);
    }

    let mut parts = cursor.splitn(4, ':');
    let (Some(tag), Some(generation), Some(query), Some(payload)) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return Err(DomainError::InvalidInput);
    };
    if tag != "sc2" {
        return Err(DomainError::InvalidInput);
    }
    let Ok(generation) = generation.parse::<i64>() else {
        return Err(DomainError::InvalidInput);
    };
    let Some(bytes) = decode_hex(payload) else {
        return Err(DomainError::InvalidInput);
    };
    let Ok((key, sort_applied)) = serde_json::from_slice::<(SearchSortKey, bool)>(&bytes) else {
        return Err(DomainError::InvalidInput);
    };
    if key.entry_id.trim().is_empty() {
        return Err(DomainError::InvalidInput);
    }
    if generation != active_generation || query != digest {
        return Err(DomainError::SearchCursorExpired);
    }
    Ok((key, sort_applied))
}
