//! `search` command: queries the same service as the page, waits for nothing
//! that is not built and says so (CLI-R10, CLI-R16).

use mypikpak_domain::{
    control::{ControlData, ControlError, ControlErrorCode, ControlOutcome, ControlRow, EntryRow},
    limits::CONTROL_LIST_DEFAULT_ROWS,
    search::{CoverageSource, SearchFilter, SearchHit},
};

use super::super::errors::to_control_error;
use super::{EventSink, ReadContext, emit_rows_in_chunks, join_child_path};

// reuse-ignore: queries the search service and streams hits; ls::run lists one folder
pub async fn run(
    ctx: &dyn ReadContext,
    session_id: &str,
    text: &str,
    filter: Option<SearchFilter>,
    limit: Option<u32>,
    sink: &mut dyn EventSink,
) -> (ControlOutcome, u64) {
    let cap = limit.unwrap_or(CONTROL_LIST_DEFAULT_ROWS) as usize;
    let mut rows = Vec::new();
    let mut cursor: Option<String> = None;
    let mut more = false;
    let mut first_page = true;

    loop {
        let page = match ctx
            .search_query(session_id, text, filter, cursor.as_deref())
            .await
        {
            Ok(page) => page,
            Err(error) => return (ControlOutcome::Error(to_control_error(error)), 0),
        };
        if first_page && page.coverage.source == CoverageSource::None {
            return (
                ControlOutcome::Error(ControlError::new(
                    ControlErrorCode::Failed,
                    "The search index has not been built yet.",
                    "Open MyPikPak to build the search index.",
                )),
                0,
            );
        }
        first_page = false;
        rows.extend(page.hits.into_iter().map(hit_to_row));
        cursor = page.next_cursor;
        if rows.len() > cap {
            more = true;
            rows.truncate(cap);
            break;
        }
        if cursor.is_none() {
            break;
        }
        if rows.len() == cap {
            more = true;
            break;
        }
    }

    let emitted = emit_rows_in_chunks(rows, sink).await;
    (
        ControlOutcome::Data(ControlData::Listed {
            rows: emitted,
            more,
        }),
        emitted,
    )
}

// reuse-ignore: maps a search hit onto a control row; ls maps DriveEntry
fn hit_to_row(hit: SearchHit) -> ControlRow {
    let path = (!hit.location_label.is_empty()).then(|| {
        let base = if hit.location_label.starts_with('/') {
            hit.location_label.clone()
        } else {
            format!("/{}", hit.location_label)
        };
        join_child_path(&base, &hit.entry.name)
    });
    ControlRow::Entry(EntryRow {
        id: hit.entry.id,
        name: hit.entry.name,
        category: hit.entry.category,
        path,
        size_bytes: hit.entry.size_bytes,
        modified_at: hit.entry.modified_at,
    })
}
