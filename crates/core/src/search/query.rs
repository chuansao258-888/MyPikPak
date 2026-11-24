use mypikpak_domain::{
    error::DomainError,
    search::{
        DriveEntrySummary, SearchCoverage, SearchFilter, SearchHit, SearchIndexPhase,
        SearchIndexState, SearchKeyword, SearchPage,
    },
    time::format_rfc3339_utc_ms,
};

use super::{
    QUERY_OPERATION, SEARCH_PAGE_SIZE, SearchService,
    fold::{fold_name, matched_ranges},
    ports::{GenerationState, IndexStatusRecord},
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
        let Some(active) = store.status(account)?.active else {
            // First generation in flight or failed: no local results, and an
            // unfinished generation is never presented as one (M7-D01).
            return Ok(SearchPage {
                hits: Vec::new(),
                next_cursor: None,
                coverage: SearchCoverage::NOT_BUILT,
            });
        };
        let folded = fold_name(keyword.as_str());
        let digest = query_digest(&folded, filter);
        let after = match cursor {
            None => None,
            Some(cursor) => Some(parse_cursor(cursor, active.generation, &digest)?),
        };
        let rows = store.query_page(
            account,
            active.generation,
            &folded,
            filter,
            after.as_ref().map(|(time, id)| (*time, id.as_str())),
            SEARCH_PAGE_SIZE,
        )?;
        let next_cursor = match (rows.len() as u64, rows.last()) {
            (count, Some(row)) if count >= SEARCH_PAGE_SIZE => Some(encode_cursor(
                active.generation,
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
        Ok(SearchPage {
            hits,
            next_cursor,
            coverage: active.coverage,
        })
    }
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
