//! Archive browsing and extraction on the core `ArchiveRemote` port.
//!
//! Listing walks the ARC-B1..B3 chain (drive reads against the archive's own
//! virtual directory); extraction is a single `files:batchCopy` (ARC-B5) —
//! `/decompress/v1/*` is deliberately not implemented (spec §2.8 decision).
//! The batchCopy task id is polled through CLD-03 like every async write;
//! that CLD-03 readability of a batchCopy id is itself NOT_PROVEN (ARC-B5
//! gap, reported).
//!
//! `global_file_token_invalid` on a chain read drops the chain, re-reads
//! ARC-B1 and repeats the read exactly once; a second expiry is an invalid
//! upstream answer, never a password statement (PV4-10).

use std::sync::Mutex;

use mypikpak_core::cloud::ports::{
    ArchiveListRequest, ArchivePage, ArchiveRemote, CloudFuture, ExtractReceipt, ExtractRequest,
    ExtractStatus,
};
use mypikpak_domain::{
    cloud::{ArchiveEntry, ArchiveExtractState, SecretPassword},
    error::DomainError,
    session::AccountScope,
    time::parse_rfc3339_utc_ms,
    transfers::OperationId,
};
use serde_json::{Value, json};

use crate::ops::archive_chain::{
    ChainCache, ChainError, ChainMeta, PASSWORD_QUERY, TOKEN_HEADER, read_chain_meta,
    resolve_root_folder,
};
use crate::ops::archive_scan::{
    ChainScanner, SelectionContext, is_safe_member_name, list_children, resolve_folder_path,
    selection_ids,
};
use crate::ops::client::{Client, WRITE_BATCH_IDS_MAX, request};
use crate::ops::operation_map::OperationTaskMap;
use crate::transport::{ApiTransport, TokioSleeper};
use crate::wire::{TaskPhase, decode_task};

pub struct PikPakArchive<T: ApiTransport> {
    client: Client<T, TokioSleeper>,
    chains: Mutex<ChainCache>,
    operations: Mutex<OperationTaskMap>,
}

impl<T: ApiTransport> PikPakArchive<T> {
    pub fn new(transport: T) -> Self {
        Self {
            client: Client::new(transport),
            chains: Mutex::new(ChainCache::default()),
            operations: Mutex::new(OperationTaskMap::default()),
        }
    }
}

impl<T: ApiTransport> std::fmt::Debug for PikPakArchive<T> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("PikPakArchive")
            .field("chains", &self.chains.lock().unwrap())
            .field("mapped_operations", &self.operations.lock().unwrap().len())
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
    /// ARC-B1 read plus the cached-or-ARC-B2 virtual root.
    async fn open_chain(&self, archive_id: &str, password: &str) -> Result<ChainMeta, ChainError> {
        let meta = read_chain_meta(&self.client, archive_id, password).await?;
        let cached = self
            .chains
            .lock()
            .unwrap()
            .snapshot(archive_id, &meta.token)
            .is_some();
        if !cached {
            let root = resolve_root_folder(&self.client, &meta, password).await?;
            self.chains.lock().unwrap().put_root(
                archive_id,
                &meta.token,
                &root,
                &meta.archive_name,
            );
        }
        Ok(meta)
    }

    async fn list(&self, req: ArchiveListRequest) -> Result<ArchivePage, DomainError> {
        let password = password_text(req.password.as_ref());
        // PV4-10 renew-once: attempt 1 may report `TokenExpired`; the retry
        // rebuilds the chain (fresh ARC-B1) and a second expiry is invalid.
        let mut attempts = 0;
        loop {
            match self.list_inner(&req, &password).await {
                Ok(page) => return Ok(page),
                Err(ChainError::TokenExpired) => {
                    self.chains
                        .lock()
                        .unwrap()
                        .drop_archive(&req.archive_file_id);
                    attempts += 1;
                    if attempts >= 2 {
                        return Err(DomainError::DriveInvalidResponse);
                    }
                }
                Err(ChainError::Domain(error)) => {
                    if drops_chain(&error) {
                        self.chains
                            .lock()
                            .unwrap()
                            .drop_archive(&req.archive_file_id);
                    }
                    return Err(error);
                }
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
        let (token, snapshot) = match req
            .cursor
            .as_deref()
            .and_then(|_| self.chains.lock().unwrap().newest_for(&req.archive_file_id))
        {
            Some(cached) => cached,
            None => {
                let meta = self.open_chain(&req.archive_file_id, password).await?;
                let snapshot = self
                    .chains
                    .lock()
                    .unwrap()
                    .snapshot(&req.archive_file_id, &meta.token)
                    .ok_or(ChainError::Domain(DomainError::DriveInvalidResponse))?;
                (meta.token, snapshot)
            }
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
            entries,
            next_cursor: next,
        })
    }

    async fn extract(&self, req: ExtractRequest) -> Result<ExtractReceipt, DomainError> {
        if req.selected_paths.len() > WRITE_BATCH_IDS_MAX {
            // One batchCopy yields exactly one task receipt and PV-16
            // chunking is impossible for a single receipt, so oversized
            // selections are rejected before any request (reported gap).
            return Err(DomainError::InvalidInput);
        }
        let password = password_text(req.password.as_ref());
        // Renew-once applies to the reads before the write only; the
        // batchCopy itself is sent exactly once (PV-09, PV4-10).
        let mut attempts = 0;
        loop {
            match self.extract_inner(&req, &password).await {
                Ok(receipt) => return Ok(receipt),
                Err(ChainError::TokenExpired) => {
                    self.chains
                        .lock()
                        .unwrap()
                        .drop_archive(&req.archive_file_id);
                    attempts += 1;
                    if attempts >= 2 {
                        return Err(DomainError::DriveInvalidResponse);
                    }
                }
                Err(ChainError::Domain(error)) => {
                    if drops_chain(&error) {
                        self.chains
                            .lock()
                            .unwrap()
                            .drop_archive(&req.archive_file_id);
                    }
                    return Err(error);
                }
            }
        }
    }

    async fn extract_inner(
        &self,
        req: &ExtractRequest,
        password: &str,
    ) -> Result<ExtractReceipt, ChainError> {
        let meta = self.open_chain(&req.archive_file_id, password).await?;
        let snapshot = self
            .chains
            .lock()
            .unwrap()
            .snapshot(&req.archive_file_id, &meta.token)
            .ok_or(ChainError::Domain(DomainError::DriveInvalidResponse))?;
        let mut scanner = ChainScanner::new(&meta.token, password);
        // Parent folders are grouped; each is listed at most once (PV4-04).
        let ids = selection_ids(
            &self.client,
            &self.chains,
            &mut scanner,
            &snapshot,
            &SelectionContext {
                token: &meta.token,
                password,
                archive_id: &req.archive_file_id,
                selected_paths: &req.selected_paths,
            },
        )
        .await?;
        let body = json!({
            "ids": ids,
            "to": { "parent_id": req.target_folder_id },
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
            .push((TOKEN_HEADER.to_owned(), meta.token.clone()));
        // PV-17 via `send_write`: transport loss, 408 and any 5xx stay
        // ambiguous, sent exactly once; a pre-execution 4xx (including an
        // expired token, PV4-10) is the definite `InvalidInput` of the
        // generic table — never a password statement, never replayed.
        let response = self
            .client
            .send_write(request)
            .await
            .map_err(ChainError::Domain)?;
        let task = response
            .body
            .get("task_id")
            .and_then(Value::as_str)
            .filter(|id| !id.is_empty())
            .ok_or(ChainError::Domain(DomainError::MutationUnknown))?
            .to_owned();
        self.operations
            .lock()
            .unwrap()
            .insert(req.operation.0.clone(), task.clone());
        Ok(ExtractReceipt { extract_id: task })
    }

    async fn status(&self, operation: &OperationId) -> Result<ExtractStatus, DomainError> {
        let known = self
            .operations
            .lock()
            .unwrap()
            .get(&operation.0)
            .map(str::to_owned);
        // Unknown operation: the port's reference answer is `TaskNotFound`,
        // which core settles as `OutcomeUnknown` (never a proven absence).
        let task_id = known.ok_or(DomainError::TaskNotFound)?;
        let mut request = request("GET", "/drive/v1/tasks", vec![], None);
        request.push_segment(&task_id);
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
        Ok(match wire.phase {
            Some(TaskPhase::Complete) => ExtractStatus {
                state: ArchiveExtractState::Completed,
                completed_count: total,
                total_count: total,
            },
            Some(TaskPhase::Pending) | Some(TaskPhase::Running) | Some(TaskPhase::Paused) => {
                ExtractStatus {
                    state: ArchiveExtractState::Extracting,
                    completed_count: 0,
                    total_count: total,
                }
            }
            // PV4-06: no proven code distinguishes a password or a
            // corruption failure of a batchCopy task, and PV-03 forbids
            // classifying on the server message — every ERROR stays
            // unknown (CLD-05 retry remains the user path).
            Some(TaskPhase::Error) | Some(TaskPhase::Unknow) | Some(TaskPhase::Unknown) | None => {
                ExtractStatus {
                    state: ArchiveExtractState::OutcomeUnknown,
                    completed_count: 0,
                    total_count: total,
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
        _account: &'a AccountScope,
        request: ExtractRequest,
    ) -> CloudFuture<'a, ExtractReceipt> {
        Box::pin(async move { self.extract(request).await })
    }

    fn get_extract_status<'a>(
        &'a self,
        _account: &'a AccountScope,
        operation: &'a OperationId,
    ) -> CloudFuture<'a, ExtractStatus> {
        Box::pin(async move { self.status(operation).await })
    }
}
