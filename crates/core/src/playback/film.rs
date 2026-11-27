use std::{collections::HashSet, sync::Arc};

use mypikpak_domain::{
    error::DomainError,
    playback::{FilmQueue, MediaEntryRef, PlaybackEvent, PlaybackEventKind},
};

use crate::session::SessionService;

use super::{
    ports::{SiblingSource, SiblingsPage},
    session::SessionRecord,
};

pub const FILM_QUEUE_LIMIT: usize = 5_000;
/// M8A-41: hard bound on sibling page fetches; beyond it the collected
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

/// PERF-F05: streams sibling pages in the background after `open` returns,
/// updating `record`'s `FilmQueue` as page 1 and continuation pages arrive.
pub(super) async fn stream_into_record(
    sibling_source: Arc<dyn SiblingSource>,
    session: Arc<SessionService>,
    record: Arc<SessionRecord>,
    account: String,
    initial_entry: MediaEntryRef,
) {
    let mut items: Vec<MediaEntryRef> = Vec::new();
    let mut seen_cursors = HashSet::new();
    let mut cursor: Option<String> = None;
    let mut pages = 0usize;

    loop {
        if record.is_released() || !owner_still_active(&session, &record) {
            break;
        }
        if pages >= FILM_PAGE_CAP {
            let current = record.current_entry();
            if items.iter().any(|i| i.entry_id == current.entry_id) {
                let queue = center_window(items, &current.entry_id, true);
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
        items.extend(page);
        let Some(next) = next_cursor else {
            let current = record.current_entry();
            if items.iter().any(|i| i.entry_id == current.entry_id) {
                let queue = center_window(items, &current.entry_id, false);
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
        if items.iter().any(|i| i.entry_id == current.entry_id) {
            let queue = center_window(items.clone(), &current.entry_id, true);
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
