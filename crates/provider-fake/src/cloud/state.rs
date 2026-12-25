use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering::Relaxed},
    },
};

use mypikpak_core::cloud::ports::ResourceStatus;
use mypikpak_core::sync;
use mypikpak_domain::cloud::{CloudTaskRecord, TarTaskSnapshot};

use crate::drive::Tree;

use super::scenarios::{ArchiveScenario, CloudScenario};

pub(super) struct CloudState {
    pub(super) created: BTreeMap<String, CloudTaskRecord>,
    pub(super) next: u64,
    pub(super) active_seen: bool,
    pub(super) tar: BTreeMap<String, TarTaskSnapshot>,
    /// Account and id of the upload tasks whose record was deleted.
    pub(super) removed_uploads: BTreeSet<(String, String)>,
}

pub struct FakeCloud {
    pub(super) scenario: CloudScenario,
    pub(super) state: Mutex<CloudState>,
    /// The drive tree the uploads write to; empty without `with_tree`.
    pub(super) tree: Arc<Mutex<Tree>>,
    pub(super) creates: AtomicUsize,
    pub(super) lists: AtomicUsize,
    pub(super) gets: AtomicUsize,
    pub(super) reconciles: AtomicUsize,
    pub(super) removes: AtomicUsize,
    pub(super) list_filters: Mutex<Vec<Option<String>>>,
    /// BUB-2c: every CLD-06 call with the `delete_files` it carried.
    pub(super) remove_records: Mutex<Vec<(String, bool)>>,
    /// BUB-2d: every CLD-07 call with its phases and `delete_files`.
    pub(super) clear_records: Mutex<Vec<(Vec<String>, bool)>>,
    /// CLD-09: the injectable pre-submit verdict (default `Ok`).
    pub(super) resource_status: Mutex<ResourceStatus>,
}

impl Default for FakeCloud {
    fn default() -> Self {
        Self::new(CloudScenario::Normal)
    }
}

impl FakeCloud {
    pub fn new(scenario: CloudScenario) -> Self {
        Self::with_tree(Arc::default(), scenario)
    }

    /// Also knows the server tasks of the uploads into `tree` (LC-35).
    pub fn with_tree(tree: Arc<Mutex<Tree>>, scenario: CloudScenario) -> Self {
        Self {
            scenario,
            tree,
            state: Mutex::new(CloudState {
                created: BTreeMap::new(),
                next: 0,
                active_seen: false,
                tar: BTreeMap::new(),
                removed_uploads: BTreeSet::new(),
            }),
            creates: AtomicUsize::new(0),
            lists: AtomicUsize::new(0),
            gets: AtomicUsize::new(0),
            reconciles: AtomicUsize::new(0),
            removes: AtomicUsize::new(0),
            list_filters: Mutex::new(Vec::new()),
            remove_records: Mutex::new(Vec::new()),
            clear_records: Mutex::new(Vec::new()),
            resource_status: Mutex::new(ResourceStatus::Ok),
        }
    }

    /// CLD-09 test seam: inject the verdict the fake provider reports.
    pub fn set_resource_status(&self, status: ResourceStatus) {
        *sync::lock(&self.resource_status) = status;
    }

    pub fn list_filters(&self) -> Vec<Option<String>> {
        sync::lock(&self.list_filters).clone()
    }

    /// BUB-2c: `(task_id, delete_files)` in call order.
    pub fn remove_records(&self) -> Vec<(String, bool)> {
        sync::lock(&self.remove_records).clone()
    }

    /// BUB-2d: `(phases, delete_files)` in call order.
    pub fn clear_records(&self) -> Vec<(Vec<String>, bool)> {
        sync::lock(&self.clear_records).clone()
    }

    pub fn counters(&self) -> (usize, usize, usize, usize, usize) {
        (
            self.creates.load(Relaxed),
            self.lists.load(Relaxed),
            self.gets.load(Relaxed),
            self.reconciles.load(Relaxed),
            self.removes.load(Relaxed),
        )
    }

    /// Seeds a status record for a restart harness.  The fake runtime keeps
    /// this fixture state in memory; production persistence remains owned by
    /// the desktop ledger.
    pub fn seed_tar_status(&self, snapshot: TarTaskSnapshot) {
        sync::lock(&self.state)
            .tar
            .insert(snapshot.operation_id.0.clone(), snapshot);
    }
}

pub(super) struct ExtractProgress {
    pub(super) total: u32,
    pub(super) polls: u32,
}

#[derive(Default)]
pub(super) struct ArchiveState {
    pub(super) extracts: BTreeMap<String, ExtractProgress>,
}

pub struct FakeArchive {
    pub(super) scenario: ArchiveScenario,
    pub(super) state: Mutex<ArchiveState>,
    pub(super) lists: AtomicUsize,
    pub(super) extracts: AtomicUsize,
    pub(super) statuses: AtomicUsize,
}

impl Default for FakeArchive {
    fn default() -> Self {
        Self::new(ArchiveScenario::ZipPlain)
    }
}

impl FakeArchive {
    pub fn new(scenario: ArchiveScenario) -> Self {
        Self {
            scenario,
            state: Mutex::new(ArchiveState::default()),
            lists: AtomicUsize::new(0),
            extracts: AtomicUsize::new(0),
            statuses: AtomicUsize::new(0),
        }
    }

    pub fn counters(&self) -> (usize, usize, usize) {
        (
            self.lists.load(Relaxed),
            self.extracts.load(Relaxed),
            self.statuses.load(Relaxed),
        )
    }
}
