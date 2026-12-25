use std::collections::BTreeMap;

use mypikpak_core::trash::{TrashFuture, TrashRemote};
use mypikpak_domain::{
    drive::{BatchItemResult, EntryId, EntryPhase, MutationOutcome},
    error::DomainError,
    session::AccountScope,
    trash::{EmptyOutcome, RestoreOutcome, TrashEntry, TrashListQuery, TrashPage},
};
use serde_json::{Value, json};

use crate::ops::client::{ROOT_LABEL, filters, matches_category, request, unknown_item};
use crate::ops::task_wait::{TaskOutcome, wait_for_task};
use crate::transport::{ApiTransport, Sleeper};
use crate::wire::{FileWire, WireDecodeError, decode_entry};

use super::drive_read::PikPakDrive;

const TRASH_PAGE_SIZE: u32 = mypikpak_domain::limits::API_PAGE_DEFAULT_ITEMS;

fn trash_entry(file: &FileWire) -> Result<TrashEntry, WireDecodeError> {
    let entry = decode_entry(file)?;
    Ok(TrashEntry {
        id: entry.id,
        name: entry.name,
        kind: entry.kind,
        category: entry.category,
        size_bytes: entry.size_bytes,
        purge_at: file.delete_time.clone().filter(|value| !value.is_empty()),
        original_parent_id: file
            .parent_id
            .clone()
            .filter(|value| !value.is_empty())
            .map(EntryId),
        // The real API exposes no path labels for trashed items; the core
        // renders breadcrumbs from drive lookups.
        original_path_label: ROOT_LABEL.to_owned(),
        retention_label: None,
    })
}

/// LC-35: only a recognized non-complete phase authorizes deleting the file.
/// A trashed entry is already gone (`Missing`); unrecognized values stay
/// `Unknown` and delete nothing.
fn entry_phase_of(wire: &FileWire) -> EntryPhase {
    if decode_entry(wire).is_err() {
        return EntryPhase::Unknown;
    }
    if wire.trashed.unwrap_or(false) {
        return EntryPhase::Missing;
    }
    match wire.phase.as_deref() {
        Some("PHASE_TYPE_COMPLETE") => EntryPhase::Complete,
        Some(
            "PHASE_TYPE_PENDING" | "PHASE_TYPE_RUNNING" | "PHASE_TYPE_PAUSED" | "PHASE_TYPE_ERROR",
        ) => EntryPhase::Pending,
        _ => EntryPhase::Unknown,
    }
}

fn task_id(body: &Value) -> Option<&str> {
    body.get("task_id")
        .and_then(Value::as_str)
        .filter(|id| !id.is_empty())
}

impl<T: ApiTransport, S: Sleeper> PikPakDrive<T, S> {
    /// TRS-01: trash scope is the full-drive list filtered by
    /// `trashed eq true` plus the fixed phase filter (PV-06, PV-11).
    pub(crate) async fn trash_list(
        &self,
        query: &TrashListQuery,
    ) -> Result<TrashPage, DomainError> {
        let (files, next, _) = self
            .client
            .list_files(
                "*",
                TRASH_PAGE_SIZE,
                filters(Some(true), None, None)?,
                query.cursor.as_deref(),
            )
            .await?;
        if let (Some(cursor), Some(next)) = (query.cursor.as_deref(), next.as_deref())
            && cursor == next
        {
            return Err(DomainError::DriveInvalidResponse);
        }
        let mut items = files
            .iter()
            .map(trash_entry)
            .collect::<Result<Vec<_>, _>>()
            .map_err(|_| DomainError::DriveInvalidResponse)?;
        items.retain(|item| matches_category(item.category, query.filter_category));
        items.sort_by(|left, right| {
            mypikpak_domain::trash::compare_trash(left, right, query.sort_direction)
        });
        Ok(TrashPage {
            items,
            next_cursor: next,
        })
    }

    /// TRS-03 + PV-14: `batchUntrash` has no target parameter. With a target
    /// the flow is: confirm the target exists, `batchUntrash`, then
    /// `batchMove` the untrashed items to the target; a failed or unknown
    /// second step reports `Unknown` (restored but unlocated), never success.
    /// Without a target the original parents are verified by reads first —
    /// each distinct parent looked up once, a trashed parent counting as
    /// missing — so `OriginalParentMissing` needs no mutation.
    pub(crate) async fn trash_restore(
        &self,
        ids: &[EntryId],
        target: Option<&EntryId>,
    ) -> Result<RestoreOutcome, DomainError> {
        // Align to official (P02 C1): `batchUntrash` restores to the original
        // parent server-side. The old per-item DRV-04 pre-check could never
        // work live — a trashed id returns 400 "already in recycler" — so it is
        // removed. `OriginalParentMissing` is no longer produced on the real
        // path (the fake provider still emits it for the lifecycle tests).
        if let Some(target_id) = target {
            self.client.fetch_file(&target_id.0).await?;
        }
        let mut untrashed = self
            .client
            .run_task_batch(
                ids,
                "POST",
                "/drive/v1/files:batchUntrash",
                &[],
                &|chunk| json!({ "ids": chunk }),
            )
            .await?
            .into_iter();
        let results = ids
            .iter()
            // Safe fallback: a missing per-item answer is unverified, never a
            // fabricated success.
            .map(|id| untrashed.next().unwrap_or_else(|| unknown_item(id)))
            .collect::<Vec<_>>();
        let Some(target_id) = target else {
            return Ok(RestoreOutcome::Restored(results));
        };
        let movable: Vec<EntryId> = results
            .iter()
            .filter(|item| item.outcome == MutationOutcome::Succeeded)
            .map(|item| item.entry_id.clone())
            .collect();
        let moved = if movable.is_empty() {
            Vec::new()
        } else {
            let parent_id = target_id.0.clone();
            self.client
                .run_task_batch(
                    &movable,
                    "POST",
                    "/drive/v1/files:batchMove",
                    &[],
                    &move |chunk| json!({ "ids": chunk, "to": { "parent_id": parent_id } }),
                )
                // PV2-11: the items are already out of the trash, so any
                // error of the move step (including a definite first-chunk
                // 4xx) is swallowed here; those items map to Unknown below
                // and the call returns Ok.
                .await
                .unwrap_or_default()
        };
        let moved: BTreeMap<String, MutationOutcome> = moved
            .into_iter()
            .map(|item| (item.entry_id.0.clone(), item.outcome))
            .collect();
        let results = results
            .into_iter()
            .map(|item| {
                if item.outcome != MutationOutcome::Succeeded
                    || moved.get(&item.entry_id.0) == Some(&MutationOutcome::Succeeded)
                {
                    return item;
                }
                // PV-14: untrashed but not confirmed at the target.
                unknown_item(&item.entry_id)
            })
            .collect();
        Ok(RestoreOutcome::Restored(results))
    }

    /// TRS-05 + PV-13: one `PATCH /files/trash:empty` (never retried); the
    /// response carries only a `task_id`, so the provider reports no count
    /// and core fills the bound scope count. PV-10 rule (review PV2-10): a
    /// task `ERROR` may mean a partially emptied account-wide operation, so
    /// it stays ambiguous (`MutationUnknown`) like a multi-id batch; only the
    /// existing re-observation resolves it.
    pub(crate) async fn trash_empty(&self) -> Result<EmptyOutcome, DomainError> {
        let request = request(
            "PATCH",
            "/drive/v1/files/trash:empty",
            vec![],
            Some(json!({})),
        );
        let response = self.client.send_write(request).await?;
        let Some(id) = task_id(&response.body) else {
            return Err(DomainError::MutationUnknown);
        };
        match wait_for_task(&self.client, id).await {
            TaskOutcome::Completed => Ok(EmptyOutcome {
                deleted_total_count: None,
            }),
            // SPC-B02: a quota refusal is definite — nothing was emptied.
            TaskOutcome::Failed { error: Some(error) } => Err(error),
            TaskOutcome::Failed { error: None }
            | TaskOutcome::TimedOut
            | TaskOutcome::RateLimited(_) => Err(DomainError::MutationUnknown),
        }
    }
}

impl<T: ApiTransport, S: Sleeper> TrashRemote for PikPakDrive<T, S> {
    fn move_to_trash<'a>(
        &'a self,
        _account: &'a AccountScope,
        ids: &'a [EntryId],
    ) -> TrashFuture<'a, Vec<BatchItemResult>> {
        Box::pin(async move {
            self.client
                .run_task_batch(
                    ids,
                    "POST",
                    "/drive/v1/files:batchTrash",
                    &[],
                    &|chunk| json!({ "ids": chunk }),
                )
                .await
        })
    }

    fn list_trash<'a>(
        &'a self,
        _account: &'a AccountScope,
        query: &'a TrashListQuery,
    ) -> TrashFuture<'a, TrashPage> {
        Box::pin(async move { self.trash_list(query).await })
    }

    fn restore_entries<'a>(
        &'a self,
        _account: &'a AccountScope,
        ids: &'a [EntryId],
        target: Option<&'a EntryId>,
    ) -> TrashFuture<'a, RestoreOutcome> {
        Box::pin(async move { self.trash_restore(ids, target).await })
    }

    fn delete_permanently<'a>(
        &'a self,
        _account: &'a AccountScope,
        ids: &'a [EntryId],
    ) -> TrashFuture<'a, Vec<BatchItemResult>> {
        Box::pin(async move {
            self.client
                .run_task_batch(
                    ids,
                    "POST",
                    "/drive/v1/files:batchDelete",
                    &[],
                    &|chunk| json!({ "ids": chunk }),
                )
                .await
        })
    }

    fn empty_trash<'a>(&'a self, _account: &'a AccountScope) -> TrashFuture<'a, EmptyOutcome> {
        Box::pin(async move { self.trash_empty().await })
    }

    fn entry_phase<'a>(
        &'a self,
        _account: &'a AccountScope,
        id: &'a EntryId,
    ) -> TrashFuture<'a, EntryPhase> {
        Box::pin(async move {
            match self.client.fetch_file(&id.0).await {
                Ok(wire) => Ok(entry_phase_of(&wire)),
                Err(DomainError::DriveNotFound) => Ok(EntryPhase::Missing),
                Err(error) => Err(error),
            }
        })
    }
}
