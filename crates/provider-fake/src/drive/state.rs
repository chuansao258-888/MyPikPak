use std::sync::{
    Mutex,
    atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed},
};

use mypikpak_domain::error::DomainError;
use tokio::sync::oneshot;

use super::fixtures::{Tree, load_tree};
use super::scenarios::{DriveScenario, TimeoutOnce, WriteGate};

pub struct FakeDrive {
    pub(super) scenario: DriveScenario,
    pub(super) failed: AtomicBool,
    pub(super) calls: AtomicUsize,
    pub(super) tree: std::sync::Arc<Mutex<Tree>>,
    pub(super) seq: AtomicUsize,
    pub(super) write_gate: Mutex<Option<(oneshot::Sender<()>, oneshot::Receiver<()>)>>,
    pub(super) name_conflict_once: AtomicBool,
    pub(super) timeout_once: AtomicBool,
    pub(super) vanished_once: AtomicBool,
}

impl Default for FakeDrive {
    fn default() -> Self {
        Self {
            scenario: DriveScenario::Normal,
            failed: AtomicBool::new(false),
            calls: AtomicUsize::new(0),
            tree: std::sync::Arc::new(Mutex::new(load_tree())),
            seq: AtomicUsize::new(0),
            write_gate: Mutex::new(None),
            name_conflict_once: AtomicBool::new(false),
            timeout_once: AtomicBool::new(false),
            vanished_once: AtomicBool::new(false),
        }
    }
}

impl FakeDrive {
    fn tree_for(scenario: DriveScenario) -> Tree {
        let mut tree = load_tree();
        if scenario == DriveScenario::DuplicateGroups {
            use mypikpak_domain::drive::{DriveEntry, EntryCategory, EntryId, EntryKind};
            let nodes = tree.entry("synthetic-a".into()).or_default();
            for (id, name) in [
                ("duplicate-a", "重复视频 A.mp4"),
                ("duplicate-b", "重复视频 B.mp4"),
            ] {
                nodes.insert(
                    id.into(),
                    super::fixtures::Node {
                        entry: DriveEntry {
                            width: None,
                            height: None,
                            id: EntryId(id.into()),
                            name: name.into(),
                            kind: EntryKind::File,
                            category: EntryCategory::Video,
                            size_bytes: Some(8_388_608),
                            content_hash: Some("preview-gcid-duplicate".into()),
                            modified_at: Some("2026-12-01T00:00:00Z".into()),
                            created_at: Some("2026-11-30T00:00:00Z".into()),
                            starred: false,
                        },
                        parent: None,
                    },
                );
            }
        }
        tree
    }

    pub fn new(scenario: DriveScenario) -> Self {
        Self {
            scenario,
            tree: std::sync::Arc::new(Mutex::new(Self::tree_for(scenario))),
            ..Self::default()
        }
    }

    pub fn new_shared_tree() -> std::sync::Arc<Mutex<Tree>> {
        std::sync::Arc::new(Mutex::new(load_tree()))
    }

    pub fn new_shared_tree_for(scenario: DriveScenario) -> std::sync::Arc<Mutex<Tree>> {
        std::sync::Arc::new(Mutex::new(Self::tree_for(scenario)))
    }

    pub fn with_tree(tree: std::sync::Arc<Mutex<Tree>>, scenario: DriveScenario) -> Self {
        Self {
            scenario,
            tree,
            ..Self::default()
        }
    }

    pub fn tree(&self) -> &std::sync::Arc<Mutex<Tree>> {
        &self.tree
    }

    pub fn calls(&self) -> usize {
        self.calls.load(Relaxed)
    }

    pub fn arm_write_gate(&self) -> WriteGate {
        let (entered, observed) = oneshot::channel();
        let (release, resumed) = oneshot::channel();
        *self.write_gate.lock().unwrap() = Some((entered, resumed));
        WriteGate {
            entered: observed,
            release,
        }
    }

    pub(super) fn fail_once(&self, scenario: DriveScenario) -> Result<(), DomainError> {
        if self.scenario == scenario && !self.failed.swap(true, Relaxed) {
            return Err(DomainError::NetworkFailed);
        }
        Ok(())
    }

    pub(super) async fn write_prologue(&self) -> Result<TimeoutOnce, DomainError> {
        let gate = if self.scenario == DriveScenario::WriteLateResponse {
            self.write_gate.lock().unwrap().take()
        } else {
            None
        };
        if let Some((entered, resumed)) = gate {
            let _ = entered.send(());
            let _ = resumed.await;
        }
        let timeout = match self.scenario {
            DriveScenario::WriteTimeoutUnknown if !self.timeout_once.swap(true, Relaxed) => {
                TimeoutOnce::Applied
            }
            DriveScenario::WriteTimeoutLost if !self.timeout_once.swap(true, Relaxed) => {
                TimeoutOnce::Lost
            }
            _ => TimeoutOnce::Inactive,
        };
        if timeout == TimeoutOnce::Lost {
            return Err(DomainError::MutationUnknown);
        }
        Ok(timeout)
    }
}
