use std::collections::{HashMap, HashSet};

use mypikpak_domain::{
    drive::{EntryCategory, EntryKind},
    error::DomainError,
    search::{
        CoverageCompleteness, CoverageSource, DriveEntrySummary, SearchCoverage, SearchFilter,
        SearchHit, SearchIndexPhase, SearchIndexState, SearchKeyword, SearchPage,
    },
    time::format_rfc3339_utc_ms,
};

use super::{
    QUERY_OPERATION, SEARCH_PAGE_SIZE, SearchService,
    fold::{fold_name, matched_ranges},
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
        let page = self.query_local(&account, &keyword, filter, cursor)?;
        self.record_history_async(&account, &keyword);
        Ok(page)
    }

    fn query_local(
        &self,
        account: &str,
        keyword: &SearchKeyword,
        filter: Option<SearchFilter>,
        cursor: Option<&str>,
    ) -> Result<SearchPage, DomainError> {
        let store = self.store_ref()?;
        let status = store.status(account)?;
        let active_gen = status.active.as_ref().map(|a| a.generation);
        let building_gen = status
            .latest
            .as_ref()
            .filter(|g| g.state == GenerationState::Building)
            .map(|g| g.generation);
        let l2_snapshot: Vec<IndexedEntry> = if active_gen.is_none() {
            self.state
                .lock()
                .unwrap()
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
            });
        }

        let cursor_gen = building_gen.or(active_gen).unwrap_or(0);
        let folded = fold_name(keyword.as_str());
        let digest = query_digest(&folded, filter);
        let after = match cursor {
            None => None,
            Some(cursor) => Some(parse_cursor(cursor, cursor_gen, &digest)?),
        };

        let mut generations = Vec::with_capacity(2);
        if let Some(b) = building_gen {
            generations.push(b);
        }
        if let Some(a) = active_gen {
            generations.push(a);
        }

        let mut rows = if generations.is_empty() {
            Vec::new()
        } else {
            store.query_generations(
                account,
                &generations,
                &folded,
                filter,
                after.as_ref().map(|(time, id)| (*time, id.as_str())),
                SEARCH_PAGE_SIZE,
            )?
        };

        if !l2_snapshot.is_empty() {
            let mut seen_ids: HashSet<String> =
                rows.iter().map(|row| row.entry_id.clone()).collect();
            let by_id: HashMap<&str, &IndexedEntry> = l2_snapshot
                .iter()
                .map(|entry| (entry.entry_id.as_str(), entry))
                .collect();
            for entry in &l2_snapshot {
                if seen_ids.contains(&entry.entry_id) {
                    continue;
                }
                if !entry.folded_name.contains(&folded) || !matches_l2_filter(entry, filter) {
                    continue;
                }
                if let Some((after_time, after_id)) = &after {
                    let t = entry.modified_at_ms.unwrap_or(-1);
                    if t > *after_time
                        || (t == *after_time && entry.entry_id.as_str() <= after_id.as_str())
                    {
                        continue;
                    }
                }
                seen_ids.insert(entry.entry_id.clone());
                rows.push(IndexedRow {
                    entry_id: entry.entry_id.clone(),
                    parent_id: entry.parent_id.clone(),
                    display_name: entry.display_name.clone(),
                    folded_name: entry.folded_name.clone(),
                    entry_kind: entry.entry_kind,
                    category: entry.category,
                    size_bytes: entry.size_bytes,
                    modified_at_ms: entry.modified_at_ms,
                    created_at_ms: entry.created_at_ms,
                    starred: entry.starred,
                    location_label: resolve_l2_location(&by_id, entry.parent_id.as_deref()),
                });
            }
            rows.sort_by(|a, b| {
                b.modified_at_ms
                    .unwrap_or(-1)
                    .cmp(&a.modified_at_ms.unwrap_or(-1))
                    .then_with(|| a.entry_id.cmp(&b.entry_id))
            });
            rows.truncate(SEARCH_PAGE_SIZE as usize);
        }

        let next_cursor = match (rows.len() as u64, rows.last()) {
            (count, Some(row)) if count >= SEARCH_PAGE_SIZE => Some(encode_cursor(
                cursor_gen,
                &digest,
                row.modified_at_ms.unwrap_or(-1),
                &row.entry_id,
            )),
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
                matched_ranges: matched_ranges(&row.display_name, &row.folded_name, &folded),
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
        })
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

fn resolve_l2_location(by_id: &HashMap<&str, &IndexedEntry>, parent_id: Option<&str>) -> String {
    let mut chain = Vec::new();
    let mut cursor = parent_id;
    let mut depth = 0usize;
    while let Some(id) = cursor {
        if depth >= 64 {
            break;
        }
        depth += 1;
        let Some(parent) = by_id.get(id) else {
            break;
        };
        chain.push(parent.display_name.as_str());
        cursor = parent.parent_id.as_deref();
    }
    if chain.is_empty() {
        return "全部文件".to_owned();
    }
    chain.reverse();
    format!("全部文件 / {}", chain.join(" / "))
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
    let latest_state = record.latest.as_ref().map(|latest| latest.state);
    let phase = match latest_state {
        Some(GenerationState::Building) => SearchIndexPhase::Building,
        Some(GenerationState::Failed) => SearchIndexPhase::Failed,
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

fn query_digest(folded_keyword: &str, filter: Option<SearchFilter>) -> String {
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
    format!("{hash:016x}")
}

/// Opaque page cursor: generation + query digest + keyset tail. Clients may
/// only reload the first page when any of them changes (M7-D01).
fn encode_cursor(generation: i64, digest: &str, last_time: i64, last_id: &str) -> String {
    format!("sc1:{generation}:{digest}:{last_time}:{last_id}")
}

fn parse_cursor(
    cursor: &str,
    active_generation: i64,
    digest: &str,
) -> Result<(i64, String), DomainError> {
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
    let Ok(time) = time.parse::<i64>() else {
        return Err(DomainError::InvalidInput);
    };
    if generation != active_generation || query != digest {
        return Err(DomainError::SearchCursorExpired);
    }
    Ok((time, id.to_owned()))
}
