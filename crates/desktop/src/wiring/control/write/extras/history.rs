//! CLI-R18 read-only `history` command.

use mypikpak_core::playback::{HISTORY_MAX_LIST_PAGES, to_drive_category};
use mypikpak_domain::{
    control::{ControlOutcome, ControlRow, EntryRow, HistoryRow},
    drive::EntryCategory,
    limits::CONTROL_LIST_DEFAULT_ROWS,
};

use super::ExtrasContext;
use crate::wiring::control::{
    areas::Call, errors::to_control_error, read::EventSink, write::common::finish_listed,
};

// reuse-ignore: CLI control handler/adapter for run_history_list; distinct from run_archive_list
pub(super) async fn run_history_list(
    ctx: &dyn ExtrasContext,
    call: &Call<'_>,
    limit: Option<u32>,
    sink: &mut dyn EventSink,
) -> (ControlOutcome, u64) {
    let cap = limit.unwrap_or(CONTROL_LIST_DEFAULT_ROWS) as usize;
    let mut token: Option<String> = None;
    let mut rows = Vec::new();
    let mut more = false;
    let mut pages = 0usize;

    loop {
        if pages >= HISTORY_MAX_LIST_PAGES {
            more = token.is_some();
            break;
        }
        pages += 1;
        let page = match ctx
            .list_history_page(call.session_id, token.as_deref())
            .await
        {
            Ok(page) => page,
            Err(error) => return (ControlOutcome::Error(to_control_error(error)), 0),
        };
        for event in page.events {
            if rows.len() >= cap {
                more = true;
                break;
            }
            let (id, name, category, size_bytes, modified_at) = match event.entry {
                Some(entry) => (
                    entry.entry_id.0,
                    entry.entry_name,
                    to_drive_category(entry.category),
                    entry.size_bytes,
                    entry.modified_at,
                ),
                None => (
                    event.file_id,
                    String::new(),
                    EntryCategory::Video,
                    None,
                    None,
                ),
            };
            rows.push(ControlRow::History(HistoryRow {
                entry: EntryRow {
                    id: Some(id),
                    name,
                    category,
                    path: None,
                    size_bytes,
                    modified_at,
                    purge_at: None,
                    old_path: None,
                    starred: None,
                },
                position_ms: Some(event.play_seconds.saturating_mul(1_000)),
                duration_ms: Some(event.play_duration.saturating_mul(1_000)),
                played_at: (!event.updated_time.is_empty()).then_some(event.updated_time),
            }));
        }
        if more {
            break;
        }
        token = page.next_page_token;
        if token.is_none() {
            break;
        }
    }

    finish_listed(rows, more, sink).await
}
