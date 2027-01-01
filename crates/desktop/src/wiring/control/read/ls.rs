//! `ls` command: live folder listing with all pages read in one connection,
//! folders first, limited by `CONTROL_LIST_DEFAULT_ROWS`, streamed in chunks of
//! at most `CONTROL_EVENT_MAX_ROWS` (CLI-R9, CLI-R10).

use mypikpak_domain::{
    control::{ControlData, ControlOutcome, ControlRow},
    drive::{SortDirection, SortField},
    drive_sort::sort_entries,
    limits::CONTROL_LIST_DEFAULT_ROWS,
};

use super::super::errors::to_control_error;
use super::{EventSink, ReadContext, emit_rows_in_chunks, entry_to_row, join_child_path};

// reuse-ignore: lists one live folder for the control reply; PathResolver::resolve walks path segments
pub async fn run(
    ctx: &dyn ReadContext,
    session_id: &str,
    folder: Option<&str>,
    limit: Option<u32>,
    sink: &mut dyn EventSink,
) -> (ControlOutcome, u64) {
    let address = folder.unwrap_or("/");
    let (parent_id, base_path) =
        match super::resolve_folder_id(ctx.resolve_for_read(session_id, address).await) {
            Ok(None) => (None, Some("/".to_owned())),
            Ok(Some(id)) => {
                let path = address.starts_with('/').then(|| address.to_owned());
                (Some(id), path)
            }
            Err(error) => return (ControlOutcome::Error(error), 0),
        };

    let mut items = match ctx.list_folder_live(session_id, parent_id.as_ref()).await {
        Ok(items) => items,
        Err(error) => return (ControlOutcome::Error(to_control_error(error)), 0),
    };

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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wiring::control::read::{BoxFuture, EventSink, ReadContext};
    use mypikpak_core::drive::resolve::{ResolveError, ResolvedPath};
    use mypikpak_domain::{
        account::AccountQuota,
        drive::{DriveEntry, DriveEntryDetail, EntryCategory, EntryId, EntryKind},
        error::DomainError,
        search::{SearchFilter, SearchPage},
    };
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct LiveOnlyRead {
        items: Vec<DriveEntry>,
        live_calls: AtomicUsize,
    }

    impl ReadContext for LiveOnlyRead {
        fn index_status(
            &self,
            _: Option<&str>,
        ) -> BoxFuture<'_, Result<crate::wiring::control::IndexStatusSnapshot, DomainError>>
        {
            unreachable!()
        }
        fn quota(&self, _: &str) -> BoxFuture<'_, Result<AccountQuota, DomainError>> {
            unreachable!()
        }
        fn resolve_for_read(
            &self,
            _: &str,
            _: &str,
        ) -> BoxFuture<'_, Result<ResolvedPath, ResolveError>> {
            Box::pin(async { Ok(ResolvedPath::Root) })
        }
        fn list_folder_live(
            &self,
            _: &str,
            _: Option<&EntryId>,
        ) -> BoxFuture<'_, Result<Vec<DriveEntry>, DomainError>> {
            self.live_calls.fetch_add(1, Ordering::AcqRel);
            let items = self.items.clone();
            Box::pin(async move { Ok(items) })
        }
        fn get_entry(
            &self,
            _: &str,
            _: &EntryId,
        ) -> BoxFuture<'_, Result<DriveEntryDetail, DomainError>> {
            unreachable!()
        }
        fn search_query(
            &self,
            _: &str,
            _: &str,
            _: Option<SearchFilter>,
            _: Option<&str>,
        ) -> BoxFuture<'_, Result<SearchPage, DomainError>> {
            unreachable!()
        }
    }

    struct CaptureSink(Vec<ControlRow>);
    impl EventSink for CaptureSink {
        fn send_rows(&mut self, rows: Vec<ControlRow>) -> BoxFuture<'_, bool> {
            self.0.extend(rows);
            Box::pin(async { true })
        }
    }

    #[tokio::test]
    async fn cli_r9_ls_lists_each_item_once() {
        let ctx = LiveOnlyRead {
            items: vec![
                DriveEntry {
                    id: EntryId("a".into()),
                    name: "alpha.mkv".into(),
                    kind: EntryKind::File,
                    category: EntryCategory::Video,
                    size_bytes: Some(10),
                    modified_at: None,
                    created_at: None,
                    starred: false,
                    width: None,
                    height: None,
                    content_hash: None,
                },
                DriveEntry {
                    id: EntryId("b".into()),
                    name: "beta.mkv".into(),
                    kind: EntryKind::File,
                    category: EntryCategory::Video,
                    size_bytes: Some(20),
                    modified_at: None,
                    created_at: None,
                    starred: false,
                    width: None,
                    height: None,
                    content_hash: None,
                },
            ],
            live_calls: AtomicUsize::new(0),
        };
        let mut sink = CaptureSink(Vec::new());
        let (outcome, count) = run(&ctx, "sid", Some("/"), None, &mut sink).await;
        assert_eq!(ctx.live_calls.load(Ordering::Acquire), 1);
        assert_eq!(count, 2);
        assert_eq!(sink.0.len(), 2);
        assert!(matches!(
            outcome,
            ControlOutcome::Data(ControlData::Listed {
                rows: 2,
                more: false
            })
        ));
    }
}
