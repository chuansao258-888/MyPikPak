use mypikpak_domain::{
    error::DomainError,
    session::AccountScope,
    share::{
        CreatedShare, ExternalShareSnapshot, ExternalUnavailableReason, ResolveOutcome, ShareId,
        ShareRecord, ShareStatus, SharedFileItem,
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

use crate::drive::{FakeDrive, Tree};

use super::fixtures::{EXTERNAL, PASSCODE, SHARES};
use super::helpers::{kind_from_name, number, text};
use super::scenarios::ShareScenario;

#[derive(Default)]
pub(super) struct AccountShares {
    pub(super) next: u64,
    pub(super) records: Vec<CreatedShare>,
    pub(super) removed: HashSet<ShareId>,
}

pub struct FakeShare {
    pub(super) scenario: ShareScenario,
    pub(super) accounts: Mutex<HashMap<AccountScope, AccountShares>>,
    pub(super) tree: Arc<Mutex<Tree>>,
    pub(super) writes: AtomicUsize,
    pub(super) lists: AtomicUsize,
    pub(super) resolves: AtomicUsize,
    pub(super) save_sequence: AtomicUsize,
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
                        status_label: None,
                        created_at: text(created),
                        modified_at: text(modified),
                        size_bytes: number(size),
                        view_count: number(views),
                        save_count: number(saves),
                        follower_count: number(followers),
                        file_count: number(files),
                        entry_kind: Some(kind_from_name(name)),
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

    pub(super) fn external(
        &self,
        code: &str,
        passcode: Option<&str>,
    ) -> Result<ResolveOutcome, DomainError> {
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
