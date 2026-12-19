use std::{
    sync::{Arc, Mutex, Weak, atomic::Ordering},
    time::Duration,
};

use mypikpak_domain::{
    error::DomainError,
    playback::{EntryId, MediaCategory},
};
use tokio::task::JoinHandle;

use crate::{drive::ForegroundActivityGate, session::SessionService};

use super::{
    PlaybackRemote, PlaybackService,
    descriptor_cache::{CachedOpen, DescriptorCache},
    session::SessionRecord,
};

#[derive(Default)]
pub(super) struct DriverState {
    id: u64,
    switching: bool,
    handle: Option<JoinHandle<()>>,
}

impl DriverState {
    fn invalidate(&mut self) -> Option<JoinHandle<()>> {
        self.id += 1;
        let handle = self.handle.take()?;
        handle.abort();
        Some(handle)
    }
}

impl SessionRecord {
    pub(super) fn stop_prefetch_for_switch(&self) -> Option<JoinHandle<()>> {
        let mut state = crate::shared::sync::lock(&self.prefetch);
        state.switching = true;
        state.invalidate()
    }

    pub(super) fn claim_release(&self) -> bool {
        let mut state = crate::shared::sync::lock(&self.prefetch);
        if self.released.swap(true, Ordering::AcqRel) {
            return false;
        }
        drop(state.invalidate());
        true
    }
}

#[derive(Clone)]
pub(super) struct NeighborPrefetch {
    remote: Arc<dyn PlaybackRemote>,
    session: Arc<SessionService>,
    cache: Arc<Mutex<DescriptorCache>>,
    foreground: Arc<ForegroundActivityGate>,
    tasks: crate::shared::tasks::TaskRegistry,
}

impl PlaybackService {
    pub(super) fn neighbor_prefetch(&self) -> NeighborPrefetch {
        NeighborPrefetch {
            remote: self.remote.clone(),
            session: self.session.clone(),
            cache: self.descriptor_cache.clone(),
            foreground: self.foreground_gate.clone(),
            tasks: self.tasks.clone(),
        }
    }
}

impl NeighborPrefetch {
    pub(super) fn install(&self, record: &Arc<SessionRecord>) {
        self.install_inner(record, false);
    }

    pub(super) fn switch_settled(&self, record: &Arc<SessionRecord>) {
        self.install_inner(record, true);
    }

    fn install_inner(&self, record: &Arc<SessionRecord>, switch_settled: bool) {
        // Read the film before taking prefetch. Retain core until installation
        // so a newer film snapshot cannot install before this one.
        let core = crate::shared::sync::lock(&record.core);
        let index = core.film.index as usize;
        let targets: Vec<_> = [index.checked_sub(1), index.checked_add(1)]
            .into_iter()
            .flatten()
            .filter_map(|neighbor| core.film.items.get(neighbor))
            .filter(|entry| entry.category == MediaCategory::Video)
            .map(|entry| entry.entry_id.clone())
            .collect();
        let mut state = crate::shared::sync::lock(&record.prefetch);
        if switch_settled {
            state.switching = false;
        }
        if record.is_released() || state.switching {
            return;
        }
        drop(state.invalidate());
        if !targets.is_empty() {
            let driver = self.clone();
            let record = Arc::downgrade(record);
            let id = state.id;
            state.handle = Some(self.tasks.spawn(
                "playback.neighbor-prefetch",
                crate::shared::tasks::TaskScope::Global,
                driver.run(record, id, targets),
            ));
        }
    }

    async fn run(self, record: Weak<SessionRecord>, id: u64, targets: Vec<EntryId>) {
        let Some(owner) = record.upgrade() else {
            return;
        };
        let account = owner.account.clone();
        let epoch = owner.login_epoch;
        let login = owner.login_session.clone();
        drop(owner);

        for target in targets {
            while self.foreground.active_count() != 0 {
                self.foreground
                    .yield_if_busy(Duration::from_millis(crate::limits::FOREGROUND_YIELD_MS))
                    .await;
            }
            if crate::shared::sync::lock(&self.cache)
                .get(&account, epoch, &target)
                .is_some()
            {
                continue;
            }
            if self
                .session
                .with_committed_account(&login, Some(epoch), |_, _| Ok(()))
                .is_err()
            {
                return;
            }
            let Ok(Some(resolved)) = self.remote.resolve_open(&account, &target).await else {
                continue;
            };
            let Some(record) = record.upgrade() else {
                return;
            };
            let state = crate::shared::sync::lock(&record.prefetch);
            if state.id != id || record.is_released() {
                return;
            }
            let committed = self.session.with_committed_account(
                &record.login_session,
                Some(epoch),
                |_, committed| {
                    if committed != &account {
                        return Err(DomainError::SessionChanged);
                    }
                    crate::shared::sync::lock(&self.cache).insert(
                        &account,
                        epoch,
                        &target,
                        CachedOpen {
                            entry: resolved.entry,
                            descriptor: resolved.descriptor,
                            initial_grant: resolved.initial_grant,
                            cached_at: crate::shared::clock::monotonic_now(),
                        },
                    );
                    Ok(())
                },
            );
            if committed.is_err() {
                return;
            }
        }
    }
}

/// A cancelled or failed switch also reopens the install gate. Its cached
/// target is provisional until the new generation commits.
pub(super) struct SwitchPrefetch<'a> {
    service: &'a PlaybackService,
    record: &'a Arc<SessionRecord>,
    target: &'a EntryId,
    committed: bool,
}

impl<'a> SwitchPrefetch<'a> {
    pub(super) fn new(
        service: &'a PlaybackService,
        record: &'a Arc<SessionRecord>,
        target: &'a EntryId,
    ) -> Self {
        Self {
            service,
            record,
            target,
            committed: false,
        }
    }

    pub(super) fn committed(&mut self) {
        self.committed = true;
    }
}

impl Drop for SwitchPrefetch<'_> {
    fn drop(&mut self) {
        if !self.committed {
            crate::shared::sync::lock(&self.service.descriptor_cache).evict_epoch(
                &self.record.account,
                self.record.login_epoch,
                self.target,
            );
        }
        self.service.neighbor_prefetch().switch_settled(self.record);
    }
}
