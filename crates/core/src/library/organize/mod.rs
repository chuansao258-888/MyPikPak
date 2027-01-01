mod classify;
mod plan;
mod read;
mod run;
mod undo;

pub use crate::limits::LIBRARY_ORGANIZE_STATUS_ITEMS_MAX;
pub use classify::{
    GroupDecision, NameFit, NameNumbers, NameShape, better_match, classify_file_name,
    classify_folder_name, compare_pair_names, decide_group, decide_shape, family_number, file_kind,
    own_folder_name, pair_ticked, same_work_parts, scan_numbers, title_similarity, title_text,
};

use mypikpak_domain::{
    error::DomainError,
    library::{OrganizeMetadataNote, OrganizePlan, OrganizePlanNotice, OrganizePlanPage},
};
use std::{
    collections::{HashMap, HashSet},
    future::Future,
    pin::Pin,
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
};

use crate::session::SessionService;
use crate::shared::sync::lock;
use crate::shared::tasks::{TaskRegistry, TaskScope};

pub type OrganizeFuture<'a, T> = Pin<Box<dyn Future<Output = Result<T, DomainError>> + Send + 'a>>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OrganizePlanStart {
    pub plan_id: String,
    pub destination_id: String,
    pub all_together: bool,
    pub total: u32,
    pub ready: u32,
    pub left_out: u32,
    pub page: OrganizePlanPage,
    pub notices: Vec<OrganizePlanNotice>,
    pub metadata_kept: Vec<OrganizeMetadataNote>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OrganizeCloudEntry {
    pub entry_id: String,
    pub parent_id: Option<String>,
    pub name: String,
    pub folder: bool,
    pub created_at: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OrganizeMutationOutcome {
    Succeeded {
        entry_id: Option<String>,
        final_name: Option<String>,
    },
    Failed,
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OrganizeEntryResult {
    pub entry_id: String,
    pub outcome: OrganizeMutationOutcome,
}

/// The host adapter over DriveService and TrashService (LIB-B39/B40).
pub trait OrganizeCloud: Send + Sync {
    fn create_folder<'a>(
        &'a self,
        session: &'a str,
        request_id: &'a str,
        parent: &'a str,
        name: &'a str,
    ) -> OrganizeFuture<'a, OrganizeMutationOutcome>;
    // reuse-ignore: organizer batch move port; DriveRemote::move_entries is the drive port
    fn user_write_version(&self) -> Option<u64> {
        None
    }

    fn rename_folder<'a>(
        &'a self,
        session: &'a str,
        request_id: &'a str,
        id: &'a str,
        name: &'a str,
    ) -> OrganizeFuture<'a, OrganizeMutationOutcome>;

    // reuse-ignore: the port the organize run writes through; the host implements it over the drive service
    fn move_entries<'a>(
        &'a self,
        session: &'a str,
        request_id: &'a str,
        entries: &'a [OrganizeCloudEntry],
        target: &'a str,
        target_head: Option<&'a OrganizeCloudEntry>,
        user_write_version: Option<u64>,
    ) -> OrganizeFuture<'a, Vec<OrganizeEntryResult>>;
    fn trash_entry<'a>(
        &'a self,
        session: &'a str,
        request_id: &'a str,
        entry_id: &'a str,
    ) -> OrganizeFuture<'a, OrganizeMutationOutcome>;
    /// Existing DriveService pending receipt for an unknown answer.
    fn pending_receipt<'a>(
        &'a self,
        session: &'a str,
        request_id: &'a str,
    ) -> OrganizeFuture<'a, String>;
    /// Existing DriveService reconcile for a pending receipt.
    fn reconcile_mutation<'a>(
        &'a self,
        session: &'a str,
        receipt: &'a str,
    ) -> OrganizeFuture<'a, Vec<OrganizeEntryResult>>;
    fn entry<'a>(
        &'a self,
        session: &'a str,
        entry_id: &'a str,
    ) -> OrganizeFuture<'a, Option<OrganizeCloudEntry>>;
    /// Live listing including staging names (used only by LIB-B40 undo).
    fn list_live<'a>(
        &'a self,
        session: &'a str,
        parent_id: &'a str,
    ) -> OrganizeFuture<'a, Vec<OrganizeCloudEntry>>;
    /// LIB-B68: reads one folder to its end into the search index.
    fn read_folder<'a>(&'a self, _session: &'a str, _folder_id: &'a str) -> OrganizeFuture<'a, ()> {
        Box::pin(async { Err(DomainError::UnsupportedCapability) })
    }
}

pub(super) struct StoredPlan {
    pub epoch: u64,
    pub last_used_ms: i64,
    pub plan: OrganizePlan,
}

/// LIB-B68: one preview of a session; the newest is the only one that goes on.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct PreviewTurn {
    epoch: u64,
    turn: u64,
}

pub(super) struct ActiveRun {
    pub run_id: String,
    stop: AtomicBool,
    stop_tx: tokio::sync::watch::Sender<bool>,
}

impl ActiveRun {
    pub fn request_stop(&self) {
        self.stop.store(true, Ordering::SeqCst);
        let _ = self.stop_tx.send(true);
    }

    pub fn stopped(&self) -> bool {
        self.stop.load(Ordering::SeqCst)
    }

    pub fn watch(&self) -> tokio::sync::watch::Receiver<bool> {
        self.stop_tx.subscribe()
    }
}

#[derive(Default)]
struct OrganizeStateInner {
    plans: HashMap<String, StoredPlan>,
    previews: HashMap<String, PreviewTurn>,
    active: HashMap<String, Arc<ActiveRun>>,
    watched_epochs: HashSet<u64>,
}

#[derive(Default)]
pub struct OrganizeState {
    cloud: OnceLock<Arc<dyn OrganizeCloud>>,
    inner: Arc<Mutex<OrganizeStateInner>>,
    start_gate: tokio::sync::Mutex<()>,
    event_seq: AtomicU64,
    preview_seq: AtomicU64,
}

impl OrganizeState {
    /// LIB-B58: one monotonic counter per process, never reset across runs or undos.
    pub(super) fn next_event_seq(&self) -> u64 {
        self.event_seq
            .fetch_add(1, Ordering::SeqCst)
            .saturating_add(1)
    }

    pub(super) fn event_seq(&self) -> u64 {
        self.event_seq.load(Ordering::SeqCst)
    }

    pub fn attach_cloud(&self, cloud: Arc<dyn OrganizeCloud>) {
        let _ = self.cloud.set(cloud);
    }

    pub(super) fn cloud(&self) -> Result<Arc<dyn OrganizeCloud>, DomainError> {
        self.cloud
            .get()
            .cloned()
            .ok_or(DomainError::UnsupportedCapability)
    }

    /// LIB-B68: a new preview ends the older one of the session.
    pub(super) fn begin_preview(&self, session: &str, epoch: u64) -> PreviewTurn {
        let mut state = lock(&self.inner);
        let turn = PreviewTurn {
            epoch,
            turn: self.preview_seq.fetch_add(1, Ordering::SeqCst),
        };
        state.previews.insert(session.to_owned(), turn);
        turn
    }

    pub(super) fn preview_goes_on(&self, session: &str, turn: PreviewTurn) -> bool {
        lock(&self.inner).previews.get(session) == Some(&turn)
    }

    /// ORG-5: one plan per session, the newest replaces the previous one. The
    /// plan of a `preview` that a newer one ended is refused.
    pub(super) fn store_plan(
        &self,
        plan: OrganizePlan,
        session: &str,
        epoch: u64,
        preview: Option<PreviewTurn>,
        now_ms: i64,
    ) -> Result<(), DomainError> {
        let mut state = lock(&self.inner);
        if preview.is_some_and(|turn| state.previews.get(session) != Some(&turn)) {
            return Err(DomainError::Cancelled);
        }
        state.plans.insert(
            session.to_owned(),
            StoredPlan {
                epoch,
                last_used_ms: now_ms,
                plan,
            },
        );
        Ok(())
    }

    /// ORG-5: sign-out (an epoch change or a closed session) clears the plan.
    pub(super) fn watch_session(
        &self,
        session: &str,
        epoch: u64,
        session_service: &Arc<SessionService>,
        tasks: &TaskRegistry,
    ) {
        {
            let mut state = lock(&self.inner);
            if !state.watched_epochs.insert(epoch) {
                return;
            }
        }
        let mut changes = session_service.observe_commits();
        let inner = Arc::clone(&self.inner);
        let session_id = session.to_owned();
        let session_service = Arc::clone(session_service);
        tasks.spawn("library.organize-plans", TaskScope::Global, async move {
            while let Some(event) = changes.recv().await {
                drop(event);
                let same = session_service
                    .with_committed_account(&session_id, None, |current, _| Ok(current == epoch))
                    .unwrap_or(false);
                if !same {
                    break;
                }
            }
            drop(changes);
            OrganizeState::clear_plans(&inner, &session_id, epoch);
        });
    }

    fn clear_plans(inner: &Mutex<OrganizeStateInner>, session: &str, epoch: u64) {
        let mut state = lock(inner);
        state
            .plans
            .retain(|stored_session, stored| !(stored_session == session && stored.epoch == epoch));
        state
            .previews
            .retain(|stored_session, turn| !(stored_session == session && turn.epoch == epoch));
        state.watched_epochs.remove(&epoch);
    }

    pub(super) fn plan(
        &self,
        session: &str,
        epoch: u64,
        plan_id: &str,
        now_ms: i64,
    ) -> Result<OrganizePlan, DomainError> {
        let mut state = lock(&self.inner);
        let stored = state
            .plans
            .get_mut(session)
            .filter(|stored| stored.epoch == epoch && stored.plan.plan_id == plan_id)
            .ok_or(DomainError::OperationNotFound)?;
        stored.last_used_ms = now_ms;
        Ok(stored.plan.clone())
    }

    /// Ruling 1: counts active organize runs plus open plans used within `idle_ms`.
    // reuse-ignore: organize run/plan idle counter; jobs/state.rs counts scrape jobs
    pub(super) fn active_work_count(&self, now_ms: i64, idle_ms: i64) -> usize {
        let mut state = lock(&self.inner);
        state
            .plans
            .retain(|_, stored| now_ms.saturating_sub(stored.last_used_ms) < idle_ms);
        state.active.len().saturating_add(state.plans.len())
    }

    /// A10: serializes the check and the active flag of a start/resume/undo.
    pub(super) async fn start_gate(&self) -> tokio::sync::MutexGuard<'_, ()> {
        self.start_gate.lock().await
    }

    /// A4/A10: the one critical section that checks and sets the active run.
    pub(super) fn claim_active(
        &self,
        session: &str,
        run_id: &str,
    ) -> Result<Arc<ActiveRun>, DomainError> {
        let mut state = lock(&self.inner);
        if state.active.contains_key(session) {
            return Err(DomainError::RequestConflict);
        }
        let (stop_tx, _) = tokio::sync::watch::channel(false);
        let active = Arc::new(ActiveRun {
            run_id: run_id.to_owned(),
            stop: AtomicBool::new(false),
            stop_tx,
        });
        state.active.insert(session.to_owned(), Arc::clone(&active));
        Ok(active)
    }

    pub(super) fn clear_active(&self, session: &str, run_id: &str) {
        let mut state = lock(&self.inner);
        if state
            .active
            .get(session)
            .is_some_and(|active| active.run_id == run_id)
        {
            state.active.remove(session);
        }
    }

    pub(super) fn active_run(&self, session: &str) -> Option<String> {
        lock(&self.inner)
            .active
            .get(session)
            .map(|active| active.run_id.clone())
    }

    pub(super) fn stop_active(&self, session: &str, run_id: Option<&str>) -> bool {
        let state = lock(&self.inner);
        if let Some(active) = state.active.get(session)
            && run_id.is_none_or(|wanted| wanted == active.run_id)
        {
            active.request_stop();
            return true;
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::OrganizeState;
    use mypikpak_domain::{error::DomainError, library::OrganizePlan};

    fn plan(plan_id: &str) -> OrganizePlan {
        OrganizePlan {
            plan_id: plan_id.to_owned(),
            destination_id: "dest".to_owned(),
            all_together: false,
            rows: Vec::new(),
            notices: Vec::new(),
            metadata_kept: Vec::new(),
            total: 0,
            ready: 0,
            left_out: 0,
        }
    }

    #[test]
    fn lib_b34_one_plan_per_session_and_sign_out_clears_it() {
        let state = OrganizeState::default();
        state.store_plan(plan("p1"), "s1", 1, None, 0).unwrap();
        state.store_plan(plan("p2"), "s1", 1, None, 0).unwrap();
        assert_eq!(
            state.plan("s1", 1, "p1", 0),
            Err(DomainError::OperationNotFound)
        );
        assert_eq!(state.plan("s1", 1, "p2", 0).unwrap().plan_id, "p2");
        OrganizeState::clear_plans(&state.inner, "s1", 1);
        assert_eq!(
            state.plan("s1", 1, "p2", 0),
            Err(DomainError::OperationNotFound)
        );
    }

    #[test]
    fn lib_b68_an_older_preview_never_replaces_the_plan_of_a_newer_one() {
        let state = OrganizeState::default();
        let older = state.begin_preview("s1", 1);
        let other = state.begin_preview("s2", 2);
        let newer = state.begin_preview("s1", 1);
        assert!(!state.preview_goes_on("s1", older));
        assert!(state.preview_goes_on("s2", other));
        assert_eq!(
            state.store_plan(plan("p2"), "s1", 1, Some(newer), 0),
            Ok(())
        );
        assert_eq!(
            state.store_plan(plan("p1"), "s1", 1, Some(older), 0),
            Err(DomainError::Cancelled)
        );
        assert_eq!(state.plan("s1", 1, "p2", 0).unwrap().plan_id, "p2");
        OrganizeState::clear_plans(&state.inner, "s1", 1);
        assert!(!state.preview_goes_on("s1", newer));
    }

    #[test]
    fn lib_b58_event_seq_advances_monotonically_without_reset() {
        let state = OrganizeState::default();
        assert_eq!(state.event_seq(), 0);
        assert_eq!(state.next_event_seq(), 1);
        assert_eq!(state.event_seq(), 1);
        assert_eq!(state.next_event_seq(), 2);
        assert_eq!(state.next_event_seq(), 3);
        assert_eq!(state.event_seq(), 3);
    }
}
