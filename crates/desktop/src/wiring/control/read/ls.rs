//! `ls` command: live folder listing with all pages read in one connection,
//! folders first, limited by `CONTROL_LIST_DEFAULT_ROWS`, streamed in chunks of
//! at most `CONTROL_EVENT_MAX_ROWS` (CLI-R9, CLI-R10).

use mypikpak_core::drive::resolve::ResolvedPath;
use mypikpak_domain::{
    control::{ControlData, ControlErrorCode, ControlOutcome, ControlRow},
    drive::{DriveListQuery, EntryKind, SortDirection, SortField},
    drive_sort::sort_entries,
    limits::CONTROL_LIST_DEFAULT_ROWS,
};

use super::super::errors::{fixed_error, to_control_error};
use super::{
    EventSink, ReadContext, emit_rows_in_chunks, entry_to_row, join_child_path,
    resolve_error_to_control,
};

// reuse-ignore: lists one live folder for the control reply; PathResolver::resolve walks path segments
pub async fn run(
    ctx: &dyn ReadContext,
    session_id: &str,
    folder: Option<&str>,
    limit: Option<u32>,
    sink: &mut dyn EventSink,
) -> (ControlOutcome, u64) {
    let address = folder.unwrap_or("/");
    let (parent_id, base_path) = match ctx.resolve_for_read(session_id, address).await {
        Ok(ResolvedPath::Root) => (None, Some("/".to_owned())),
        Ok(ResolvedPath::Entry(entry)) if entry.kind == EntryKind::Folder => {
            let path = address.starts_with('/').then(|| address.to_owned());
            (Some(entry.id), path)
        }
        Ok(ResolvedPath::Entry(_)) => {
            return (
                ControlOutcome::Error(fixed_error(ControlErrorCode::Usage)),
                0,
            );
        }
        Err(error) => return (ControlOutcome::Error(resolve_error_to_control(error)), 0),
    };

    let mut items = Vec::new();
    let mut cursor = None;
    loop {
        let query = DriveListQuery {
            parent_id: parent_id.clone(),
            cursor,
            folders_first: true,
            ..Default::default()
        };
        let page = match ctx.list_directory(session_id, query).await {
            Ok(page) => page,
            Err(error) => return (ControlOutcome::Error(to_control_error(error)), 0),
        };
        items.extend(page.items);
        cursor = page.next_cursor;
        if cursor.is_none() {
            break;
        }
    }

    sort_entries(&mut items, SortField::ModifiedAt, SortDirection::Desc, true);

    let cap = limit.unwrap_or(CONTROL_LIST_DEFAULT_ROWS) as usize;
    let more = items.len() > cap;
    items.truncate(cap);

    let rows: Vec<ControlRow> = items
        .into_iter()
        .map(|entry| {
            let path = base_path
                .as_deref()
                .map(|parent| join_child_path(parent, &entry.name));
            ControlRow::Entry(entry_to_row(&entry, path))
        })
        .collect();
    let emitted = emit_rows_in_chunks(rows, sink).await;
    (
        ControlOutcome::Data(ControlData::Listed {
            rows: emitted,
            more,
        }),
        emitted,
    )
}
