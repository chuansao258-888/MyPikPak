use std::{
    collections::{HashMap, HashSet, VecDeque},
    sync::Arc,
};

use mypikpak_domain::{
    drive::{
        DriveEntry, EntryCategory, EntryId as DriveEntryId, EntryKind, SortDirection, SortField,
        folder_display_key, resolve_folder_sort,
    },
    drive_sort::sort_entries,
    error::DomainError,
    playback::{FilmQueue, MediaCategory, MediaEntryRef, PlaybackEvent, PlaybackEventKind},
};

use crate::{drive::FolderDisplayStore, session::SessionService};

use super::{
    ports::{LocalFilmSource, SiblingSource, SiblingsPage},
    session::SessionRecord,
};

pub const FILM_QUEUE_LIMIT: usize = 5_000;
/// M8-R14 / M8A-41: hard bound on sibling page fetches; beyond it the collected
/// prefix is kept (when it contains the current item) and marked truncated.
pub const FILM_PAGE_CAP: usize = 200;

pub(super) fn single_item_queue(current: &MediaEntryRef) -> FilmQueue {
    FilmQueue {
        items: vec![current.clone()],
        index: 0,
        total: 1,
        truncated: false,
    }
}

pub(super) fn resolve_parent_sort(
    display_store: Option<&dyn FolderDisplayStore>,
    account: &str,
    parent_id: Option<&DriveEntryId>,
) -> (SortField, SortDirection, bool) {
    let Some(store) = display_store else {
        return (SortField::ModifiedAt, SortDirection::Desc, true);
    };
    let key = folder_display_key(parent_id);
    let global = store.get(account, "global").ok().flatten();
    let folder = store.get(account, &key).ok().flatten();
    resolve_folder_sort(global.as_ref(), folder.as_ref())
}

fn to_drive_category(category: MediaCategory) -> EntryCategory {
    match category {
        MediaCategory::Video => EntryCategory::Video,
        MediaCategory::Image => EntryCategory::Image,
        MediaCategory::Audio => EntryCategory::Audio,
        MediaCategory::Text => EntryCategory::Doc,
    }
}

pub(super) fn sort_media_entries(
    items: Vec<MediaEntryRef>,
    sort_config: (SortField, SortDirection, bool),
) -> Vec<MediaEntryRef> {
    let mut by_id: HashMap<String, VecDeque<MediaEntryRef>> = HashMap::with_capacity(items.len());
    let mut drive_entries: Vec<DriveEntry> = Vec::with_capacity(items.len());
    for item in items {
        drive_entries.push(DriveEntry {
            id: item.entry_id.clone(),
            name: item.entry_name.clone(),
            kind: EntryKind::File,
            category: to_drive_category(item.category),
            size_bytes: item.size_bytes,
            modified_at: item.modified_at.clone(),
            created_at: None,
            starred: false,
        });
        by_id
            .entry(item.entry_id.0.clone())
            .or_default()
            .push_back(item);
    }
    sort_entries(
        &mut drive_entries,
        sort_config.0,
        sort_config.1,
        sort_config.2,
    );
    drive_entries
        .into_iter()
        .filter_map(|d| by_id.get_mut(&d.id.0).and_then(VecDeque::pop_front))
        .collect()
}

pub(super) fn initial_film_from_local(
    local_film_source: Option<&dyn LocalFilmSource>,
    account: &str,
    current: &MediaEntryRef,
    sort_config: (SortField, SortDirection, bool),
) -> (Vec<MediaEntryRef>, FilmQueue) {
    let Some(source) = local_film_source else {
        return (Vec::new(), single_item_queue(current));
    };
    let Some(local) = source.folder_film(account, current.parent_id.as_ref(), current.category)
    else {
        return (Vec::new(), single_item_queue(current));
    };
    let sorted = sort_media_entries(local.items, sort_config);
    if sorted.iter().any(|item| item.entry_id == current.entry_id) {
        let queue = center_window(sorted.clone(), &current.entry_id, !local.complete);
        (sorted, queue)
    } else {
        (sorted, single_item_queue(current))
    }
}

fn merge_local_and_remote(
    local_seed: &[MediaEntryRef],
    remote_items: &[MediaEntryRef],
) -> Vec<MediaEntryRef> {
    let mut merged: Vec<MediaEntryRef> = Vec::with_capacity(local_seed.len() + remote_items.len());
    let remote_ids: HashSet<&str> = remote_items.iter().map(|i| i.entry_id.0.as_str()).collect();
    for item in local_seed {
        if !remote_ids.contains(item.entry_id.0.as_str()) {
            merged.push(item.clone());
        }
    }
    merged.extend(remote_items.iter().cloned());
    merged
}

/// PERF-F05 / R59-D: streams sibling pages in the background after `open` returns,
/// sorting with the parent folder's saved sort and recomputing the current index.
pub(super) async fn stream_into_record(
    sibling_source: Arc<dyn SiblingSource>,
    session: Arc<SessionService>,
    record: Arc<SessionRecord>,
    account: String,
    initial_entry: MediaEntryRef,
    sort_config: (SortField, SortDirection, bool),
    local_seed: Vec<MediaEntryRef>,
) {
    let mut remote_items: Vec<MediaEntryRef> = Vec::new();
    let mut seen_cursors = HashSet::new();
    let mut cursor: Option<String> = None;
    let mut pages = 0usize;

    loop {
        if record.is_released() || !owner_still_active(&session, &record) {
            break;
        }
        if pages >= FILM_PAGE_CAP {
            let current = record.current_entry();
            let collected = if local_seed.is_empty() {
                remote_items.clone()
            } else {
                merge_local_and_remote(&local_seed, &remote_items)
            };
            let sorted = sort_media_entries(collected, sort_config);
            if sorted.iter().any(|i| i.entry_id == current.entry_id) {
                let queue = center_window(sorted, &current.entry_id, true);
                apply_and_emit_film(&record, queue);
            }
            break;
        }
        pages += 1;
        let Ok(SiblingsPage {
            items: page,
            next_cursor,
        }) = sibling_source
            .siblings_page(
                &account,
                initial_entry.parent_id.as_ref(),
                initial_entry.category,
                cursor.as_deref(),
            )
            .await
        else {
            break;
        };
        if record.is_released() || !owner_still_active(&session, &record) {
            break;
        }
        remote_items.extend(page);
        let Some(next) = next_cursor else {
            let current = record.current_entry();
            let sorted = sort_media_entries(remote_items, sort_config);
            if sorted.iter().any(|i| i.entry_id == current.entry_id) {
                let queue = center_window(sorted, &current.entry_id, false);
                apply_and_emit_film(&record, queue);
            }
            break;
        };
        // A replayed cursor means a broken chain; stop and fall back (§6.7.3.5).
        if !seen_cursors.insert(next.clone()) {
            let current = record.current_entry();
            apply_and_emit_film(&record, single_item_queue(&current));
            break;
        }
        let current = record.current_entry();
        let collected = if local_seed.is_empty() {
            remote_items.clone()
        } else {
            merge_local_and_remote(&local_seed, &remote_items)
        };
        let sorted = sort_media_entries(collected, sort_config);
        if sorted.iter().any(|i| i.entry_id == current.entry_id) {
            let queue = center_window(sorted, &current.entry_id, true);
            apply_and_emit_film(&record, queue);
        }
        cursor = Some(next);
    }

    record.mark_siblings_loaded();
}

fn owner_still_active(session: &SessionService, record: &SessionRecord) -> bool {
    session
        .with_committed_account(&record.login_session, Some(record.login_epoch), |_, acc| {
            (acc == &record.account)
                .then_some(())
                .ok_or(DomainError::SessionChanged)
        })
        .is_ok()
}

fn apply_and_emit_film(record: &SessionRecord, queue: FilmQueue) {
    record.set_film(queue.clone());
    record.send_event(PlaybackEvent {
        session: record.key(),
        kind: PlaybackEventKind::FilmChanged,
        state: Some(record.current_state()),
        position_ms: Some(record.position_and_duration().0),
        tracks: None,
        film: Some(queue),
    });
}

fn center_window(
    items: Vec<MediaEntryRef>,
    current_id: &mypikpak_domain::playback::EntryId,
    capped: bool,
) -> FilmQueue {
    let total = items.len();
    let full_index = items
        .iter()
        .position(|item| item.entry_id == *current_id)
        .unwrap_or(0);
    if total <= FILM_QUEUE_LIMIT {
        return FilmQueue {
            items,
            index: full_index as u32,
            total: total as u32,
            truncated: capped,
        };
    }
    // M8-R12: keep the current item centred inside the limit window.
    let start = full_index
        .saturating_sub(FILM_QUEUE_LIMIT / 2)
        .min(total - FILM_QUEUE_LIMIT);
    let cut = items[start..start + FILM_QUEUE_LIMIT].to_vec();
    let index = cut
        .iter()
        .position(|item| item.entry_id == *current_id)
        .unwrap_or(0);
    FilmQueue {
        items: cut,
        index: index as u32,
        total: total as u32,
        truncated: true,
    }
}

/// Advances the film index to the sibling at `target_index`, returning the new
/// queue and its entry, or None at the boundaries (no wrapping, M8-R12).
pub(super) fn step_queue(film: &FilmQueue, delta: i64) -> Option<(FilmQueue, MediaEntryRef)> {
    let current = film.index as i64;
    let target = current + delta;
    if target < 0 || target as usize >= film.items.len() {
        return None;
    }
    let mut stepped = film.clone();
    stepped.index = target as u32;
    let entry = stepped.items[target as usize].clone();
    Some((stepped, entry))
}
