//! CLI-R17 `find`: scans the local index on the read pool, keeps only sorted
//! ids, then loads and streams rows 500 at a time (Ruling 3, B5, B6).

use std::sync::Arc;

use mypikpak_core::{
    drive::{
        DriveService,
        resolve::{ResolveError, ResolvedPath},
    },
    search::{FindHits, FindQuery, FindSortOrder, IndexedRow, SearchService, fold_name},
};
use mypikpak_domain::{
    control::{
        ControlData, ControlError, ControlErrorCode, ControlOutcome, ControlRequest, ControlRow,
        EntryRow, FindSort,
    },
    error::DomainError,
    limits::{CONTROL_EVENT_MAX_ROWS, CONTROL_LIST_DEFAULT_ROWS},
    time::{format_rfc3339_utc_ms, parse_rfc3339_utc_ms},
};

use super::super::{
    areas::Call,
    errors::{fixed_error, to_control_error},
    read::{BoxFuture, EventSink, join_child_path, resolve_error_to_control},
};
use crate::wiring::AppState;

const INDEX_ROOT_LABEL: &str = "全部文件";

/// Narrow services required by `find` (CLI-R17).
pub trait FindContext: Send + Sync {
    // reuse-ignore: FindContext wrapper over PathResolver::for_read
    fn resolve_for_read(
        &self,
        session_id: &str,
        address: &str,
    ) -> BoxFuture<'_, Result<ResolvedPath, ResolveError>>;

    // reuse-ignore: FindContext wrapper over SearchService::find_ids on the read pool
    fn find_ids(
        &self,
        session_id: &str,
        query: FindQuery,
    ) -> BoxFuture<'_, Result<Option<FindHits>, DomainError>>;

    // reuse-ignore: FindContext wrapper over SearchService::find_rows on the read pool
    fn find_rows(
        &self,
        session_id: &str,
        entry_ids: Vec<String>,
    ) -> BoxFuture<'_, Result<Vec<IndexedRow>, DomainError>>;
}

/// `AppState` adapter for `find`.
pub struct AppFind {
    drive: Arc<DriveService>,
    search: Arc<SearchService>,
}

impl AppFind {
    pub fn from_state(state: &AppState) -> Self {
        Self {
            drive: Arc::clone(&state.drive),
            search: Arc::clone(&state.search),
        }
    }
}

impl FindContext for AppFind {
    fn resolve_for_read(&self, session: &str, path: &str) -> super::common::ResolveFuture<'_> {
        super::common::resolve_for_read(&self.drive, &self.search, session, path)
    }

    fn find_ids(
        &self,
        session_id: &str,
        query: FindQuery,
    ) -> BoxFuture<'_, Result<Option<FindHits>, DomainError>> {
        let search = Arc::clone(&self.search);
        let session_id = session_id.to_owned();
        Box::pin(async move {
            mypikpak_core::tasks::spawn_blocking(move || search.find_ids(&session_id, &query))
                .await
                .map_err(|_| DomainError::StorageFailed)?
        })
    }

    fn find_rows(
        &self,
        session_id: &str,
        entry_ids: Vec<String>,
    ) -> BoxFuture<'_, Result<Vec<IndexedRow>, DomainError>> {
        let search = Arc::clone(&self.search);
        let session_id = session_id.to_owned();
        Box::pin(async move {
            mypikpak_core::tasks::spawn_blocking(move || search.find_rows(&session_id, &entry_ids))
                .await
                .map_err(|_| DomainError::StorageFailed)?
        })
    }
}

/// Runs `ControlRequest::Find`; any other variant answers `UnknownRequest`.
// reuse-ignore: CLI control handler/adapter for run; distinct from run_duplicates
pub async fn run(
    ctx: &dyn FindContext,
    call: &Call<'_>,
    request: &ControlRequest,
    sink: &mut dyn EventSink,
) -> (ControlOutcome, u64) {
    let ControlRequest::Find {
        folder,
        name,
        filter,
        larger,
        smaller,
        older,
        newer,
        sort,
        limit,
    } = request
    else {
        return (
            ControlOutcome::Error(fixed_error(ControlErrorCode::UnknownRequest)),
            0,
        );
    };

    let older_than_ms = match parse_optional_utc(older.as_deref(), "--older") {
        Ok(value) => value,
        Err(error) => return (ControlOutcome::Error(error), 0),
    };
    let newer_than_ms = match parse_optional_utc(newer.as_deref(), "--newer") {
        Ok(value) => value,
        Err(error) => return (ControlOutcome::Error(error), 0),
    };

    let folder_id = match folder.as_deref() {
        Some(address) => match ctx.resolve_for_read(call.session_id, address).await {
            Ok(ResolvedPath::Root) => None,
            Ok(ResolvedPath::Entry(id)) => Some(id.id.0),
            Err(error) => return (ControlOutcome::Error(resolve_error_to_control(error)), 0),
        },
        None => None,
    };

    let query = FindQuery {
        folder_id,
        folded_name: name
            .as_deref()
            .map(fold_name)
            .filter(|folded| !folded.is_empty()),
        filter: *filter,
        min_size_bytes: *larger,
        max_size_bytes: *smaller,
        older_than_ms,
        newer_than_ms,
        sort: match sort {
            FindSort::Size => FindSortOrder::Size,
            FindSort::Date => FindSortOrder::Date,
            FindSort::Name => FindSortOrder::Name,
        },
        limit: limit.unwrap_or(CONTROL_LIST_DEFAULT_ROWS) as usize,
    };

    // B5: no index returns the same error as `search` without starting a build.
    let Some(hits) = (match ctx.find_ids(call.session_id, query).await {
        Ok(value) => value,
        Err(error) => return (ControlOutcome::Error(to_control_error(error)), 0),
    }) else {
        return (
            ControlOutcome::Error(ControlError::new(
                ControlErrorCode::Failed,
                "The search index has not been built yet.",
                "Open MyPikPak to build the search index.",
            )),
            0,
        );
    };

    // B6: load and emit rows in batches of CONTROL_EVENT_MAX_ROWS (500).
    let mut emitted = 0u64;
    for chunk in hits.entry_ids.chunks(CONTROL_EVENT_MAX_ROWS) {
        let rows = match ctx.find_rows(call.session_id, chunk.to_vec()).await {
            Ok(rows) => rows,
            Err(error) => return (ControlOutcome::Error(to_control_error(error)), emitted),
        };
        let events: Vec<ControlRow> = rows.into_iter().map(indexed_to_row).collect();
        let count = events.len() as u64;
        if events.is_empty() {
            continue;
        }
        if !sink.send_rows(events).await {
            break;
        }
        emitted += count;
    }

    (
        ControlOutcome::Data(ControlData::Listed {
            rows: emitted,
            more: hits.more,
        }),
        emitted,
    )
}

fn parse_optional_utc(value: Option<&str>, flag: &str) -> Result<Option<i64>, ControlError> {
    let Some(raw) = value else {
        return Ok(None);
    };
    parse_rfc3339_utc_ms(Some(raw)).map(Some).ok_or_else(|| {
        ControlError::new(
            ControlErrorCode::Usage,
            format!("Invalid UTC timestamp for {flag}."),
            "Use RFC 3339 UTC format, for example 2026-01-01T00:00:00Z.",
        )
    })
}

fn indexed_to_row(row: IndexedRow) -> ControlRow {
    let base = row
        .location_label
        .strip_prefix(INDEX_ROOT_LABEL)
        .unwrap_or(row.location_label.as_str());
    let base = if base.is_empty() {
        "/"
    } else if base.starts_with('/') {
        base
    } else {
        row.location_label.as_str()
    };
    let path = if base == "/" {
        format!("/{}", row.display_name)
    } else if base.starts_with('/') {
        join_child_path(base, &row.display_name)
    } else {
        join_child_path(&format!("/{base}"), &row.display_name)
    };
    ControlRow::Entry(EntryRow {
        id: row.entry_id,
        name: row.display_name,
        category: row.category,
        path: Some(path),
        size_bytes: row.size_bytes,
        modified_at: row.modified_at_ms.map(format_rfc3339_utc_ms),
        old_path: None,
        starred: Some(row.starred),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use mypikpak_domain::{
        drive::{EntryCategory, EntryKind},
        search::SearchFilter,
    };
    use std::sync::Mutex;

    struct FakeFindContext {
        resolve: Mutex<Option<Result<ResolvedPath, ResolveError>>>,
        entries: Vec<IndexedRow>,
        has_index: bool,
        queries: Mutex<Vec<FindQuery>>,
        row_batches: Mutex<Vec<Vec<String>>>,
    }

    impl FakeFindContext {
        fn new(entries: Vec<IndexedRow>) -> Self {
            Self {
                resolve: Mutex::new(None),
                entries,
                has_index: true,
                queries: Mutex::new(Vec::new()),
                row_batches: Mutex::new(Vec::new()),
            }
        }
    }

    impl FindContext for FakeFindContext {
        fn resolve_for_read(
            &self,
            _session_id: &str,
            _address: &str,
        ) -> BoxFuture<'_, Result<ResolvedPath, ResolveError>> {
            let result = self
                .resolve
                .lock()
                .unwrap()
                .take()
                .unwrap_or(Ok(ResolvedPath::Root));
            Box::pin(async move { result })
        }

        fn find_ids(
            &self,
            _session_id: &str,
            query: FindQuery,
        ) -> BoxFuture<'_, Result<Option<FindHits>, DomainError>> {
            self.queries.lock().unwrap().push(query.clone());
            if !self.has_index {
                return Box::pin(async { Ok(None) });
            }
            let mut matched: Vec<&IndexedRow> = self
                .entries
                .iter()
                .filter(|row| {
                    if let Some(folder_id) = query.folder_id.as_deref()
                        && !row.ancestor_ids.iter().any(|id| id == folder_id)
                    {
                        return false;
                    }
                    if let Some(name) = query.folded_name.as_deref()
                        && !row.folded_name.contains(name)
                    {
                        return false;
                    }
                    if let Some(min) = query.min_size_bytes
                        && row.size_bytes.unwrap_or(0) < min
                    {
                        return false;
                    }
                    if let Some(max) = query.max_size_bytes
                        && row.size_bytes.unwrap_or(u64::MAX) > max
                    {
                        return false;
                    }
                    if let Some(older) = query.older_than_ms
                        && row.modified_at_ms.is_none_or(|ms| ms >= older)
                    {
                        return false;
                    }
                    if let Some(newer) = query.newer_than_ms
                        && row.modified_at_ms.is_none_or(|ms| ms <= newer)
                    {
                        return false;
                    }
                    true
                })
                .collect();
            match query.sort {
                FindSortOrder::Size => {
                    matched.sort_by(|a, b| {
                        b.size_bytes
                            .unwrap_or(0)
                            .cmp(&a.size_bytes.unwrap_or(0))
                            .then_with(|| a.entry_id.cmp(&b.entry_id))
                    });
                }
                FindSortOrder::Date => {
                    let modified = |row: &IndexedRow| row.modified_at_ms.unwrap_or(-1);
                    matched.sort_by(|a, b| {
                        modified(b)
                            .cmp(&modified(a))
                            .then_with(|| a.entry_id.cmp(&b.entry_id))
                    });
                }
                FindSortOrder::Name => {
                    matched.sort_by(|a, b| {
                        a.folded_name
                            .cmp(&b.folded_name)
                            .then_with(|| a.entry_id.cmp(&b.entry_id))
                    });
                }
            }
            let more = matched.len() > query.limit;
            matched.truncate(query.limit);
            let entry_ids = matched
                .into_iter()
                .map(|row| row.entry_id.clone())
                .collect();
            Box::pin(async move { Ok(Some(FindHits { entry_ids, more })) })
        }

        fn find_rows(
            &self,
            _session_id: &str,
            entry_ids: Vec<String>,
        ) -> BoxFuture<'_, Result<Vec<IndexedRow>, DomainError>> {
            self.row_batches.lock().unwrap().push(entry_ids.clone());
            let rows = entry_ids
                .into_iter()
                .filter_map(|id| self.entries.iter().find(|r| r.entry_id == id).cloned())
                .collect();
            Box::pin(async move { Ok(rows) })
        }
    }

    use super::super::common::CollectingSink;

    fn entry(
        id: &str,
        name: &str,
        size: u64,
        modified_ms: i64,
        ancestors: &[&str],
        label: &str,
    ) -> IndexedRow {
        IndexedRow {
            width: None,
            height: None,
            entry_id: id.to_owned(),
            parent_id: ancestors.last().map(|s| (*s).to_owned()),
            display_name: name.to_owned(),
            folded_name: fold_name(name),
            entry_kind: EntryKind::File,
            category: EntryCategory::Video,
            size_bytes: Some(size),
            content_hash: None,
            modified_at_ms: Some(modified_ms),
            created_at_ms: None,
            starred: false,
            location_label: label.to_owned(),
            ancestor_ids: ancestors.iter().map(|s| (*s).to_owned()).collect(),
        }
    }

    fn call() -> Call<'static> {
        Call {
            session_id: "s-1",
            account_scope: "acct-1",
        }
    }

    #[tokio::test]
    async fn cli_r17_find_reads_by_size_age_and_name() {
        let older_ms = parse_rfc3339_utc_ms(Some("2025-06-01T00:00:00Z")).unwrap();
        let newer_ms = parse_rfc3339_utc_ms(Some("2026-06-01T00:00:00Z")).unwrap();
        let ctx = FakeFindContext::new(vec![
            entry("old-big", "MovieA.mkv", 2_000, older_ms, &[], "全部文件"),
            entry("new-big", "MovieB.mkv", 3_000, newer_ms, &[], "全部文件"),
            entry("old-small", "MovieC.mkv", 100, older_ms, &[], "全部文件"),
            entry("other", "Notes.txt", 4_000, older_ms, &[], "全部文件"),
        ]);
        let mut sink = CollectingSink::default();
        let req = ControlRequest::Find {
            folder: None,
            name: Some("MOVIE".into()),
            filter: Some(SearchFilter::Video),
            larger: Some(500),
            smaller: Some(5_000),
            older: Some("2026-01-01T00:00:00Z".into()),
            newer: Some("2025-01-01T00:00:00Z".into()),
            sort: FindSort::Size,
            limit: Some(10),
        };
        let (outcome, items) = run(&ctx, &call(), &req, &mut sink).await;
        assert_eq!(
            outcome,
            ControlOutcome::Data(ControlData::Listed {
                rows: 1,
                more: false,
            })
        );
        assert_eq!(items, 1);
        assert_eq!(sink.rows.len(), 1);
        match &sink.rows[0] {
            ControlRow::Entry(row) => {
                assert_eq!(row.id, "old-big");
                assert_eq!(row.path.as_deref(), Some("/MovieA.mkv"));
                assert_eq!(row.size_bytes, Some(2_000));
                assert_eq!(row.modified_at.as_deref(), Some("2025-06-01T00:00:00.000Z"));
            }
            _ => panic!("expected entry row"),
        }
        let recorded = ctx.queries.lock().unwrap();
        assert_eq!(recorded[0].folded_name.as_deref(), Some("movie"));
        assert_eq!(recorded[0].min_size_bytes, Some(500));
        assert_eq!(recorded[0].max_size_bytes, Some(5_000));
    }

    #[tokio::test]
    async fn cli_r17_find_below_a_folder_only() {
        let ts = parse_rfc3339_utc_ms(Some("2026-02-01T00:00:00Z")).unwrap();
        let ctx = FakeFindContext::new(vec![
            entry(
                "in-child",
                "a.mkv",
                100,
                ts,
                &["target", "sub"],
                "全部文件/Target/Sub",
            ),
            entry("outside", "b.mkv", 200, ts, &["other"], "全部文件/Other"),
        ]);
        *ctx.resolve.lock().unwrap() = Some(Ok(ResolvedPath::Entry(
            mypikpak_domain::drive::DriveEntry {
                id: mypikpak_domain::drive::EntryId("target".into()),
                name: "Target".into(),
                kind: mypikpak_domain::drive::EntryKind::Folder,
                category: mypikpak_domain::drive::EntryCategory::Folder,
                size_bytes: None,
                content_hash: None,
                modified_at: None,
                created_at: None,
                width: None,
                height: None,
                starred: false,
            },
        )));
        let mut sink = CollectingSink::default();
        let req = ControlRequest::Find {
            folder: Some("/Target".into()),
            name: None,
            filter: None,
            larger: None,
            smaller: None,
            older: None,
            newer: None,
            sort: FindSort::Name,
            limit: None,
        };
        let (outcome, _) = run(&ctx, &call(), &req, &mut sink).await;
        assert_eq!(
            outcome,
            ControlOutcome::Data(ControlData::Listed {
                rows: 1,
                more: false,
            })
        );
        match &sink.rows[0] {
            ControlRow::Entry(row) => {
                assert_eq!(row.id, "in-child");
                assert_eq!(row.path.as_deref(), Some("/Target/Sub/a.mkv"));
            }
            _ => panic!("expected entry row"),
        }
        let batches = ctx.row_batches.lock().unwrap();
        assert_eq!(batches.len(), 1);
        assert_eq!(batches[0], vec!["in-child".to_owned()]);
    }
}
