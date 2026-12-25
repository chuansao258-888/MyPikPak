mod classify;
mod plan;
mod run;
mod undo;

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
    collections::HashMap,
    future::Future,
    pin::Pin,
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicBool, Ordering},
    },
};

use crate::shared::sync::lock;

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

/// The host adapter over DriveService and TrashService (LIB-B39/B40).
pub trait OrganizeCloud: Send + Sync {
    fn create_folder<'a>(
        &'a self,
        session: &'a str,
        request_id: &'a str,
        parent: &'a str,
        name: &'a str,
    ) -> OrganizeFuture<'a, OrganizeMutationOutcome>;
    fn move_entry<'a>(
        &'a self,
        session: &'a str,
        request_id: &'a str,
        entry_id: &'a str,
        target: &'a str,
    ) -> OrganizeFuture<'a, OrganizeMutationOutcome>;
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
    ) -> OrganizeFuture<'a, OrganizeMutationOutcome>;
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
}

pub(super) struct StoredPlan {
    pub session: String,
    pub epoch: u64,
    pub plan: OrganizePlan,
}

pub(super) struct ActiveRun {
    pub run_id: String,
    pub stop: Arc<AtomicBool>,
}

impl ActiveRun {
    pub fn request_stop(&self) {
        self.stop.store(true, Ordering::SeqCst);
    }
}

#[derive(Default)]
struct OrganizeStateInner {
    plans: HashMap<String, StoredPlan>,
    active: HashMap<String, ActiveRun>,
}

#[derive(Default)]
pub struct OrganizeState {
    cloud: OnceLock<Arc<dyn OrganizeCloud>>,
    inner: Mutex<OrganizeStateInner>,
}

impl OrganizeState {
    pub fn attach_cloud(&self, cloud: Arc<dyn OrganizeCloud>) {
        let _ = self.cloud.set(cloud);
    }

    pub(super) fn cloud(&self) -> Result<Arc<dyn OrganizeCloud>, DomainError> {
        self.cloud
            .get()
            .cloned()
            .ok_or(DomainError::UnsupportedCapability)
    }

    pub(super) fn store_plan(&self, plan: OrganizePlan, session: &str, epoch: u64) {
        let mut state = lock(&self.inner);
        state.plans.insert(
            plan.plan_id.clone(),
            StoredPlan {
                session: session.to_owned(),
                epoch,
                plan,
            },
        );
    }

    pub(super) fn plan(
        &self,
        session: &str,
        epoch: u64,
        plan_id: &str,
    ) -> Result<OrganizePlan, DomainError> {
        let state = lock(&self.inner);
        state
            .plans
            .get(plan_id)
            .filter(|stored| stored.session == session && stored.epoch == epoch)
            .map(|stored| stored.plan.clone())
            .ok_or(DomainError::OperationNotFound)
    }

    pub(super) fn set_active(&self, session: &str, run_id: &str) -> Arc<AtomicBool> {
        let stop = Arc::new(AtomicBool::new(false));
        let mut state = lock(&self.inner);
        state.active.insert(
            session.to_owned(),
            ActiveRun {
                run_id: run_id.to_owned(),
                stop: Arc::clone(&stop),
            },
        );
        stop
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
