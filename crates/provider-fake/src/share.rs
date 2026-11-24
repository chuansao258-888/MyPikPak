use mypikpak_core::share::{ShareFuture, ShareRemote};
use mypikpak_domain::{
    drive::{BatchItemResult, DriveEntry, EntryCategory, EntryId, EntryKind, MutationOutcome},
    error::DomainError,
    session::AccountScope,
    share::{
        CreatedShare, ExternalShareSnapshot, ExternalUnavailableReason, ResolveOutcome,
        ShareDetail, ShareExpiration, ShareId, ShareListCounts, ShareListPage, ShareListQuery,
        ShareRecord, ShareSort, ShareStatus, ShareStatusFilter, SharedFileItem,
    },
};
use std::{
    collections::{HashMap, HashSet},
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering::Relaxed},
    },
};
use tokio::sync::Notify;

use crate::drive::{FakeDrive, Node, Tree};

const SHARES: &str = include_str!("../../../specs/fixtures/share/shares.tsv");
const EXTERNAL: &str = include_str!("../../../specs/fixtures/share/external.tsv");
const PAGE_SIZE: usize = 4;
const NOW: &str = "2026-11-23T18:00:00+08:00";
const PASSCODE: &str = "2468";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ShareScenario {
    #[default]
    CreateOk,
    CreateWithPasscode,
    ListMixedStatuses,
    UpdateOk,
    UpdateRejectedOnExpired,
    RevokeOk,
    RevokePartialFail,
    CreateTimeoutUnknown,
    UpdateTimeoutUnknown,
    SavePartialFail,
    SaveTimeoutUnknown,
    ResolveOk,
    ResolvePasscodeRequired,
    ResolveExpired,
    ResolveRevoked,
    ResolveNotFound,
    SessionSwitchDuringLateResponse,
}

#[derive(Default)]
struct AccountShares {
    next: u64,
    records: Vec<CreatedShare>,
    removed: HashSet<ShareId>,
}

pub struct FakeShare {
    scenario: ShareScenario,
    accounts: Mutex<HashMap<AccountScope, AccountShares>>,
    tree: Arc<Mutex<Tree>>,
    writes: AtomicUsize,
    lists: AtomicUsize,
    resolves: AtomicUsize,
    save_sequence: AtomicUsize,
    pub entered: Notify,
    pub release: Notify,
}

impl FakeShare {
    pub fn new(scenario: ShareScenario) -> Self {
        Self::with_tree(FakeDrive::new_shared_tree(), scenario)
    }

    pub fn with_tree(tree: Arc<Mutex<Tree>>, scenario: ShareScenario) -> Self {
        let mut accounts = HashMap::<_, AccountShares>::new();
        for row in SHARES.lines() {
            let columns: Vec<_> = row.split('\t').collect();
            let [
                account,
                id,
                code,
                name,
                status,
                expiration,
                created,
                modified,
                size,
                views,
                saves,
                followers,
                files,
            ] = columns.as_slice()
            else {
                panic!("invalid synthetic share fixture");
            };
            let status = match *status {
                "active" => ShareStatus::Active,
                "expired" => ShareStatus::Expired,
                "revoked" => ShareStatus::Revoked,
                _ => panic!("invalid synthetic share status"),
            };
            accounts
                .entry(account.to_string())
                .or_default()
                .records
                .push(CreatedShare {
                    share_url: format!("https://mypikpak.com/s/{code}"),
                    passcode: None,
                    record: ShareRecord {
                        id: ShareId(id.to_string()),
                        name: name.to_string(),
                        status,
                        expiration_display_label: text(expiration),
                        created_at: text(created),
                        modified_at: text(modified),
                        size_bytes: number(size),
                        view_count: number(views),
                        save_count: number(saves),
                        follower_count: number(followers),
                        file_count: number(files),
                    },
                });
        }
        Self {
            scenario,
            accounts: Mutex::new(accounts),
            tree,
            writes: AtomicUsize::new(0),
            lists: AtomicUsize::new(0),
            resolves: AtomicUsize::new(0),
            save_sequence: AtomicUsize::new(0),
            entered: Notify::new(),
            release: Notify::new(),
        }
    }

    pub fn write_calls(&self) -> usize {
        self.writes.load(Relaxed)
    }
    pub fn list_calls(&self) -> usize {
        self.lists.load(Relaxed)
    }
    pub fn resolve_calls(&self) -> usize {
        self.resolves.load(Relaxed)
    }

    fn external(&self, code: &str, passcode: Option<&str>) -> Result<ResolveOutcome, DomainError> {
        let reason = match (self.scenario, code) {
            (ShareScenario::ResolveExpired, _) | (_, "DEMO-expired") => {
                Some(ExternalUnavailableReason::Expired)
            }
            (ShareScenario::ResolveRevoked, _) | (_, "DEMO-revoked") => {
                Some(ExternalUnavailableReason::Revoked)
            }
            (ShareScenario::ResolveNotFound, _) => Some(ExternalUnavailableReason::NotFound),
            (_, "DEMO-external" | "DEMO-password") => None,
            _ => Some(ExternalUnavailableReason::NotFound),
        };
        if let Some(reason) = reason {
            return Ok(ResolveOutcome::Unavailable { reason });
        }
        if matches!(self.scenario, ShareScenario::ResolvePasscodeRequired)
            || code == "DEMO-password"
        {
            match passcode {
                None => return Ok(ResolveOutcome::PasscodeRequired),
                Some(PASSCODE) => {}
                Some(_) => return Err(DomainError::PasscodeInvalid),
            }
        }
        let items = EXTERNAL
            .lines()
            .map(|row| {
                let columns: Vec<_> = row.split('\t').collect();
                let [id, name, kind, size] = columns.as_slice() else {
                    panic!("invalid synthetic external fixture");
                };
                SharedFileItem {
                    id: id.to_string(),
                    name: name.to_string(),
                    kind: kind.to_string(),
                    size_bytes: number(size),
                }
            })
            .collect();
        Ok(ResolveOutcome::Ok(ExternalShareSnapshot {
            title_label: Some("分享文件".into()),
            items,
        }))
    }
}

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
                let tree = self.tree.lock().unwrap();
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
                let mut accounts = self.accounts.lock().unwrap();
                let shares = accounts.entry(account.clone()).or_default();
                shares.next += 1;
                let id = format!("share-{}", shares.next);
                let out = CreatedShare {
                    record: ShareRecord {
                        id: ShareId(id.clone()),
                        name: names.join("、"),
                        status: ShareStatus::Active,
                        expiration_display_label: Some(expiration.display_label()),
                        created_at: Some(NOW.into()),
                        modified_at: Some(NOW.into()),
                        size_bytes,
                        view_count: None,
                        save_count: None,
                        follower_count: None,
                        file_count: Some(ids.len() as u64),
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
            let accounts = self.accounts.lock().unwrap();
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
            })
        })
    }

    fn get<'a>(
        &'a self,
        account: &'a AccountScope,
        id: &'a ShareId,
    ) -> ShareFuture<'a, ShareDetail> {
        Box::pin(async move {
            self.accounts
                .lock()
                .unwrap()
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
            let mut accounts = self.accounts.lock().unwrap();
            let item = accounts
                .get_mut(account)
                .and_then(|shares| shares.records.iter_mut().find(|item| item.record.id == *id))
                .filter(|item| item.record.status == ShareStatus::Active)
                .ok_or(DomainError::ShareNotFound)?;
            item.record.expiration_display_label = Some(expiration.display_label());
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
            let mut accounts = self.accounts.lock().unwrap();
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
        target: Option<&'a EntryId>,
    ) -> ShareFuture<'a, Vec<BatchItemResult>> {
        Box::pin(async move {
            self.writes.fetch_add(1, Relaxed);
            let ResolveOutcome::Ok(snapshot) = self.external(code, passcode)? else {
                return Err(DomainError::ShareNotFound);
            };
            let mut tree = self.tree.lock().unwrap();
            let nodes = tree.get_mut(account).ok_or(DomainError::DriveNotFound)?;
            if target.is_some_and(|target| {
                nodes
                    .get(&target.0)
                    .is_none_or(|node| node.entry.kind != EntryKind::Folder)
            }) {
                return Err(DomainError::DriveNotFound);
            }
            let mut items = Vec::new();
            for (index, id) in ids.iter().enumerate() {
                let item = snapshot
                    .items
                    .iter()
                    .find(|item| item.id == *id)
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
                        parent: target.map(|id| id.0.clone()),
                        entry: DriveEntry {
                            id: EntryId(saved),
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
                            modified_at: Some(NOW.into()),
                            starred: false,
                        },
                    },
                );
                items.push(result(id, &item.name, None));
            }
            if self.scenario == ShareScenario::SaveTimeoutUnknown {
                return Err(DomainError::MutationUnknown);
            }
            Ok(items)
        })
    }
}

fn text(value: &str) -> Option<String> {
    (!value.is_empty()).then(|| value.to_owned())
}
fn number(value: &str) -> Option<u64> {
    text(value).map(|number| number.parse().expect("invalid synthetic share number"))
}

fn result(id: &str, name: &str, code: Option<&str>) -> BatchItemResult {
    BatchItemResult {
        entry_id: EntryId(id.into()),
        name: name.into(),
        outcome: if code.is_some() {
            MutationOutcome::Failed
        } else {
            MutationOutcome::Succeeded
        },
        final_name: None,
        code: code.map(str::to_owned),
        receipt: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn query() -> ShareListQuery {
        ShareListQuery {
            cursor: None,
            filter: ShareStatusFilter::All,
            sort: ShareSort::Created,
        }
    }

    #[tokio::test]
    async fn fixture_is_deterministic_paged_and_account_scoped() {
        let share = FakeShare::new(ShareScenario::ListMixedStatuses);
        let account = "synthetic-a".to_owned();
        let other = "synthetic-b".to_owned();
        let a = share.list(&account, &query()).await.unwrap();
        assert_eq!(a.items.len(), 4);
        assert_eq!(a.counts.as_ref().unwrap().all, 5);
        assert!(
            a.items
                .iter()
                .any(|record| record.status == ShareStatus::Revoked)
        );
        assert!(a.items.iter().any(|record| record.follower_count.is_none()));
        let b = share
            .list(
                &account,
                &ShareListQuery {
                    cursor: a.next_cursor.clone(),
                    ..query()
                },
            )
            .await
            .unwrap();
        assert_eq!(b.items.len(), 1);
        assert!(b.next_cursor.is_none());
        assert_eq!(
            FakeShare::new(ShareScenario::ListMixedStatuses)
                .list(&account, &query())
                .await
                .unwrap(),
            a
        );
        assert_eq!(
            share.get(&other, &a.items[0].id).await,
            Err(DomainError::ShareNotFound)
        );
        assert_eq!(share.list(&other, &query()).await.unwrap().items.len(), 1);
        assert_eq!(
            share.resolve(&other, "DEMO-a", None).await.unwrap(),
            ResolveOutcome::Unavailable {
                reason: ExternalUnavailableReason::NotFound
            }
        );
    }

    #[tokio::test]
    async fn fake_preserves_revoked_and_expired_states_and_reports_partial_revoke() {
        let share = FakeShare::new(ShareScenario::RevokePartialFail);
        let account = "synthetic-a".to_owned();
        for id in ["fixture-share-b", "fixture-share-c"] {
            assert_eq!(
                share
                    .update(&account, &ShareId(id.into()), &ShareExpiration::Forever)
                    .await,
                Err(DomainError::ShareNotFound)
            );
        }
        let first = ShareId("fixture-share-a".into());
        let second = ShareId("fixture-share-d".into());
        let results = share
            .revoke(&account, &[first.clone(), second.clone()])
            .await
            .unwrap();
        assert_eq!(results[0].outcome, MutationOutcome::Succeeded);
        assert_eq!(results[1].outcome, MutationOutcome::Failed);
        assert_eq!(
            share.get(&account, &first).await.unwrap().record.status,
            ShareStatus::Revoked
        );
        assert_eq!(
            share.get(&account, &second).await.unwrap().record.status,
            ShareStatus::Active
        );
        assert_eq!(
            share
                .list(&account, &query())
                .await
                .unwrap()
                .counts
                .unwrap()
                .all,
            4
        );
    }
}
