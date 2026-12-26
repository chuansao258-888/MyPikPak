use std::sync::atomic::Ordering::Relaxed;

use mypikpak_core::sync;
use mypikpak_core::transfers::{
    ports::{
        TransferFuture, UploadPart, UploadPlan, UploadRemote, UploadRemoteRef, UploadResult,
        UploadTargetChild, UploadWrite,
    },
    state::{MAX_CANDIDATE_ATTEMPTS, candidate_name},
};
use mypikpak_domain::{
    drive::{DriveEntry, EntryCategory, EntryId, EntryKind},
    error::DomainError,
    session::AccountScope,
    transfers::{OperationId, UploadReceipt},
};

use crate::{cloud::upload_task_id, drive::Node};

use super::fixtures::UPLOADS;
use super::scenarios::UploadScenario;
use super::state::{FakeUpload, FakeUploadState};

type UploadPartReply = (String, u64, Option<UploadReceipt>);

use crate::limits::UPLOAD_PART_BYTES as PART_BYTES;

impl FakeUpload {
    /// LC-35: the create probe makes the server-side placeholder, which stays
    /// `Pending` until the upload completes. Repeated probes for the same
    /// operation reuse it.
    // reuse-ignore: LC-35 fake upload placeholder creation/idempotent reuse; unrelated to starred facet reconcile
    fn ensure_placeholder(
        &self,
        state: &mut FakeUploadState,
        account: &str,
        request: &UploadWrite<'_>,
    ) -> Result<(String, String), DomainError> {
        let mut tree = sync::lock(&self.tree);
        let original = tree.get_mut(account).ok_or(DomainError::DriveNotFound)?;
        let id = request.operation.0.clone();
        if let Some(node) = original.get(&id) {
            return Ok((id, node.entry.name.clone()));
        }
        let mut entries = original.clone();
        let root_key = (account.to_string(), request.target.folder_group.clone());
        let mut new_root = None;
        let mut parent = request.target.folder.as_ref().map(|id| id.0.clone());
        if parent.as_ref().is_some_and(|id| {
            entries
                .get(id)
                .is_none_or(|node| node.entry.kind != EntryKind::Folder)
        }) {
            return Err(DomainError::DriveNotFound);
        }
        for (depth, segment) in request
            .target
            .relative_dir
            .split('/')
            .filter(|part| !part.is_empty())
            .enumerate()
        {
            if depth == 0
                && let Some(root) = state
                    .roots
                    .get(&root_key)
                    .filter(|id| entries.contains_key(*id))
            {
                parent = Some(root.clone());
                continue;
            }
            let existing = entries.values().find(|node| {
                node.parent == parent && node.entry.name.eq_ignore_ascii_case(segment)
            });
            if let Some(node) = existing.filter(|node| {
                node.entry.kind == EntryKind::Folder
                    && (depth > 0
                        || mypikpak_domain::transfers::is_upload_job_operation(request.operation))
            }) {
                parent = Some(node.entry.id.0.clone());
                continue;
            }
            let name = available_name(&entries, &parent, segment)?;
            let folder_id = format!("folder-{}-{depth}", request.operation.0);
            entries.insert(
                folder_id.clone(),
                Node {
                    parent,
                    pending: false,
                    entry: DriveEntry {
                        width: None,
                        height: None,
                        id: EntryId(folder_id.clone()),
                        name,
                        kind: EntryKind::Folder,
                        category: EntryCategory::Folder,
                        size_bytes: None,
                        content_hash: None,
                        modified_at: None,
                        created_at: None,
                        starred: false,
                    },
                },
            );
            if depth == 0 {
                new_root = Some(folder_id.clone());
            }
            parent = Some(folder_id);
        }
        let name = available_name(&entries, &parent, &request.target.name)?;
        entries.insert(
            id.clone(),
            Node {
                parent,
                pending: true,
                entry: DriveEntry {
                    width: None,
                    height: None,
                    id: EntryId(id.clone()),
                    name: name.clone(),
                    kind: EntryKind::File,
                    category: EntryCategory::Other,
                    size_bytes: Some(request.size),
                    content_hash: None,
                    modified_at: None,
                    created_at: None,
                    starred: false,
                },
            },
        );
        *original = entries;
        if let Some(root) = new_root {
            state.roots.insert(root_key, root);
        }
        Ok((id, name))
    }

    fn complete(
        &self,
        state: &mut FakeUploadState,
        account: &str,
        request: &UploadWrite<'_>,
    ) -> Result<UploadReceipt, DomainError> {
        self.submissions.fetch_add(1, Relaxed);
        let key = (account.to_string(), request.operation.0.clone());
        if let Some(receipt) = state.receipts.get(&key) {
            return Ok(receipt.clone());
        }
        let (id, name) = self.ensure_placeholder(state, account, request)?;
        {
            let mut tree = sync::lock(&self.tree);
            let nodes = tree.get_mut(account).ok_or(DomainError::DriveNotFound)?;
            let node = nodes.get_mut(&id).ok_or(DomainError::DriveNotFound)?;
            node.pending = false;
        }
        let receipt = UploadReceipt {
            remote_entry_id: EntryId(id),
            final_name: name,
        };
        state.receipts.insert(key, receipt.clone());
        if matches!(
            self.scenario,
            UploadScenario::LostReceiptInstant
                | UploadScenario::LostReceiptFinal
                | UploadScenario::ReconcileConfirmed
                | UploadScenario::ReconcileUnknown
        ) {
            return Err(DomainError::OutcomeUnknown);
        }
        Ok(receipt)
    }
}

fn available_name(
    entries: &std::collections::HashMap<String, Node>,
    parent: &Option<String>,
    original: &str,
) -> Result<String, DomainError> {
    (0..=MAX_CANDIDATE_ATTEMPTS)
        .map(|index| candidate_name(original, index))
        .find(|name| {
            !entries
                .values()
                .any(|node| &node.parent == parent && node.entry.name.eq_ignore_ascii_case(name))
        })
        .ok_or(DomainError::FileFailed)
}

impl UploadRemote for FakeUpload {
    fn list_upload_target<'a>(
        &'a self,
        account: &'a AccountScope,
        target: Option<&'a EntryId>,
        relative_dir: &'a str,
    ) -> TransferFuture<'a, Option<Vec<UploadTargetChild>>> {
        Box::pin(async move {
            let tree = sync::lock(&self.tree);
            let nodes = tree.get(account).ok_or(DomainError::DriveNotFound)?;
            let Some(parent) = destination(nodes, target, relative_dir)? else {
                return Ok(None);
            };
            Ok(Some(
                nodes
                    .values()
                    .filter(|node| !node.pending && node.parent == parent)
                    .map(|node| UploadTargetChild {
                        name: node.entry.name.clone(),
                        size: node.entry.size_bytes.unwrap_or(0),
                        folder: node.entry.kind == EntryKind::Folder,
                    })
                    .collect(),
            ))
        })
    }

    // reuse-ignore: implements the UploadRemote reconciliation port against the fake cloud tree
    fn find_landed_upload<'a>(
        &'a self,
        account: &'a AccountScope,
        request: &'a UploadWrite<'a>,
    ) -> TransferFuture<'a, Option<UploadReceipt>> {
        Box::pin(async move {
            let tree = sync::lock(&self.tree);
            let nodes = tree.get(account).ok_or(DomainError::DriveNotFound)?;
            let Some(parent) = destination(
                nodes,
                request.target.folder.as_ref(),
                &request.target.relative_dir,
            )?
            else {
                return Ok(None);
            };
            Ok(nodes
                .values()
                .find(|node| {
                    !node.pending
                        && node.parent == parent
                        && node.entry.kind != EntryKind::Folder
                        && node.entry.name == request.target.name
                        && node.entry.size_bytes == Some(request.size)
                })
                .map(|node| UploadReceipt {
                    remote_entry_id: node.entry.id.clone(),
                    final_name: node.entry.name.clone(),
                }))
        })
    }

    fn probe_instant<'a>(
        &'a self,
        account: &'a AccountScope,
        request: &'a UploadWrite<'a>,
    ) -> TransferFuture<'a, UploadPlan> {
        Box::pin(async move {
            self.probes.fetch_add(1, Relaxed);
            // A GCID is 40 uppercase hex; reject a malformed hash like the
            // server does (this is format-only, the value is not recomputed).
            if request.hash.len() != 40
                || !request.hash.bytes().all(|digit| digit.is_ascii_hexdigit())
            {
                return Err(DomainError::InvalidInput);
            }
            let plan = UPLOADS
                .lines()
                .filter_map(|line| line.split_once('\t'))
                .find_map(|(name, plan)| (name == self.scenario.name()).then_some(plan));
            let plan = match plan {
                Some("instant") => UploadPlan::InstantHit,
                _ if request.size == 0 => UploadPlan::Whole,
                Some("parts") => UploadPlan::Parts {
                    part_bytes: PART_BYTES,
                },
                Some("whole") if request.size <= 8 * 1024 * 1024 => UploadPlan::Whole,
                _ if request.size <= PART_BYTES as u64 => UploadPlan::Whole,
                _ => UploadPlan::Parts {
                    part_bytes: PART_BYTES,
                },
            };
            self.ensure_placeholder(&mut sync::lock(&self.state), account, request)?;
            Ok(plan)
        })
    }

    fn commit_instant<'a>(
        &'a self,
        account: &'a AccountScope,
        request: &'a UploadWrite<'a>,
    ) -> TransferFuture<'a, UploadReceipt> {
        Box::pin(async move { self.complete(&mut sync::lock(&self.state), account, request) })
    }

    fn upload_whole<'a>(
        &'a self,
        account: &'a AccountScope,
        request: &'a UploadWrite<'a>,
        bytes: Vec<u8>,
    ) -> TransferFuture<'a, UploadReceipt> {
        Box::pin(async move {
            if bytes.len() as u64 != request.size {
                return Err(DomainError::InvalidInput);
            }
            // The content `hash` is a GCID (an identity used for instant-hit),
            // not a byte-integrity check: the real client detects a changed
            // source from the stat fingerprint + short reads, never from this
            // value. So the fake completes without recomputing the hash — the
            // `SourceChangedBeforePart` scenario drives that outcome through the
            // core fingerprint path, not through the fake's bytes.
            self.complete(&mut sync::lock(&self.state), account, request)
        })
    }

    fn upload_part<'a>(
        &'a self,
        account: &'a AccountScope,
        request: &'a UploadWrite<'a>,
        part: UploadPart<'a>,
    ) -> TransferFuture<'a, UploadPartReply> {
        Box::pin(async move {
            self.parts.fetch_add(1, Relaxed);
            let mut state = sync::lock(&self.state);
            let key = (account.clone(), request.operation.0.clone());
            let session = format!("synthetic-parts:{}", request.operation.0);
            if part.offset > 0 {
                if part.session != Some(session.as_str())
                    || state.offsets.get(&key) != Some(&part.offset)
                    || (self.scenario == UploadScenario::CheckpointRejected
                        && !self.checkpoint_rejected.swap(true, Relaxed))
                {
                    return Err(DomainError::CheckpointRejected);
                }
                if self.scenario == UploadScenario::PartFailOnce
                    && !self.part_failed.swap(true, Relaxed)
                {
                    return Err(DomainError::NetworkFailed);
                }
            }
            let next = part
                .offset
                .checked_add(part.bytes.len() as u64)
                .ok_or(DomainError::InvalidInput)?;
            if part.bytes.is_empty() || next > request.size || part.last != (next == request.size) {
                return Err(DomainError::InvalidInput);
            }
            if part.last {
                state.offsets.remove(&key);
                let receipt = self.complete(&mut state, account, request)?;
                return Ok((session, next, Some(receipt)));
            }
            state.offsets.insert(key, next);
            Ok((session, next, None))
        })
    }

    fn get_upload_result<'a>(
        &'a self,
        account: &'a AccountScope,
        operation: &'a OperationId,
    ) -> TransferFuture<'a, UploadResult> {
        Box::pin(async move {
            self.reconciles.fetch_add(1, Relaxed);
            let state = sync::lock(&self.state);
            let receipt = state.receipts.get(&(account.clone(), operation.0.clone()));
            Ok(match receipt {
                Some(_) if self.scenario == UploadScenario::ReconcileUnknown => {
                    UploadResult::Unknown
                }
                Some(receipt) => UploadResult::Confirmed(receipt.clone()),
                None => UploadResult::Absent,
            })
        })
    }

    /// TRF-U01: the fake names every entry it creates after its operation,
    /// so the reference a create produced is known without a session.
    fn upload_remote_ref<'a>(
        &'a self,
        account: &'a AccountScope,
        operation: &'a OperationId,
    ) -> TransferFuture<'a, Option<UploadRemoteRef>> {
        Box::pin(async move {
            let state = sync::lock(&self.state);
            let receipt = state
                .receipts
                .get(&(account.clone(), operation.0.clone()))
                .cloned();
            Ok(Some(UploadRemoteRef {
                remote_file_id: Some(operation.0.clone()),
                task_id: Some(upload_task_id(&operation.0)),
                receipt,
            }))
        })
    }

    /// TRF-U02: the same answer as `get_upload_result`, proven by the id.
    fn get_upload_result_by_ref<'a>(
        &'a self,
        _account: &'a AccountScope,
        _operation: &'a OperationId,
        remote: &'a UploadRemoteRef,
    ) -> TransferFuture<'a, UploadResult> {
        Box::pin(async move {
            self.reconciles.fetch_add(1, Relaxed);
            let Some(file_id) = remote.remote_file_id.as_deref().filter(|id| !id.is_empty()) else {
                return Ok(UploadResult::Unknown);
            };
            let state = sync::lock(&self.state);
            let receipt = remote.receipt.clone().or_else(|| {
                state
                    .receipts
                    .values()
                    .find(|value| value.remote_entry_id.0 == file_id)
                    .cloned()
            });
            Ok(match receipt {
                Some(_) if self.scenario == UploadScenario::ReconcileUnknown => {
                    UploadResult::Unknown
                }
                Some(receipt) => UploadResult::Confirmed(receipt),
                None => UploadResult::Absent,
            })
        })
    }
}

fn destination(
    nodes: &std::collections::HashMap<String, Node>,
    target: Option<&EntryId>,
    dir: &str,
) -> Result<Option<Option<String>>, DomainError> {
    let mut parent = target.map(|id| id.0.clone());
    if parent.as_ref().is_some_and(|id| {
        nodes
            .get(id)
            .is_none_or(|node| node.entry.kind != EntryKind::Folder)
    }) {
        return Err(DomainError::DriveNotFound);
    }
    for segment in dir.split('/').filter(|part| !part.is_empty()) {
        let Some(node) = nodes.values().find(|node| {
            node.parent == parent
                && node.entry.name == segment
                && node.entry.kind == EntryKind::Folder
        }) else {
            return Ok(None);
        };
        parent = Some(node.entry.id.0.clone());
    }
    Ok(Some(parent))
}
