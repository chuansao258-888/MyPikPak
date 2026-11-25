use std::collections::HashSet;

use mypikpak_domain::playback::{FilmQueue, MediaEntryRef};

use super::ports::{FilmSource, SiblingsPage};

pub const FILM_QUEUE_LIMIT: usize = 5_000;
/// M8A-41: hard bound on sibling page fetches; beyond it the collected
/// prefix is kept (when it contains the current item) and marked truncated.
pub const FILM_PAGE_CAP: usize = 200;

/// M8-R12/M8-R18: one category, the entry's own parent directory, all pages in
/// the source's current order. Any listing failure degrades to the single
/// current item instead of blocking the open.
pub(super) async fn build_queue(
    film_source: &dyn FilmSource,
    account: &str,
    current: &MediaEntryRef,
) -> FilmQueue {
    match collect_all(film_source, account, current).await {
        Some((items, capped)) if items.iter().any(|i| i.entry_id == current.entry_id) => {
            center_window(items, &current.entry_id, capped)
        }
        _ => FilmQueue {
            items: vec![current.clone()],
            index: 0,
            total: 1,
            truncated: false,
        },
    }
}

async fn collect_all(
    film_source: &dyn FilmSource,
    account: &str,
    current: &MediaEntryRef,
) -> Option<(Vec<MediaEntryRef>, bool)> {
    let mut items = Vec::new();
    let mut seen_cursors = HashSet::new();
    let mut cursor: Option<String> = None;
    let mut pages = 0usize;
    loop {
        if pages >= FILM_PAGE_CAP {
            // A provider that never terminates the chain is cut off here; the
            // collected prefix stands as a truncated queue (M8A-41).
            return Some((items, true));
        }
        pages += 1;
        let SiblingsPage {
            items: page,
            next_cursor,
        } = film_source
            .siblings(
                account,
                current.parent_id.as_ref(),
                current.category,
                cursor.as_deref(),
            )
            .await
            .ok()?;
        items.extend(page);
        let Some(next) = next_cursor else {
            return Some((items, false));
        };
        // A replayed cursor means a broken chain; stop and fall back (§6.7.3.5).
        if !seen_cursors.insert(next.clone()) {
            return None;
        }
        cursor = Some(next);
    }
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
