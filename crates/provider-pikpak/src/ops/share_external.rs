//! External shares: SHR-10 resolve (validity from `share_status` only) and
//! SHR-11 save (fresh first-page read for the in-memory `pass_code_token`).

use std::collections::BTreeSet;

use mypikpak_domain::{
    drive::{BatchItemResult, DrivePage, EntryId, MutationOutcome},
    error::DomainError,
    share::{
        ExternalShareSnapshot, ExternalUnavailableReason, ResolveOutcome, SharedFileItem,
        SharedRef, SharedSave,
    },
};
use serde_json::json;

use crate::ops::client::{WRITE_BATCH_IDS_MAX, definite_error_code, failed_item, request};
use crate::ops::row_skip::entries_and_reasons;
use crate::ops::shared_files::share_detail_files;
use crate::ops::task_wait::{TaskOutcome, wait_for_task_with_wire};
use crate::transport::{ApiTransport, Sleeper};
use crate::wire::FileWire;
use crate::wire::share::{
    ShareStatusCode, decode_share_open, decode_share_restore, phrase_share_id, restore_map,
};

use super::drive_read::PikPakDrive;

const OP_SHARE_BROWSE: &str = "share.browse";

/// SHR-10 files pages are read to exhaustion during resolve, bounded by
/// this cap; a share still paginating after it is an invalid upstream
/// listing. Save reads only the first page (PV3-05).
pub const RESOLVE_PAGE_CAP: usize = crate::transport::tuning::RESOLVE_PAGE_CAP;

/// Share ids observed in `/s/<id>` links contain letters, digits, `-` and
/// `_`; custom phrases use the same alphabet, so length is the only reliable
/// first guess: >= 20 tries the share path first, everything else the phrase
/// path (SHR-20). A missing answer on the first path falls back to the other
/// path exactly once (PV3-01) — the split itself stays NOT_PROVEN.
fn looks_like_share_id(code: &str) -> bool {
    code.len() >= 20
        && code
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
}

struct OpenedShare {
    status: ShareStatusCode,
    title: Option<String>,
    items: Vec<SharedFileItem>,
    pass_code_token: Option<String>,
}

fn snapshot_with(handle: String, mut opened: OpenedShare) -> ExternalShareSnapshot {
    for item in &mut opened.items {
        if let Some(reference) = SharedRef::new(&handle, item.id.as_str()) {
            item.id = reference.entry_id().0;
        }
    }
    ExternalShareSnapshot {
        handle: Some(handle),
        title_label: opened.title.filter(|title| !title.is_empty()),
        items: opened.items,
    }
}

fn plain_shared_file_id(id: &str) -> String {
    SharedRef::parse(&EntryId(id.to_owned()))
        .map(|reference| reference.file_id)
        .unwrap_or_else(|| id.to_owned())
}

fn save_item(id: &str, name: String, outcome: MutationOutcome) -> BatchItemResult {
    BatchItemResult {
        entry_id: EntryId(id.to_owned()),
        name,
        outcome,
        final_name: None,
        code: (outcome != MutationOutcome::Succeeded).then(|| "ambiguous".to_owned()),
        receipt: None,
    }
}

impl<T: ApiTransport, S: Sleeper> PikPakDrive<T, S> {
    /// One SHR-10 page. Only the first page's `share_status` may decide
    /// validity; a later page disagreeing or cycling its token is invalid.
    async fn open_page(
        &self,
        share_id: &str,
        passcode: Option<&str>,
        cursor: Option<&str>,
    ) -> Result<(OpenedShare, Option<String>), DomainError> {
        let mut query = vec![
            ("limit".to_owned(), "100".to_owned()),
            ("thumbnail_size".to_owned(), "SIZE_LARGE".to_owned()),
            ("share_id".to_owned(), share_id.to_owned()),
        ];
        if let Some(code) = passcode {
            query.push(("pass_code".to_owned(), code.to_owned()));
        }
        if let Some(token) = cursor {
            query.push(("page_token".to_owned(), token.to_owned()));
        }
        let response = self
            .client
            .read(request("GET", "/drive/v1/share", query, None))
            .await?;
        let page =
            decode_share_open(&response.body).map_err(|_| DomainError::DriveInvalidResponse)?;
        let next = page.next_page_token.filter(|token| !token.is_empty());
        if cursor.is_some_and(|cursor| next.as_deref() == Some(cursor)) {
            return Err(DomainError::DriveInvalidResponse);
        }
        Ok((
            OpenedShare {
                status: page.share_status,
                title: page.title,
                items: shared_file_items(&page.files),
                pass_code_token: page.pass_code_token.filter(|token| !token.is_empty()),
            },
            next,
        ))
    }

    /// First page only (`walk = false`, save) or every file page up to the
    /// named cap (`walk = true`, resolve).
    async fn share_open(
        &self,
        share_id: &str,
        passcode: Option<&str>,
        walk: bool,
    ) -> Result<OpenedShare, DomainError> {
        let (mut opened, mut next) = self.open_page(share_id, passcode, None).await?;
        if !walk {
            return Ok(opened);
        }
        let mut seen: BTreeSet<String> = BTreeSet::new();
        let mut pages = 1;
        while let Some(token) = next {
            if pages >= RESOLVE_PAGE_CAP {
                return Err(DomainError::DrivePaginationLimit);
            }
            if !seen.insert(token.clone()) {
                return Err(DomainError::DriveInvalidResponse);
            }
            let (page, following) = self.open_page(share_id, passcode, Some(&token)).await?;
            pages += 1;
            if page.status != opened.status {
                return Err(DomainError::DriveInvalidResponse);
            }
            opened.items.extend(page.items);
            opened.pass_code_token = opened.pass_code_token.or(page.pass_code_token);
            next = following;
        }
        Ok(opened)
    }

    /// `GET /phrase/v1/content/list?type=share&phrase=` (SHR-20): `Some(id)`
    /// on a hit, `None` on `phrase_not_exists_in_share`; an unrecognised
    /// positive shape is invalid, never guessed.
    async fn phrase_lookup(&self, code: &str) -> Result<Option<String>, DomainError> {
        let request = request(
            "GET",
            "/phrase/v1/content/list",
            vec![
                ("type".to_owned(), "share".to_owned()),
                ("phrase".to_owned(), code.to_owned()),
            ],
            None,
        );
        match self.client.read(request).await {
            // The positive shape is NOT_PROVEN: an answer that carries no
            // share id is an unknown contract, not a missing share.
            Ok(response) => phrase_share_id(&response.body)
                .map(Some)
                .ok_or(DomainError::DriveInvalidResponse),
            // `phrase_not_exists_in_share` (4xx, mapped by wire/error).
            Err(DomainError::DriveNotFound) => Ok(None),
            Err(error) => Err(error),
        }
    }

    /// PV3-01: guess the path from the code shape, and on a missing answer
    /// try the other path exactly once. `None` means both paths report the
    /// code as missing.
    async fn open_code(
        &self,
        code: &str,
        passcode: Option<&str>,
        walk: bool,
    ) -> Result<Option<(String, OpenedShare)>, DomainError> {
        if looks_like_share_id(code) {
            let opened = self.share_open(code, passcode, walk).await?;
            if opened.status != ShareStatusCode::NotFound {
                return Ok(Some((code.to_owned(), opened)));
            }
            match self.phrase_lookup(code).await? {
                Some(id) if id != code => self
                    .share_open(&id, passcode, walk)
                    .await
                    .map(|opened| Some((id, opened))),
                _ => Ok(None),
            }
        } else {
            let share_id = match self.phrase_lookup(code).await? {
                Some(id) => id,
                None => code.to_owned(),
            };
            self.share_open(&share_id, passcode, walk)
                .await
                .map(|opened| Some((share_id, opened)))
        }
    }

    pub(crate) async fn share_resolve(
        &self,
        account: &str,
        code: &str,
        passcode: Option<&str>,
    ) -> Result<ResolveOutcome, DomainError> {
        let Some((share_id, opened)) = self.open_code(code, passcode, true).await? else {
            return Ok(ResolveOutcome::Unavailable {
                reason: ExternalUnavailableReason::NotFound,
            });
        };
        // LC-116: whatever is listed can be opened later through its handle.
        let snapshot = |opened: OpenedShare| {
            let token = opened.pass_code_token.clone().unwrap_or_default();
            snapshot_with(self.shared_files.insert(account, share_id, token), opened)
        };
        Ok(match opened.status {
            ShareStatusCode::Ok => ResolveOutcome::Ok(snapshot(opened)),
            // The restore quota is spent, but the content itself is still
            // listed by SHR-10: closest existing outcome is Ok, and the
            // save-side failure surfaces through the restore mapping.
            ShareStatusCode::MaxRestoreCount => ResolveOutcome::Ok(snapshot(opened)),
            ShareStatusCode::PassCodeEmpty => ResolveOutcome::PasscodeRequired,
            ShareStatusCode::PassCodeError => return Err(DomainError::PasscodeInvalid),
            ShareStatusCode::Expired => ResolveOutcome::Unavailable {
                reason: ExternalUnavailableReason::Expired,
            },
            ShareStatusCode::Deleted => ResolveOutcome::Unavailable {
                reason: ExternalUnavailableReason::Revoked,
            },
            // Auditing, sensitive blocks, NOT_FOUND and PROHIBITED make the
            // content unreachable for the visitor: nearest listed reason is NotFound.
            _ => ResolveOutcome::Unavailable {
                reason: ExternalUnavailableReason::NotFound,
            },
        })
    }

    pub(crate) async fn share_browse(
        &self,
        account: &str,
        handle: &str,
        parent: Option<&EntryId>,
        cursor: Option<&str>,
    ) -> Result<DrivePage, DomainError> {
        let target = self
            .shared_files
            .get(account, handle)
            .ok_or(DomainError::ShareNotFound)?;
        let parent_id = match parent {
            None => "",
            Some(id) => match SharedRef::parse(id) {
                Some(reference) if reference.handle == handle => {
                    return self
                        .browse_parent(&target, handle, &reference.file_id, cursor)
                        .await;
                }
                Some(_) => return Err(DomainError::ShareNotFound),
                None => id.0.as_str(),
            },
        };
        self.browse_parent(&target, handle, parent_id, cursor).await
    }

    async fn browse_parent(
        &self,
        target: &crate::ops::shared_files::SharedTarget,
        handle: &str,
        parent_id: &str,
        cursor: Option<&str>,
    ) -> Result<DrivePage, DomainError> {
        let (files, rejected, next) =
            share_detail_files(&self.client, target, parent_id, cursor).await?;
        let (mut items, reasons) = entries_and_reasons(&files, rejected);
        self.row_skips.record(OP_SHARE_BROWSE, &reasons);
        for item in &mut items {
            if let Some(reference) = SharedRef::new(handle, item.id.0.as_str()) {
                item.id = reference.entry_id();
            }
        }
        Ok(DrivePage {
            items,
            next_cursor: next,
        })
    }

    /// SHR-11: a fresh first-page read (status + `pass_code_token`, kept
    /// only in this stack frame; PV3-05 — core resolved the listing just
    /// before), then a single non-retried restore. The `restore_status`
    /// values are not proven, so without a task id every item stays
    /// `Unknown`; once a task id exists, PV-15 keeps every polling answer
    /// non-definite.
    pub(crate) async fn share_save(
        &self,
        code: &str,
        passcode: Option<&str>,
        ids: &[String],
    ) -> Result<SharedSave, DomainError> {
        let Some((share_id, opened)) = self.open_code(code, passcode, false).await? else {
            return Err(DomainError::ShareNotFound);
        };
        let pass_code_token = match opened.status {
            ShareStatusCode::Ok | ShareStatusCode::MaxRestoreCount => {
                opened.pass_code_token.clone().unwrap_or_default()
            }
            ShareStatusCode::PassCodeEmpty => return Err(DomainError::PasscodeRequired),
            ShareStatusCode::PassCodeError => return Err(DomainError::PasscodeInvalid),
            _ => return Err(DomainError::ShareNotFound),
        };
        let names: Vec<(String, String)> = opened
            .items
            .iter()
            .map(|item| (item.id.clone(), item.name.clone()))
            .collect();
        // PV-18: names are blank unless the first page already listed them.
        let name_of = |id: &str| {
            names
                .iter()
                .find(|(item_id, _)| item_id == id)
                .map(|(_, name)| name.clone())
                .unwrap_or_default()
        };
        let named_failed = |entry: &EntryId, code: &str| {
            let mut item = failed_item(entry, code);
            item.name = name_of(&entry.0);
            item
        };
        let entries: Vec<EntryId> = ids
            .iter()
            .map(|id| EntryId(plain_shared_file_id(id)))
            .collect();
        let mut results = Vec::with_capacity(ids.len());
        let mut created = Vec::new();
        let mut chunks = entries.chunks(WRITE_BATCH_IDS_MAX);
        while let Some(chunk) = chunks.next() {
            let body = json!({
                "share_id": share_id,
                "pass_code_token": pass_code_token,
                "file_ids": chunk.iter().map(|entry| entry.0.clone()).collect::<Vec<_>>(),
                "params": { "trace_file_ids": chunk.iter().map(|entry| entry.0.as_str()).collect::<Vec<_>>().join(",") },
            });
            let response = match self
                .client
                .send_write(request(
                    "POST",
                    "/drive/v1/share/restore",
                    vec![],
                    Some(body),
                ))
                .await
            {
                Ok(response) => response,
                Err(DomainError::MutationUnknown) => {
                    // SPC-F3/PV-16: an ambiguous portion stays unknown; later portions are not sent.
                    if results.is_empty() {
                        return Err(DomainError::MutationUnknown);
                    }
                    results.extend(chunk.iter().map(|entry| {
                        save_item(&entry.0, name_of(&entry.0), MutationOutcome::Unknown)
                    }));
                    for rest in chunks.by_ref() {
                        results.extend(rest.iter().map(|entry| named_failed(entry, "not_sent")));
                    }
                    break;
                }
                Err(error) => {
                    // PV-16: an ambiguous answer keeps the earlier portions and
                    // marks the rest unsent; a first-chunk error is returned.
                    if results.is_empty() {
                        return Err(error);
                    }
                    results.extend(
                        chunk
                            .iter()
                            .map(|entry| named_failed(entry, definite_error_code(error))),
                    );
                    for rest in chunks.by_ref() {
                        results.extend(rest.iter().map(|entry| named_failed(entry, "not_sent")));
                    }
                    break;
                }
            };
            let restore = match decode_share_restore(&response.body) {
                Ok(restore) => restore,
                Err(_) => {
                    if results.is_empty() {
                        return Err(DomainError::MutationUnknown);
                    }
                    results.extend(chunk.iter().map(|entry| {
                        save_item(&entry.0, name_of(&entry.0), MutationOutcome::Unknown)
                    }));
                    for rest in chunks.by_ref() {
                        results.extend(rest.iter().map(|entry| named_failed(entry, "not_sent")));
                    }
                    break;
                }
            };
            // SPC-B02/B03: a quota refusal proves none of this portion was
            // saved, so the portion is a definite failure with the reason and
            // the later portions are never sent.
            match restore.task_id() {
                Some(task_id) => match wait_for_task_with_wire(&self.client, task_id).await {
                    (TaskOutcome::Completed, task) => {
                        let task_params = task.as_ref().and_then(|task| task.params.as_ref());
                        let from_task = restore_map(task_params);
                        created.extend(if from_task.is_empty() {
                            restore_map(restore.params.as_ref())
                        } else {
                            from_task
                        });
                        results.extend(chunk.iter().map(|entry| {
                            save_item(&entry.0, name_of(&entry.0), MutationOutcome::Succeeded)
                        }));
                        continue;
                    }
                    (TaskOutcome::Failed { error: Some(error) }, _) => {
                        results.extend(
                            chunk
                                .iter()
                                .map(|entry| named_failed(entry, definite_error_code(error))),
                        );
                        for rest in chunks.by_ref() {
                            results
                                .extend(rest.iter().map(|entry| named_failed(entry, "not_sent")));
                        }
                        break;
                    }
                    (
                        TaskOutcome::Failed { error: None }
                        | TaskOutcome::TimedOut
                        | TaskOutcome::RateLimited(_),
                        _,
                    ) => {
                        results.extend(chunk.iter().map(|entry| {
                            save_item(&entry.0, name_of(&entry.0), MutationOutcome::Unknown)
                        }));
                        for rest in chunks.by_ref() {
                            results
                                .extend(rest.iter().map(|entry| named_failed(entry, "not_sent")));
                        }
                        break;
                    }
                },
                None => {
                    let answer_map = restore_map(restore.params.as_ref());
                    if chunk
                        .iter()
                        .all(|entry| answer_map.iter().any(|(shared, _)| shared == &entry.0))
                    {
                        created.extend(answer_map);
                        results.extend(chunk.iter().map(|entry| {
                            save_item(&entry.0, name_of(&entry.0), MutationOutcome::Succeeded)
                        }));
                        continue;
                    }
                    results.extend(chunk.iter().map(|entry| {
                        save_item(&entry.0, name_of(&entry.0), MutationOutcome::Unknown)
                    }));
                    for rest in chunks.by_ref() {
                        results.extend(rest.iter().map(|entry| named_failed(entry, "not_sent")));
                    }
                    break;
                }
            }
        }
        Ok(SharedSave { results, created })
    }
}

/// Shared file rows are the DRV-01 family; the UI contract (`kind`) uses
/// `folder` / `file`, not the `drive#folder` wire form.
fn shared_file_items(files: &Option<Vec<FileWire>>) -> Vec<SharedFileItem> {
    files
        .as_deref()
        .unwrap_or_default()
        .iter()
        .filter_map(|file| {
            Some(SharedFileItem {
                id: file.id.as_deref().filter(|id| !id.is_empty())?.to_owned(),
                name: file.name.clone().unwrap_or_default(),
                kind: if file.kind.as_deref() == Some("drive#folder") {
                    "folder".to_owned()
                } else {
                    "file".to_owned()
                },
                size_bytes: file.size,
            })
        })
        .collect()
}
