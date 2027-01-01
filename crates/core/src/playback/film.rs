use std::{
    collections::{HashMap, HashSet, VecDeque},
    sync::Arc,
};

use mypikpak_domain::{
    drive::{
        DriveEntry, EntryCategory, EntryId as DriveEntryId, EntryKind, SortDirection, SortField,
        folder_display_key, resolve_folder_sort,
    },
    drive_sort::{compare_parts, sort_entries},
    error::DomainError,
    playback::{FilmQueue, MediaCategory, MediaEntryRef, PlaybackEvent, PlaybackEventKind},
};

use crate::{drive::FolderDisplayStore, session::SessionService};

use super::{
    neighbor_prefetch::NeighborPrefetch,
    ports::{LocalFilmSource, SiblingSource, SiblingsPage},
    session::SessionRecord,
};

/// M8-R14 / M8A-41: hard bound on sibling page fetches; beyond it the collected
/// prefix is kept (when it contains the current item) and marked truncated.
pub use crate::limits::FILM_PAGE_CAP;
pub use crate::limits::FILM_QUEUE_LIMIT;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum FilmOrder {
    Folder(SortField, SortDirection, bool),
    Parts,
}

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
) -> FilmOrder {
    let Some(store) = display_store else {
        return FilmOrder::Folder(SortField::ModifiedAt, SortDirection::Desc, true);
    };
    let key = folder_display_key(parent_id);
    let global = store.get(account, "global").ok().flatten();
    let folder = store.get(account, &key).ok().flatten();
    let (field, direction, folders_first) = resolve_folder_sort(global.as_ref(), folder.as_ref());
    FilmOrder::Folder(field, direction, folders_first)
}

pub(super) fn resolve_film_order(
    display_store: Option<&dyn FolderDisplayStore>,
    account: &str,
    parent_id: Option<&DriveEntryId>,
    category: MediaCategory,
    parts: bool,
) -> FilmOrder {
    if parts && category == MediaCategory::Video {
        return FilmOrder::Parts;
    }
    resolve_parent_sort(display_store, account, parent_id)
}

pub fn to_drive_category(category: MediaCategory) -> EntryCategory {
    match category {
        MediaCategory::Video => EntryCategory::Video,
        MediaCategory::Image => EntryCategory::Image,
        MediaCategory::Audio => EntryCategory::Audio,
        MediaCategory::Text => EntryCategory::Doc,
        MediaCategory::NoPreview => EntryCategory::Other,
    }
}

pub(super) fn sort_media_entries(
    items: Vec<MediaEntryRef>,
    order: FilmOrder,
) -> Vec<MediaEntryRef> {
    let mut by_id: HashMap<String, VecDeque<MediaEntryRef>> = HashMap::with_capacity(items.len());
    let mut drive_entries: Vec<DriveEntry> = Vec::with_capacity(items.len());
    for item in items {
        drive_entries.push(DriveEntry {
            width: None,
            height: None,
            id: item.entry_id.clone(),
            name: item.entry_name.clone(),
            kind: EntryKind::File,
            category: to_drive_category(item.category),
            size_bytes: item.size_bytes,
            content_hash: None,
            modified_at: item.modified_at.clone(),
            created_at: None,
            starred: false,
        });
        by_id
            .entry(item.entry_id.0.clone())
            .or_default()
            .push_back(item);
    }
    match order {
        FilmOrder::Folder(field, direction, folders_first) => {
            sort_entries(&mut drive_entries, field, direction, folders_first);
        }
        FilmOrder::Parts => drive_entries.sort_by(compare_parts),
    }
    drive_entries
        .into_iter()
        .filter_map(|d| by_id.get_mut(&d.id.0).and_then(VecDeque::pop_front))
        .collect()
}

pub(super) fn initial_film_from_local(
    local_film_source: Option<&dyn LocalFilmSource>,
    account: &str,
    current: &MediaEntryRef,
    order: FilmOrder,
) -> (Vec<MediaEntryRef>, FilmQueue) {
    // LC-57: a file without a preview has no previous and next.
    let Some(source) = local_film_source.filter(|_| current.category != MediaCategory::NoPreview)
    else {
        return (Vec::new(), single_item_queue(current));
    };
    let Some(local) = source.folder_film(account, current.parent_id.as_ref(), current.category)
    else {
        return (Vec::new(), single_item_queue(current));
    };
    let mut sorted = sort_media_entries(local.items, order);
    if let Some(item) = sorted
        .iter_mut()
        .find(|item| item.entry_id == current.entry_id)
    {
        item.width = current.width.or(item.width);
        item.height = current.height.or(item.height);
    }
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
    prefetch: NeighborPrefetch,
    initial_entry: MediaEntryRef,
    order: FilmOrder,
    local_seed: Vec<MediaEntryRef>,
) {
    if initial_entry.category == MediaCategory::NoPreview {
        record.mark_siblings_loaded();
        return;
    }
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
            let sorted = sort_media_entries(collected, order);
            if sorted.iter().any(|i| i.entry_id == current.entry_id) {
                let queue = center_window(sorted, &current.entry_id, true);
                apply_and_emit_film(&record, &prefetch, queue);
            }
            break;
        }
        pages += 1;
        let Ok(SiblingsPage {
            items: page,
            next_cursor,
        }) = sibling_source
            .siblings_page(
                &record.account,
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
            let sorted = sort_media_entries(remote_items, order);
            if sorted.iter().any(|i| i.entry_id == current.entry_id) {
                let queue = center_window(sorted, &current.entry_id, false);
                apply_and_emit_film(&record, &prefetch, queue);
            }
            break;
        };
        // A replayed cursor means a broken chain; stop and fall back (§6.7.3.5).
        if !seen_cursors.insert(next.clone()) {
            let current = record.current_entry();
            apply_and_emit_film(&record, &prefetch, single_item_queue(&current));
            break;
        }
        let current = record.current_entry();
        let collected = if local_seed.is_empty() {
            remote_items.clone()
        } else {
            merge_local_and_remote(&local_seed, &remote_items)
        };
        let sorted = sort_media_entries(collected, order);
        if sorted.iter().any(|i| i.entry_id == current.entry_id) {
            let queue = center_window(sorted, &current.entry_id, true);
            apply_and_emit_film(&record, &prefetch, queue);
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

fn apply_and_emit_film(
    record: &Arc<SessionRecord>,
    prefetch: &NeighborPrefetch,
    mut queue: FilmQueue,
) {
    {
        let mut core = crate::shared::sync::lock(&record.core);
        if record.is_released() {
            return;
        }
        // A switch can commit while the page is being sorted. Keep its entry
        // selected when applying the page to the new generation.
        let current = &core.film.items[core.film.index as usize].entry_id;
        let Some(index) = entry_index(&queue, current) else {
            return;
        };
        queue.index = index;
        core.film = queue.clone();
        if let Some(sender) = &core.subscriber {
            let _ = sender.send(PlaybackEvent {
                session: record.key_with(core.generation),
                kind: PlaybackEventKind::FilmChanged,
                state: Some(core.state.clone()),
                position_ms: Some(core.state.position_ms),
                tracks: None,
                film: Some(queue),
            });
        }
    }
    prefetch.install(record);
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

fn entry_index(film: &FilmQueue, target: &mypikpak_domain::playback::EntryId) -> Option<u32> {
    film.items
        .iter()
        .position(|item| item.entry_id == *target)
        .map(|index| index as u32)
}

pub(super) fn select_entry(
    film: &FilmQueue,
    target: &mypikpak_domain::playback::EntryId,
) -> Option<FilmQueue> {
    let index = entry_index(film, target)?;
    let mut selected = film.clone();
    selected.index = index;
    Some(selected)
}

/// Advances to the sibling at the given offset, without wrapping (M8-R12).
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
