use std::collections::BTreeSet;

use mypikpak_domain::{
    drive::{BatchItemResult, EntryId, FolderCreateOutcome, RenameOutcome, suggested_name},
    error::DomainError,
};
use serde_json::{Value, json};

use crate::ops::client::{WriteFailure, failed_item, request, string_ids, succeeded_item};
use crate::transport::{ApiTransport, Sleeper};
use crate::wire::{decode_entry, decode_file};

use super::drive_read::PikPakDrive;

/// NAM-1: a PikPak duplicate-name write answer (DRV-06/DRV-07).
fn is_duplicate_name(failure: &WriteFailure) -> bool {
    failure.status == Some(400) && failure.server_code.as_deref() == Some("file_duplicated_name")
}

fn first_suggested_name(name: &str, is_file: bool) -> String {
    suggested_name(name, is_file, |_| false).unwrap_or_else(|| name.to_owned())
}

impl<T: ApiTransport, S: Sleeper> PikPakDrive<T, S> {
    /// DRV-06: synchronous create; the response nests the full file object.
    /// A malformed 2xx stays ambiguous because the write already reached the
    /// server (ERR-02: never equate one step's success with the next).
    pub(crate) async fn write_create_folder(
        &self,
        parent: Option<&EntryId>,
        name: &str,
    ) -> Result<FolderCreateOutcome, DomainError> {
        let request = request(
            "POST",
            "/drive/v1/files",
            vec![],
            Some(json!({
                "kind": "drive#folder",
                "name": name,
                "parent_id": parent.map(|id| id.0.clone()).unwrap_or_default(),
            })),
        );
        let response = match self.client.send_write_detailed(request).await {
            Ok(response) => response,
            Err(failure) if is_duplicate_name(&failure) => {
                return Ok(FolderCreateOutcome::NameConflict {
                    suggested_name: first_suggested_name(name, false),
                });
            }
            Err(failure) => return Err(failure.error),
        };
        let Some(raw) = response.body.get("file") else {
            return Err(DomainError::MutationUnknown);
        };
        let file = decode_file(raw).map_err(|_| DomainError::MutationUnknown)?;
        let entry = decode_entry(&file).map_err(|_| DomainError::MutationUnknown)?;
        Ok(FolderCreateOutcome::Created(entry))
    }

    /// DRV-07: synchronous rename; the response is the top-level file object.
    pub(crate) async fn write_rename_entry(
        &self,
        id: &EntryId,
        new_name: &str,
    ) -> Result<RenameOutcome, DomainError> {
        let mut request = request(
            "PATCH",
            "/drive/v1/files",
            vec![],
            Some(json!({ "name": new_name })),
        );
        request.push_segment(&id.0);
        let response = match self.client.send_write_detailed(request).await {
            Ok(response) => response,
            Err(failure) if is_duplicate_name(&failure) => {
                // The answer carries no kind: number before the extension, so a
                // renamed file never loses it.
                return Ok(RenameOutcome::NameConflict {
                    suggested_name: first_suggested_name(new_name, true),
                });
            }
            Err(failure) => return Err(failure.error),
        };
        let outcome = decode_file(&response.body)
            .and_then(|file| decode_entry(&file).map(RenameOutcome::Renamed))
            .map_err(|_| DomainError::MutationUnknown)?;
        Ok(outcome)
    }

    /// DRV-10: synchronous star/unstar; `failed_ids` in the 200 body marks the
    /// per-item definite failures, everything else succeeded.
    pub(crate) async fn write_set_starred(
        &self,
        ids: &[EntryId],
        starred: bool,
    ) -> Result<Vec<BatchItemResult>, DomainError> {
        let path = if starred {
            "/drive/v1/files:star"
        } else {
            "/drive/v1/files:unstar"
        };
        self.client
            .run_batch(ids, |chunk| async move {
                let request = request(
                    "POST",
                    path,
                    vec![],
                    Some(json!({ "ids": string_ids(chunk) })),
                );
                let response = self.client.send_write(request).await?;
                let failed: BTreeSet<&str> = response
                    .body
                    .get("failed_ids")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                    .collect();
                Ok(chunk
                    .iter()
                    .map(|id| {
                        if failed.contains(id.0.as_str()) {
                            failed_item(id, "failed_id")
                        } else {
                            succeeded_item(id)
                        }
                    })
                    .collect())
            })
            .await
    }

    /// DRV-08: async batch move; the root target is the empty `parent_id`.
    pub(crate) async fn write_move_entries(
        &self,
        ids: &[EntryId],
        target: Option<&EntryId>,
    ) -> Result<Vec<BatchItemResult>, DomainError> {
        let parent_id = target.map(|id| id.0.clone()).unwrap_or_default();
        self.client
            .run_task_batch(
                ids,
                "POST",
                "/drive/v1/files:batchMove",
                &[],
                &move |chunk| json!({ "ids": chunk, "to": { "parent_id": parent_id } }),
            )
            .await
    }

    /// DRV-09: async batch copy; the official client always sends the
    /// (here empty) `unzip_password` query and the `with` array.
    pub(crate) async fn write_copy_entries(
        &self,
        ids: &[EntryId],
        target: Option<&EntryId>,
    ) -> Result<Vec<BatchItemResult>, DomainError> {
        let parent_id = target.map(|id| id.0.clone()).unwrap_or_default();
        self.client
            .run_task_batch(
                ids,
                "POST",
                "/drive/v1/files:batchCopy",
                &[("unzip_password".to_owned(), String::new())],
                &move |chunk| {
                    json!({
                        "ids": chunk,
                        "to": { "parent_id": parent_id },
                        "with": [],
                    })
                },
            )
            .await
    }
}
