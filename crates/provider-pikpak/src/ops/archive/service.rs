//! Archive browsing and extraction on the core `ArchiveRemote` port.
//!
//! `archive_route` picks one of two routes (spec §2.8). With a virtual root,
//! listing reads ARC-B1 then walks ARC-B3 from that root and extraction is a single
//! `files:batchCopy` (ARC-B5) into the chosen folder, polled through CLD-03
//! (CLD-03 readability of a batchCopy id is NOT_PROVEN, reported). Without
//! one, `archive_decompress` runs ARC-01..03 with the default destination.
//!
//! `global_file_token_invalid` on a chain read drops the chain, re-reads
//! ARC-B1 and repeats the read exactly once; a second expiry is an invalid
//! upstream answer, never a password statement (PV4-10).

use std::sync::Mutex;

use mypikpak_core::{
    cloud::{
        ports::{
            ArchiveListRequest, ArchivePage, ArchiveRemote, CloudFuture, ExtractReceipt,
            ExtractRequest, ExtractStatus,
        },
        state::MAX_ARCHIVE_PATHS,
    },
    retry::run_retry,
    sync::lock,
};
use mypikpak_domain::{
    cloud::{ArchiveEntry, ArchiveExtractState, SecretPassword},
    error::DomainError,
    http::HttpClass,
    session::AccountScope,
    time::parse_rfc3339_utc_ms,
    transfers::OperationId,
};
use serde_json::{Value, json};

use crate::ops::archive::chain::{
    ChainCache, ChainError, ChainMeta, ChainSnapshot, PASSWORD_QUERY, TOKEN_HEADER,
};
use crate::ops::archive::decompress::{self as decompress, DecompressTarget, ambiguous_as_unknown};
use crate::ops::archive::route::{
    ArchiveMeta, ArchiveTask, ArchiveTaskMap, DecompressMeta, ExtractRoute, GroupStop,
    read_archive_meta,
};
use crate::ops::archive::scan::{
    ChainScanner, SelectionContext, is_safe_member_name, list_children, resolve_folder_path,
    selection_ids,
};
use crate::ops::client::{Client, WRITE_BATCH_IDS_MAX, definite_error_code, request};
use crate::transport::{ApiTransport, SecretText, TokioSleeper, sleeper::CoreRetrySleeper};
use crate::wire::{TaskPhase, decode_task};

const RENEW_ONCE_RETRY_POLICY: mypikpak_domain::retry::RetryPolicy =
    crate::transport::tuning::RENEW_ONCE_RETRY_POLICY;

pub struct PikPakArchive<T: ApiTransport> {
    client: Client<T, TokioSleeper>,
    chains: Mutex<ChainCache>,
    operations: Mutex<ArchiveTaskMap>,
    diag: Box<dyn Fn(String) + Send + Sync>,
}

impl<T: ApiTransport> PikPakArchive<T> {
    pub fn new(transport: T) -> Self {
        Self {
            client: Client::new(transport),
            chains: Mutex::new(ChainCache::default()),
            operations: Mutex::new(ArchiveTaskMap::default()),
            diag: Box::new(crate::diag::record),
        }
    }
}

impl<T: ApiTransport> PikPakArchive<T> {
    pub fn with_diag(mut self, sink: impl Fn(String) + Send + Sync + 'static) -> Self {
        self.diag = Box::new(sink);
        self
    }
}

impl<T: ApiTransport> std::fmt::Debug for PikPakArchive<T> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("PikPakArchive")
            .field("chains", &lock(&self.chains))
            .field("mapped_operations", &lock(&self.operations).len())
            .finish()
    }
}

fn password_text(password: Option<&SecretPassword>) -> String {
    password.map_or_else(String::new, |value| value.expose().to_owned())
}

/// Auth and password answers invalidate the chain built on them; the token
/// expiry path is handled by the renew-once loops in `list`/`extract`.
fn drops_chain(error: &DomainError) -> bool {
    matches!(
        error,
        DomainError::AuthExpired
            | DomainError::ArchivePasswordRequired
            | DomainError::ArchivePasswordIncorrect
    )
}

impl<T: ApiTransport> PikPakArchive<T> {
    /// The cached chain of a freshly read detail, or a new one rooted at its
    /// unchanged `params.global_file_root`. No request is sent.
    fn open_chain(
        &self,
        archive_id: &str,
        meta: ChainMeta,
    ) -> Result<(SecretText, ChainSnapshot), ChainError> {
        let mut chains = lock(&self.chains);
        if chains.snapshot(archive_id, &meta.token).is_none() {
            chains.put_root(
                archive_id,
                &meta.token,
                &meta.root_param,
                &meta.archive_name,
            );
        }
        let snapshot = chains
            .snapshot(archive_id, &meta.token)
            .ok_or(ChainError::Domain(DomainError::DriveInvalidResponse))?;
        drop(chains);
        Ok((meta.token, snapshot))
    }

    async fn list(&self, req: ArchiveListRequest) -> Result<ArchivePage, DomainError> {
        let password = password_text(req.password.as_ref());
        // PV4-10 renew-once: attempt 1 may report `TokenExpired`; the retry
        // rebuilds the chain (fresh ARC-B1) and a second expiry is invalid.
        struct RenewState<'a, T: ApiTransport> {
            archive: &'a PikPakArchive<T>,
            req: &'a ArchiveListRequest,
            password: &'a str,
        }
        let mut state = RenewState {
            archive: self,
            req: &req,
            password: &password,
        };
        let sleeper = CoreRetrySleeper::new(self.client.sleeper());
        let result = run_retry(
            &RENEW_ONCE_RETRY_POLICY,
            false,
            &sleeper,
            &mut state,
            |state: &mut RenewState<'_, T>| {
                let archive = state.archive;
                let req = state.req;
                let password = state.password;
                Box::pin(async move {
                    match archive.list_inner(req, password).await {
                        Err(ChainError::TokenExpired) => {
                            lock(&archive.chains).drop_archive(&req.archive_file_id);
                            Err(ChainError::TokenExpired)
                        }
                        other => other,
                    }
                })
            },
            |error| match error {
                ChainError::TokenExpired => HttpClass::Retryable {
                    retry_after_ms: None,
                },
                ChainError::Domain(_) => HttpClass::InvalidInput,
            },
        )
        .await;
        match result {
            Ok(page) => Ok(page),
            Err(ChainError::TokenExpired) => Err(DomainError::DriveInvalidResponse),
            Err(ChainError::Domain(error)) => {
                if drops_chain(&error) {
                    lock(&self.chains).drop_archive(&req.archive_file_id);
                }
                Err(error)
            }
        }
    }

    async fn list_inner(
        &self,
        req: &ArchiveListRequest,
        password: &str,
    ) -> Result<ArchivePage, ChainError> {
        // PV4-05: a paged listing continues on the cached chain of this
        // archive when one exists; only the ARC-B3 page is sent.
        let cached = req
            .cursor
            .as_deref()
            .and_then(|_| lock(&self.chains).newest_for(&req.archive_file_id));
        let (token, snapshot) = match cached {
            Some(cached) => cached,
            None => match read_archive_meta(&self.client, &req.archive_file_id).await? {
                ArchiveMeta::Chain(meta) => self.open_chain(&req.archive_file_id, meta)?,
                ArchiveMeta::Decompress(meta) => {
                    return Ok(self.list_decompress(req, &meta, password).await?);
                }
            },
        };
        let mut scanner = ChainScanner::new(&token, password);
        let folder_id = resolve_folder_path(
            &self.client,
            &self.chains,
            &mut scanner,
            &req.archive_file_id,
            &token,
            &snapshot,
            &req.inner_path,
        )
        .await?;
        let (files, next) = list_children(
            &self.client,
            &folder_id,
            &token,
            password,
            req.cursor.as_deref(),
        )
        .await?;
        let prefix = if req.inner_path.is_empty() {
            String::new()
        } else {
            format!("{}/", req.inner_path.trim_end_matches('/'))
        };
        // Rows without an id and unsafe names (PV4-02) are skipped: one odd
        // member never costs the whole directory.
        let entries = files
            .into_iter()
            .filter(|file| file.id.as_deref().is_some_and(|id| !id.is_empty()))
            .filter_map(|file| {
                let name = file.name.unwrap_or_default();
                if !is_safe_member_name(&name) {
                    return None;
                }
                Some(ArchiveEntry {
                    path: format!("{prefix}{name}"),
                    is_directory: file.kind.as_deref() == Some("drive#folder"),
                    size_bytes: file.size.unwrap_or(0),
                    modified_at_unix_ms: parse_rfc3339_utc_ms(file.modified_time.as_deref()),
                })
            })
            .collect();
        Ok(ArchivePage {
            archive_name: snapshot.archive_name,
            // Encryption is not a proven field of the B-chain response
            // (reported gap); the flag only reflects a carried password.
            encrypted: !password.is_empty(),
            uses_default_destination: false,
            entries,
            next_cursor: next,
        })
    }

    async fn list_decompress(
        &self,
        req: &ArchiveListRequest,
        meta: &DecompressMeta,
        password: &str,
    ) -> Result<ArchivePage, DomainError> {
        // ARC-01 has no paging, so no cursor of this route can exist.
        if req.cursor.is_some() {
            return Err(DomainError::InvalidInput);
        }
        let target = DecompressTarget {
            diag: self.diag.as_ref(),
            archive_id: &req.archive_file_id,
            meta,
            password,
        };
        let rows =
            decompress::list_folder(&self.client, &target, req.inner_path.trim_end_matches('/'))
                .await?;
        Ok(ArchivePage {
            archive_name: meta.archive_name.clone(),
            encrypted: !password.is_empty(),
            uses_default_destination: true,
            entries: rows
                .into_iter()
                .map(|row| ArchiveEntry {
                    path: row.path,
                    is_directory: row.is_directory,
                    size_bytes: row.size_bytes,
                    modified_at_unix_ms: None,
                })
                .collect(),
            next_cursor: None,
        })
    }

    async fn extract(
        &self,
        account: &str,
        req: ExtractRequest,
    ) -> Result<ExtractReceipt, DomainError> {
        // Only a chain extraction names a target folder.
        if req.target_folder_id.is_some() && req.selected_paths.len() > MAX_ARCHIVE_PATHS {
            return Err(DomainError::InvalidInput);
        }
        let password = password_text(req.password.as_ref());
        // Renew-once applies to the reads before the write only; the
        // write itself is sent exactly once (PV-09, PV4-10).
        struct RenewState<'a, T: ApiTransport> {
            archive: &'a PikPakArchive<T>,
            req: &'a ExtractRequest,
            password: &'a str,
        }
        let mut state = RenewState {
            archive: self,
            req: &req,
            password: &password,
        };
        let sleeper = CoreRetrySleeper::new(self.client.sleeper());
        let result = run_retry(
            &RENEW_ONCE_RETRY_POLICY,
            false,
            &sleeper,
            &mut state,
            |state: &mut RenewState<'_, T>| {
                let archive = state.archive;
                let req = state.req;
                let password = state.password;
                Box::pin(async move {
                    match archive.extract_inner(req, password).await {
                        Err(ChainError::TokenExpired) => {
                            lock(&archive.chains).drop_archive(&req.archive_file_id);
                            Err(ChainError::TokenExpired)
                        }
                        other => other,
                    }
                })
            },
            |error| match error {
                ChainError::TokenExpired => HttpClass::Retryable {
                    retry_after_ms: None,
                },
                ChainError::Domain(_) => HttpClass::InvalidInput,
            },
        )
        .await;
        match result {
            Ok(task) => {
                let receipt = ExtractReceipt {
                    extract_id: task.task_ids.first().cloned().unwrap_or_default(),
                };
                lock(&self.operations).insert(account, &req.operation.0, task);
                Ok(receipt)
            }
            Err(ChainError::TokenExpired) => Err(DomainError::DriveInvalidResponse),
            Err(ChainError::Domain(error)) => {
                if drops_chain(&error) {
                    lock(&self.chains).drop_archive(&req.archive_file_id);
                }
                Err(error)
            }
        }
    }

    /// The route is re-read before any write: a destination chosen for the
    /// other route (e.g. a root created since the listing) is a conflict.
    async fn extract_inner(
        &self,
        req: &ExtractRequest,
        password: &str,
    ) -> Result<ArchiveTask, ChainError> {
        let meta = read_archive_meta(&self.client, &req.archive_file_id).await?;
        match (meta, req.target_folder_id.as_deref()) {
            (ArchiveMeta::Chain(meta), Some(target)) => {
                self.extract_chain(req, meta, target, password).await
            }
            (ArchiveMeta::Decompress(meta), None) => {
                let target = DecompressTarget {
                    diag: self.diag.as_ref(),
                    archive_id: &req.archive_file_id,
                    meta: &meta,
                    password,
                };
                let task_id =
                    decompress::submit(&self.client, &target, &req.selected_paths).await?;
                Ok(ArchiveTask {
                    route: ExtractRoute::Decompress,
                    task_ids: vec![task_id],
                    stopped_error: None,
                })
            }
            _ => Err(DomainError::RequestConflict.into()),
        }
    }

    async fn extract_chain(
        &self,
        req: &ExtractRequest,
        meta: ChainMeta,
        target_folder_id: &str,
        password: &str,
    ) -> Result<ArchiveTask, ChainError> {
        let (token, snapshot) = self.open_chain(&req.archive_file_id, meta)?;
        let mut scanner = ChainScanner::new(&token, password);
        // Parent folders are grouped; each is listed at most once (PV4-04).
        let ids = selection_ids(
            &self.client,
            &self.chains,
            &mut scanner,
            &snapshot,
            &SelectionContext {
                token: &token,
                password,
                archive_id: &req.archive_file_id,
                selected_paths: &req.selected_paths,
            },
        )
        .await?;
        let mut task_ids = Vec::new();
        let mut stopped_error = None;
        for chunk in ids.chunks(WRITE_BATCH_IDS_MAX) {
            let body = json!({
                "ids": chunk,
                "to": { "parent_id": target_folder_id },
                "with": [],
            });
            let mut request = request(
                "POST",
                "/drive/v1/files:batchCopy",
                vec![(PASSWORD_QUERY.to_owned(), password.to_owned())],
                Some(body),
            );
            request
                .headers
                .push((TOKEN_HEADER.to_owned(), token.clone()));
            // PV-17 via `send_write`: transport loss, 408 and any 5xx stay
            // ambiguous, sent exactly once; a pre-execution 4xx (including an
            // expired token, PV4-10) is the definite `InvalidInput` of the
            // generic table — never a password statement, never replayed.
            let response = match self.client.send_write(request).await {
                Ok(response) => response,
                Err(error) => {
                    let mapped = ambiguous_as_unknown(error);
                    if task_ids.is_empty() {
                        return Err(ChainError::Domain(mapped));
                    }
                    stopped_error = Some(if mapped == DomainError::OutcomeUnknown {
                        GroupStop::Unknown
                    } else {
                        GroupStop::Failed(definite_error_code(mapped))
                    });
                    break;
                }
            };
            let Some(task_id) = response
                .body
                .get("task_id")
                .and_then(Value::as_str)
                .filter(|id| !id.is_empty())
                .map(str::to_owned)
            else {
                if task_ids.is_empty() {
                    return Err(ChainError::Domain(DomainError::OutcomeUnknown));
                }
                stopped_error = Some(GroupStop::Unknown);
                break;
            };
            task_ids.push(task_id);
        }
        Ok(ArchiveTask {
            route: ExtractRoute::Chain,
            task_ids,
            stopped_error,
        })
    }

    async fn status(
        &self,
        account: &str,
        operation: &OperationId,
    ) -> Result<ExtractStatus, DomainError> {
        let known = lock(&self.operations).get(account, &operation.0);
        // Unknown operation: the port's reference answer is `TaskNotFound`,
        // which core settles as `OutcomeUnknown` (never a proven absence).
        let task = known.ok_or(DomainError::TaskNotFound)?;
        if task.route == ExtractRoute::Decompress {
            let task_id = task.task_ids.first().ok_or(DomainError::TaskNotFound)?;
            return decompress::progress(&self.client, task_id).await;
        }
        let mut completed_count = 0u32;
        let mut total_count = 0u32;
        let mut any_unknown = matches!(task.stopped_error, Some(GroupStop::Unknown));
        let mut failure_code = match task.stopped_error {
            Some(GroupStop::Failed(code)) => Some(code.to_owned()),
            _ => None,
        };
        let mut any_failed = failure_code.is_some();
        for task_id in &task.task_ids {
            let single = self.chain_task_status(task_id).await?;
            completed_count = completed_count.saturating_add(single.completed_count);
            total_count = total_count.saturating_add(single.total_count);
            match single.state {
                ArchiveExtractState::Extracting => {
                    return Ok(ExtractStatus {
                        state: ArchiveExtractState::Extracting,
                        completed_count,
                        total_count,
                        result_folder_id: None,
                        error_code: None,
                        progress: None,
                    });
                }
                ArchiveExtractState::OutcomeUnknown => {
                    any_unknown = true;
                }
                ArchiveExtractState::Failed
                | ArchiveExtractState::FailedWrongPassword
                | ArchiveExtractState::FailedCorrupted => {
                    any_failed = true;
                    failure_code = failure_code.or(single.error_code);
                }
                ArchiveExtractState::Completed => {}
            }
        }
        let (state, error_code) = if any_unknown {
            (ArchiveExtractState::OutcomeUnknown, None)
        } else if any_failed {
            (ArchiveExtractState::Failed, failure_code)
        } else {
            (ArchiveExtractState::Completed, None)
        };
        Ok(ExtractStatus {
            state,
            completed_count,
            total_count,
            result_folder_id: None,
            error_code,
            progress: None,
        })
    }

    // reuse-ignore: reads one copy task; ExtractStatus is its answer type
    async fn chain_task_status(&self, task_id: &str) -> Result<ExtractStatus, DomainError> {
        let mut request = request("GET", "/drive/v1/tasks", vec![], None);
        request.push_segment(task_id);
        let response = match self.client.read(request).await {
            Ok(response) => response,
            // 404 on a receipted copy task also settles as the port's
            // unknown-op answer; other errors propagate for core.
            Err(DomainError::DriveNotFound) => return Err(DomainError::TaskNotFound),
            Err(error) => return Err(error),
        };
        let wire = decode_task(&response.body).map_err(|_| DomainError::DriveInvalidResponse)?;
        // The server gives no per-file counts beyond `status_size`; when it
        // reports none the counts stay 0/0 (reported gap).
        let total = wire.status_count().unwrap_or(0);
        // SPC-B02: a quota code in the task's own code field is proven, so it
        // settles the task definitely even on this route.
        let refusal = (wire.phase == Some(TaskPhase::Error))
            .then(|| crate::ops::task_wait::task_failure(&wire))
            .flatten();
        if let Some(error) = refusal {
            return Ok(ExtractStatus {
                state: ArchiveExtractState::Failed,
                completed_count: 0,
                total_count: total,
                result_folder_id: None,
                error_code: Some(definite_error_code(error).to_owned()),
                progress: None,
            });
        }
        Ok(match wire.phase {
            Some(TaskPhase::Complete) => ExtractStatus {
                state: ArchiveExtractState::Completed,
                completed_count: total,
                total_count: total,
                result_folder_id: None,
                error_code: None,
                progress: None,
            },
            Some(TaskPhase::Pending) | Some(TaskPhase::Running) | Some(TaskPhase::Paused) => {
                ExtractStatus {
                    state: ArchiveExtractState::Extracting,
                    completed_count: 0,
                    total_count: total,
                    result_folder_id: None,
                    error_code: None,
                    progress: None,
                }
            }
            // PV4-06: no proven code distinguishes a password or a
            // corruption failure of a batchCopy task, and PV-03 forbids
            // classifying on the server message — every other ERROR stays
            // unknown (CLD-05 retry remains the user path).
            Some(TaskPhase::Error) | Some(TaskPhase::Unknow) | Some(TaskPhase::Unknown) | None => {
                ExtractStatus {
                    state: ArchiveExtractState::OutcomeUnknown,
                    completed_count: 0,
                    total_count: total,
                    result_folder_id: None,
                    error_code: None,
                    progress: None,
                }
            }
        })
    }
}

impl<T: ApiTransport> ArchiveRemote for PikPakArchive<T> {
    fn list_entries<'a>(
        &'a self,
        _account: &'a AccountScope,
        request: ArchiveListRequest,
    ) -> CloudFuture<'a, ArchivePage> {
        Box::pin(async move { self.list(request).await })
    }

    fn start_extract<'a>(
        &'a self,
        account: &'a AccountScope,
        request: ExtractRequest,
    ) -> CloudFuture<'a, ExtractReceipt> {
        Box::pin(async move { self.extract(account, request).await })
    }

    fn get_extract_status<'a>(
        &'a self,
        account: &'a AccountScope,
        operation: &'a OperationId,
    ) -> CloudFuture<'a, ExtractStatus> {
        Box::pin(async move { self.status(account, operation).await })
    }
}
