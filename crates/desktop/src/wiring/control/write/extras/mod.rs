//! CLI-R18 `extras`: `star`/`unstar`, `duplicates`, `archive list|status|unpack`,
//! and read-only `history`.

use std::sync::Arc;

use mypikpak_core::{
    cloud::{
        ArchiveIssueInput, ArchiveListInput, ArchiveListing, CloudService, ExtractInput,
        ExtractStart, ExtractStatusView, state::POLL_INTERVAL_MS,
    },
    drive::{
        DriveService,
        resolve::{ResolveError, ResolvedPath},
    },
    duplicates::{DuplicateVerification, DuplicatesService},
    playback::HistoryService,
    retry::sleep_ms,
    search::SearchService,
    tasks::{TaskRegistry, TaskScope},
};
use mypikpak_domain::{
    cloud::ArchiveExtractState,
    control::{ControlOutcome, ControlRequest},
    drive::{BatchItemResult, DriveEntryDetail, EntryId},
    duplicates::{DuplicateQuery, DuplicateResult, KeepRule},
    error::DomainError,
    playback::ServerPlayPage,
    transfers::OperationId,
};

use super::super::{
    areas::Call,
    errors::fixed_error,
    gauge::busy_gauge,
    read::{BoxFuture, EventSink},
};
use crate::wiring::AppState;
use mypikpak_domain::control::ControlErrorCode;

/// Narrow services required by `extras` (CLI-R18).
mod archive;
mod duplicates;
mod history;
mod star;

use archive::{run_archive_list, run_archive_status, run_unpack};
use duplicates::run_duplicates;
use history::run_history_list;
use star::run_star;

#[cfg(test)]
mod tests;
pub trait ExtrasContext: Send + Sync {
    // reuse-ignore: ExtrasContext wrapper over PathResolver::for_read
    fn resolve_for_read(
        &self,
        session_id: &str,
        address: &str,
    ) -> BoxFuture<'_, Result<ResolvedPath, ResolveError>>;

    // reuse-ignore: ExtrasContext wrapper over PathResolver::for_write
    fn resolve_for_write(
        &self,
        session_id: &str,
        address: &str,
    ) -> BoxFuture<'_, Result<ResolvedPath, ResolveError>>;

    // reuse-ignore: ExtrasContext wrapper over DriveService::get_entry for archive parent lookup (F2)
    fn get_entry(
        &self,
        session_id: &str,
        id: &EntryId,
    ) -> BoxFuture<'_, Result<DriveEntryDetail, DomainError>>;

    // reuse-ignore: ExtrasContext wrapper over DriveService::set_starred
    fn set_starred(
        &self,
        session_id: &str,
        request_id: &str,
        entry_ids: Vec<EntryId>,
        starred: bool,
    ) -> BoxFuture<'_, Result<Vec<BatchItemResult>, DomainError>>;

    // reuse-ignore: ExtrasContext wrapper over DuplicatesService::find_cli (B10)
    fn find_duplicates(
        &self,
        session_id: &str,
        search_id: &str,
        query: DuplicateQuery,
    ) -> BoxFuture<'_, Result<DuplicateResult, DomainError>>;

    // reuse-ignore: ExtrasContext wrapper over DuplicatesService::keep_rules
    fn duplicate_keep_rules(
        &self,
        session_id: &str,
    ) -> BoxFuture<'_, Result<Vec<KeepRule>, DomainError>>;

    // reuse-ignore: ExtrasContext wrapper over DuplicatesService::verify
    fn verify_duplicates(
        &self,
        session_id: &str,
        entry_ids: Vec<EntryId>,
    ) -> BoxFuture<'_, Result<Vec<DuplicateVerification>, DomainError>>;

    // reuse-ignore: ExtrasContext wrapper over CloudService::list_entries
    fn list_archive(
        &self,
        session_id: &str,
        input: ArchiveListInput,
    ) -> BoxFuture<'_, Result<ArchiveListing, DomainError>>;

    // reuse-ignore: ExtrasContext wrapper over CloudService::issue_operation_id
    fn issue_extract_operation(
        &self,
        session_id: &str,
        input: ArchiveIssueInput,
    ) -> BoxFuture<'_, Result<OperationId, DomainError>>;

    // reuse-ignore: ExtrasContext wrapper over CloudService::start_extract
    fn start_extract(
        &self,
        session_id: &str,
        input: ExtractInput,
    ) -> BoxFuture<'_, Result<ExtractStart, DomainError>>;

    // reuse-ignore: ExtrasContext wrapper over CloudService::get_extract_status
    fn extract_status(
        &self,
        session_id: &str,
        operation_id: &OperationId,
    ) -> BoxFuture<'_, Result<ExtractStatusView, DomainError>>;

    // reuse-ignore: spawns a gauge-guarded background watcher for an accepted unpack (B3)
    fn watch_extract(&self, session_id: String, account_scope: String, operation_id: OperationId);

    // reuse-ignore: ExtrasContext read-only wrapper over HistoryService::list_server_page
    fn list_history_page(
        &self,
        session_id: &str,
        page_token: Option<&str>,
    ) -> BoxFuture<'_, Result<ServerPlayPage, DomainError>>;

    // reuse-ignore: pause between extract status polls; production sleeps POLL_INTERVAL_MS
    fn poll_wait(&self) -> BoxFuture<'_, ()>;
}

/// `AppState` adapter for `extras`.
pub struct AppExtras {
    drive: Arc<DriveService>,
    search: Arc<SearchService>,
    duplicates: Option<Arc<DuplicatesService>>,
    cloud: Arc<CloudService>,
    play_history: Arc<HistoryService>,
    tasks: TaskRegistry,
}

impl AppExtras {
    pub fn from_state(state: &AppState) -> Self {
        Self {
            drive: Arc::clone(&state.drive),
            search: Arc::clone(&state.search),
            duplicates: state.duplicates.clone(),
            cloud: Arc::clone(&state.cloud),
            play_history: Arc::clone(&state.play_history),
            tasks: state.tasks.clone(),
        }
    }
}

impl ExtrasContext for AppExtras {
    fn resolve_for_read(
        &self,
        session_id: &str,
        address: &str,
    ) -> super::common::ResolveFuture<'_> {
        super::common::resolve_for_read(&self.drive, &self.search, session_id, address)
    }

    fn resolve_for_write(
        &self,
        session_id: &str,
        address: &str,
    ) -> super::common::ResolveFuture<'_> {
        super::common::resolve_for_write(&self.drive, &self.search, session_id, address)
    }

    fn get_entry(
        &self,
        session_id: &str,
        id: &EntryId,
    ) -> BoxFuture<'_, Result<DriveEntryDetail, DomainError>> {
        let drive = Arc::clone(&self.drive);
        let session_id = session_id.to_owned();
        let id = id.clone();
        Box::pin(async move { drive.get_entry(&session_id, &id).await })
    }

    fn set_starred(
        &self,
        session_id: &str,
        request_id: &str,
        entry_ids: Vec<EntryId>,
        starred: bool,
    ) -> BoxFuture<'_, Result<Vec<BatchItemResult>, DomainError>> {
        let drive = Arc::clone(&self.drive);
        let session_id = session_id.to_owned();
        let request_id = request_id.to_owned();
        Box::pin(async move {
            drive
                .set_starred(&session_id, &request_id, entry_ids, starred)
                .await
        })
    }

    fn find_duplicates(
        &self,
        session_id: &str,
        search_id: &str,
        query: DuplicateQuery,
    ) -> BoxFuture<'_, Result<DuplicateResult, DomainError>> {
        let duplicates = self.duplicates.clone();
        let session_id = session_id.to_owned();
        let search_id = search_id.to_owned();
        Box::pin(async move {
            let Some(service) = duplicates else {
                return Err(DomainError::UnsupportedCapability);
            };
            mypikpak_core::tasks::spawn_blocking(move || {
                service.find_cli(&session_id, &search_id, &query)
            })
            .await
            .map_err(|_| DomainError::StorageFailed)?
        })
    }

    fn duplicate_keep_rules(
        &self,
        session_id: &str,
    ) -> BoxFuture<'_, Result<Vec<KeepRule>, DomainError>> {
        let duplicates = self.duplicates.clone();
        let session_id = session_id.to_owned();
        Box::pin(async move {
            let Some(service) = duplicates else {
                return Err(DomainError::UnsupportedCapability);
            };
            mypikpak_core::tasks::spawn_blocking(move || service.keep_rules(&session_id))
                .await
                .map_err(|_| DomainError::StorageFailed)?
        })
    }

    fn verify_duplicates(
        &self,
        session_id: &str,
        entry_ids: Vec<EntryId>,
    ) -> BoxFuture<'_, Result<Vec<DuplicateVerification>, DomainError>> {
        let duplicates = self.duplicates.clone();
        let session_id = session_id.to_owned();
        Box::pin(async move {
            let Some(service) = duplicates else {
                return Err(DomainError::UnsupportedCapability);
            };
            service.verify(&session_id, entry_ids).await
        })
    }

    fn list_archive(
        &self,
        session_id: &str,
        input: ArchiveListInput,
    ) -> BoxFuture<'_, Result<ArchiveListing, DomainError>> {
        let cloud = Arc::clone(&self.cloud);
        let session_id = session_id.to_owned();
        Box::pin(async move { cloud.list_entries(&session_id, input).await })
    }

    fn issue_extract_operation(
        &self,
        session_id: &str,
        input: ArchiveIssueInput,
    ) -> BoxFuture<'_, Result<OperationId, DomainError>> {
        let cloud = Arc::clone(&self.cloud);
        let session_id = session_id.to_owned();
        Box::pin(async move { cloud.issue_operation_id(&session_id, input).await })
    }

    fn start_extract(
        &self,
        session_id: &str,
        input: ExtractInput,
    ) -> BoxFuture<'_, Result<ExtractStart, DomainError>> {
        let cloud = Arc::clone(&self.cloud);
        let session_id = session_id.to_owned();
        Box::pin(async move { cloud.start_extract(&session_id, input).await })
    }

    fn extract_status(
        &self,
        session_id: &str,
        operation_id: &OperationId,
    ) -> BoxFuture<'_, Result<ExtractStatusView, DomainError>> {
        let cloud = Arc::clone(&self.cloud);
        let session_id = session_id.to_owned();
        let operation_id = operation_id.clone();
        Box::pin(async move { cloud.get_extract_status(&session_id, &operation_id).await })
    }

    fn watch_extract(&self, session_id: String, account_scope: String, operation_id: OperationId) {
        let cloud = Arc::clone(&self.cloud);
        let scope = if account_scope.is_empty() {
            TaskScope::Global
        } else {
            self.tasks.account_scope(&account_scope)
        };
        let gauge = busy_gauge();
        let _handle = self
            .tasks
            .spawn("control.archive.watch", scope, async move {
                let _guard = gauge.enter_request();
                loop {
                    sleep_ms(POLL_INTERVAL_MS).await;
                    let Ok(status) = cloud.get_extract_status(&session_id, &operation_id).await
                    else {
                        break;
                    };
                    if status.state != ArchiveExtractState::Extracting {
                        break;
                    }
                }
            });
    }

    fn list_history_page(
        &self,
        session_id: &str,
        page_token: Option<&str>,
    ) -> BoxFuture<'_, Result<ServerPlayPage, DomainError>> {
        let history = Arc::clone(&self.play_history);
        let session_id = session_id.to_owned();
        let page_token = page_token.map(str::to_owned);
        Box::pin(async move {
            history
                .list_server_page(&session_id, page_token.as_deref())
                .await
        })
    }

    fn poll_wait(&self) -> BoxFuture<'_, ()> {
        Box::pin(sleep_ms(POLL_INTERVAL_MS))
    }
}

/// Runs one `extras` request; any other variant answers `UnknownRequest`.
// reuse-ignore: CLI control handler/adapter for run; distinct from run
pub async fn run(
    ctx: &dyn ExtrasContext,
    call: &Call<'_>,
    request: &ControlRequest,
    sink: &mut dyn EventSink,
) -> (ControlOutcome, u64) {
    match request {
        ControlRequest::Star {
            write,
            items,
            starred,
        } => {
            run_star(
                ctx,
                call,
                &write.request_id,
                write.dry_run,
                items,
                *starred,
                sink,
            )
            .await
        }
        ControlRequest::Duplicates {
            folder,
            larger,
            verify,
            limit,
        } => run_duplicates(ctx, call, folder.as_deref(), *larger, *verify, *limit, sink).await,
        ControlRequest::ArchiveList {
            archive,
            inner,
            password,
            limit,
        } => {
            run_archive_list(
                ctx,
                call,
                archive,
                inner.as_deref().unwrap_or(""),
                password.as_ref(),
                *limit,
                sink,
            )
            .await
        }
        ControlRequest::ArchiveStatus { operation } => {
            run_archive_status(ctx, call, operation).await
        }
        ControlRequest::Unpack {
            write,
            archive,
            folder,
            inner,
            password,
            wait,
        } => {
            run_unpack(
                ctx,
                call,
                &write.request_id,
                write.dry_run,
                archive,
                folder.as_deref(),
                inner,
                password.as_ref(),
                *wait,
                sink,
            )
            .await
        }
        ControlRequest::HistoryList { limit } => run_history_list(ctx, call, *limit, sink).await,
        _ => (
            ControlOutcome::Error(fixed_error(ControlErrorCode::UnknownRequest)),
            0,
        ),
    }
}
