use mypikpak_core::share::{ShareFuture, ShareRemote};
use mypikpak_core::sync;
use mypikpak_domain::{
    drive::{BatchItemResult, DriveEntry, DrivePage, EntryCategory, EntryId, EntryKind},
    error::DomainError,
    session::AccountScope,
    share::{
        CreatedShare, ResolveOutcome, ShareDetail, ShareExpiration, ShareId, ShareListCounts,
        ShareListLink, ShareListPage, ShareListQuery, ShareRecord, ShareSort, ShareStatus,
        ShareStatusFilter, SharedRef, SharedSave,
    },
};
use std::sync::atomic::Ordering::Relaxed;

use crate::drive::Node;

use super::fixtures::{NOW, PAGE_SIZE, PASSCODE};
use super::helpers::result;
use super::scenarios::ShareScenario;
use super::state::FakeShare;

impl ShareRemote for FakeShare {
    fn create<'a>(
        &'a self,
        account: &'a AccountScope,
        ids: &'a [EntryId],
        expiration: &'a ShareExpiration,
        password: bool,
    ) -> ShareFuture<'a, CreatedShare> {
        Box::pin(async move {
            self.writes.fetch_add(1, Relaxed);
            let out = {
                let tree = sync::lock(&self.tree);
                let nodes = tree.get(account).ok_or(DomainError::DriveNotFound)?;
                let entries = ids
                    .iter()
                    .map(|id| {
                        nodes
                            .get(&id.0)
                            .map(|node| &node.entry)
                            .ok_or(DomainError::DriveNotFound)
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                let mut names: Vec<_> = entries.iter().map(|entry| entry.name.as_str()).collect();
                names.sort_unstable();
                let size_bytes = entries
                    .iter()
                    .try_fold(0u64, |total, entry| total.checked_add(entry.size_bytes?));
                let mut accounts = sync::lock(&self.accounts);
                let shares = accounts.entry(account.clone()).or_default();
                shares.next += 1;
                let id = format!("share-{}", shares.next);
                let out = CreatedShare {
                    record: ShareRecord {
                        id: ShareId(id.clone()),
                        name: names.join("、"),
                        status: ShareStatus::Active,
                        expiration_display_label: Some(expiration.status_label()),
                        status_label: None,
                        created_at: Some(NOW.into()),
                        modified_at: Some(NOW.into()),
                        size_bytes,
                        view_count: None,
                        save_count: None,
                        follower_count: None,
                        file_count: Some(ids.len() as u64),
                        // A single selected entry states its kind; a mixed
                        // selection has no single icon.
                        entry_kind: match entries.as_slice() {
                            [entry] => Some(entry.kind),
                            _ => None,
                        },
                    },
                    share_url: format!("https://mypikpak.com/s/DEMO-{id}"),
                    passcode: password.then(|| PASSCODE.into()),
                };
                shares.records.insert(0, out.clone());
                out
            };
            if self.scenario == ShareScenario::SessionSwitchDuringLateResponse {
                self.entered.notify_one();
                self.release.notified().await;
            }
            if self.scenario == ShareScenario::CreateTimeoutUnknown {
                return Err(DomainError::MutationUnknown);
            }
            Ok(out)
        })
    }

    fn list<'a>(
        &'a self,
        account: &'a AccountScope,
        query: &'a ShareListQuery,
    ) -> ShareFuture<'a, ShareListPage> {
        Box::pin(async move {
            self.lists.fetch_add(1, Relaxed);
            let accounts = sync::lock(&self.accounts);
            let shares: Vec<_> = accounts
                .get(account)
                .into_iter()
                .flat_map(|state| {
                    state
                        .records
                        .iter()
                        .filter(|item| !state.removed.contains(&item.record.id))
                })
                .collect();
            let links: std::collections::HashMap<_, _> = shares
                .iter()
                .filter(|item| !item.share_url.is_empty())
                .map(|item| {
                    (
                        item.record.id.clone(),
                        ShareListLink {
                            share_url: item.share_url.clone(),
                            pass_code: item.passcode.clone(),
                        },
                    )
                })
                .collect();
            let counts = ShareListCounts {
                all: shares.len() as u64,
                active: shares
                    .iter()
                    .filter(|item| item.record.status == ShareStatus::Active)
                    .count() as u64,
                expired: shares
                    .iter()
                    .filter(|item| item.record.status == ShareStatus::Expired)
                    .count() as u64,
            };
            let mut matching: Vec<_> = shares
                .iter()
                .map(|item| &item.record)
                .filter(|record| match query.filter {
                    ShareStatusFilter::All => true,
                    ShareStatusFilter::Active => record.status == ShareStatus::Active,
                    ShareStatusFilter::Expired => record.status == ShareStatus::Expired,
                })
                .collect();
            matching.sort_by_key(|record| {
                std::cmp::Reverse(match query.sort {
                    ShareSort::Created => &record.created_at,
                    ShareSort::Modified => &record.modified_at,
                })
            });
            let start = query
                .cursor
                .as_deref()
                .map(str::parse::<usize>)
                .transpose()
                .map_err(|_| DomainError::InvalidInput)?
                .unwrap_or(0);
            Ok(ShareListPage {
                items: matching
                    .iter()
                    .skip(start)
                    .take(PAGE_SIZE)
                    .map(|record| (*record).clone())
                    .collect(),
                next_cursor: (start.saturating_add(PAGE_SIZE) < matching.len())
                    .then(|| (start + PAGE_SIZE).to_string()),
                counts: Some(counts),
                links,
            })
        })
    }

    fn get<'a>(
        &'a self,
        account: &'a AccountScope,
        id: &'a ShareId,
    ) -> ShareFuture<'a, ShareDetail> {
        Box::pin(async move {
            sync::lock(&self.accounts)
                .get(account)
                .and_then(|shares| shares.records.iter().find(|item| item.record.id == *id))
                .cloned()
                .ok_or(DomainError::ShareNotFound)
        })
    }

    fn update<'a>(
        &'a self,
        account: &'a AccountScope,
        id: &'a ShareId,
        expiration: &'a ShareExpiration,
    ) -> ShareFuture<'a, ShareDetail> {
        Box::pin(async move {
            self.writes.fetch_add(1, Relaxed);
            let mut accounts = sync::lock(&self.accounts);
            let item = accounts
                .get_mut(account)
                .and_then(|shares| shares.records.iter_mut().find(|item| item.record.id == *id))
                .filter(|item| item.record.status == ShareStatus::Active)
                .ok_or(DomainError::ShareNotFound)?;
            item.record.expiration_display_label = Some(expiration.status_label());
            item.record.modified_at = Some(NOW.into());
            if self.scenario == ShareScenario::UpdateTimeoutUnknown {
                return Err(DomainError::MutationUnknown);
            }
            Ok(item.clone())
        })
    }

    fn revoke<'a>(
        &'a self,
        account: &'a AccountScope,
        ids: &'a [ShareId],
    ) -> ShareFuture<'a, Vec<BatchItemResult>> {
        Box::pin(async move {
            self.writes.fetch_add(1, Relaxed);
            let mut accounts = sync::lock(&self.accounts);
            let shares = accounts.entry(account.clone()).or_default();
            Ok(ids
                .iter()
                .enumerate()
                .map(|(index, id)| {
                    let Some(item) = shares.records.iter_mut().find(|item| item.record.id == *id)
                    else {
                        return result(&id.0, "", Some("share_not_found"));
                    };
                    if self.scenario == ShareScenario::RevokePartialFail && index == 1 {
                        return result(&id.0, &item.record.name, Some("network_failed"));
                    }
                    item.record.status = ShareStatus::Revoked;
                    shares.removed.insert(id.clone());
                    result(&id.0, &item.record.name, None)
                })
                .collect())
        })
    }

    fn resolve<'a>(
        &'a self,
        _: &'a AccountScope,
        code: &'a str,
        passcode: Option<&'a str>,
    ) -> ShareFuture<'a, ResolveOutcome> {
        self.resolves.fetch_add(1, Relaxed);
        Box::pin(async move { self.external(code, passcode) })
    }

    fn save<'a>(
        &'a self,
        account: &'a AccountScope,
        code: &'a str,
        passcode: Option<&'a str>,
        ids: &'a [String],
    ) -> ShareFuture<'a, SharedSave> {
        Box::pin(async move {
            self.writes.fetch_add(1, Relaxed);
            let ResolveOutcome::Ok(snapshot) = self.external(code, passcode)? else {
                return Err(DomainError::ShareNotFound);
            };
            let mut tree = sync::lock(&self.tree);
            let nodes = tree.get_mut(account).ok_or(DomainError::DriveNotFound)?;
            let landing = nodes
                .values()
                .find(|node| {
                    node.parent.is_none()
                        && node.entry.kind == EntryKind::Folder
                        && node.entry.name == "Pack From Shared"
                })
                .map(|node| node.entry.id.0.clone())
                .unwrap_or_else(|| "saved-shares-folder".into());
            if !nodes.contains_key(&landing) {
                nodes.insert(
                    landing.clone(),
                    Node {
                        parent: None,
                        pending: false,
                        entry: DriveEntry {
                            id: EntryId(landing.clone()),
                            name: "Pack From Shared".into(),
                            kind: EntryKind::Folder,
                            category: EntryCategory::Folder,
                            width: None,
                            height: None,
                            size_bytes: None,
                            content_hash: None,
                            modified_at: Some(NOW.into()),
                            created_at: Some(NOW.into()),
                            starred: false,
                        },
                    },
                );
            }
            let mut created = Vec::new();
            let mut items = Vec::new();
            for (index, id) in ids.iter().enumerate() {
                let raw_id = SharedRef::parse(&EntryId(id.clone()))
                    .map(|reference| reference.file_id)
                    .unwrap_or_else(|| id.clone());
                let item = snapshot
                    .items
                    .iter()
                    .find(|item| item.id == raw_id)
                    .ok_or(DomainError::InvalidInput)?;
                if (self.scenario == ShareScenario::SavePartialFail && index == 1)
                    || (self.scenario == ShareScenario::SaveTimeoutUnknown && index > 0)
                {
                    items.push(result(id, &item.name, Some("network_failed")));
                    continue;
                }
                let saved = format!("saved-share-{}", self.save_sequence.fetch_add(1, Relaxed));
                let folder = item.kind == "folder";
                nodes.insert(
                    saved.clone(),
                    Node {
                        parent: Some(landing.clone()),
                        pending: false,
                        entry: DriveEntry {
                            width: None,
                            height: None,
                            id: EntryId(saved.clone()),
                            name: item.name.clone(),
                            kind: if folder {
                                EntryKind::Folder
                            } else {
                                EntryKind::File
                            },
                            category: if folder {
                                EntryCategory::Folder
                            } else {
                                EntryCategory::Other
                            },
                            size_bytes: item.size_bytes,
                            content_hash: None,
                            modified_at: Some(NOW.into()),
                            created_at: Some(NOW.into()),
                            starred: false,
                        },
                    },
                );
                created.push((id.clone(), EntryId(saved)));
                items.push(result(id, &item.name, None));
            }
            if self.scenario == ShareScenario::SaveTimeoutUnknown {
                return Err(DomainError::MutationUnknown);
            }
            if self.scenario == ShareScenario::SaveNoMap {
                created.clear();
            }
            Ok(SharedSave {
                results: items,
                created,
            })
        })
    }

    // reuse-ignore: trait impl returning fake DrivePage entries; indexed_from_drive_entry builds search index rows
    fn browse<'a>(
        &'a self,
        _: &'a AccountScope,
        handle: &'a str,
        parent: Option<&'a EntryId>,
        _cursor: Option<&'a str>,
    ) -> ShareFuture<'a, DrivePage> {
        let handle = handle.to_owned();
        let parent_raw = parent.map(|id| {
            SharedRef::parse(id)
                .map(|reference| reference.file_id)
                .unwrap_or_else(|| id.0.clone())
        });
        Box::pin(async move {
            if !handle.starts_with("fake-") {
                return Err(DomainError::ShareNotFound);
            }
            let wrap = |file_id: &str| {
                SharedRef::new(&handle, file_id)
                    .map(|reference| reference.entry_id())
                    .unwrap_or_else(|| EntryId(file_id.to_owned()))
            };
            let entry = |id: &str,
                         name: &str,
                         kind: EntryKind,
                         category: EntryCategory,
                         size: Option<u64>| {
                DriveEntry {
                    width: (category == EntryCategory::Image || category == EntryCategory::Video)
                        .then_some(1920),
                    height: (category == EntryCategory::Image || category == EntryCategory::Video)
                        .then_some(1080),
                    id: wrap(id),
                    name: name.to_owned(),
                    kind,
                    category,
                    size_bytes: size,
                    content_hash: None,
                    modified_at: Some(NOW.into()),
                    created_at: Some(NOW.into()),
                    starred: false,
                }
            };
            let items = match parent_raw.as_deref() {
                None | Some("") => vec![
                    entry(
                        "shared-1",
                        "行程计划.pdf",
                        EntryKind::File,
                        EntryCategory::Doc,
                        Some(1024),
                    ),
                    entry(
                        "shared-2",
                        "旅行照片",
                        EntryKind::Folder,
                        EntryCategory::Folder,
                        None,
                    ),
                ],
                Some("shared-2") => vec![
                    entry(
                        "shared-2-sub",
                        "海边",
                        EntryKind::Folder,
                        EntryCategory::Folder,
                        None,
                    ),
                    entry(
                        "shared-2-img",
                        "sunset.jpg",
                        EntryKind::File,
                        EntryCategory::Image,
                        Some(204_800),
                    ),
                    entry(
                        "shared-2-vid",
                        "wave.mp4",
                        EntryKind::File,
                        EntryCategory::Video,
                        Some(4_096_000),
                    ),
                ],
                Some("shared-2-sub") => vec![entry(
                    "shared-2-sub-img",
                    "beach.png",
                    EntryKind::File,
                    EntryCategory::Image,
                    Some(102_400),
                )],
                Some(_) => return Err(DomainError::DriveNotFound),
            };
            Ok(DrivePage {
                items,
                next_cursor: None,
            })
        })
    }
}
