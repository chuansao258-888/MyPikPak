use std::{
    collections::HashMap,
    sync::{
        Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed},
    },
};

use mypikpak_domain::{drive::EntryId, trash::TrashEntry};
use tokio::sync::oneshot;

use crate::drive::{Node, Tree, WriteGate, load_tree};

use super::fixtures::load_items;
use super::scenarios::TrashScenario;

pub(super) type RemovedSubtrees = HashMap<(String, EntryId), Vec<Node>>;

pub struct FakeTrash {
    pub(super) scenario: TrashScenario,
    pub(super) items: std::sync::Arc<Mutex<HashMap<String, Vec<TrashEntry>>>>,
    pub(super) tree: std::sync::Arc<Mutex<Tree>>,
    pub(super) removed: Mutex<RemovedSubtrees>,
    pub(super) calls: AtomicUsize,
    pub(super) timeout_once: AtomicBool,
    pub(super) scope_mutated_once: AtomicBool,
    pub(super) parent_missing_once: AtomicBool,
    pub(super) late_gate: Mutex<Option<(oneshot::Sender<()>, oneshot::Receiver<()>)>>,
}

impl Default for FakeTrash {
    fn default() -> Self {
        Self {
            scenario: TrashScenario::Normal,
            items: std::sync::Arc::new(Mutex::new(load_items())),
            tree: std::sync::Arc::new(Mutex::new(load_tree())),
            removed: Mutex::default(),
            calls: AtomicUsize::new(0),
            timeout_once: AtomicBool::new(false),
            scope_mutated_once: AtomicBool::new(false),
            parent_missing_once: AtomicBool::new(false),
            late_gate: Mutex::new(None),
        }
    }
}

impl FakeTrash {
    pub fn new(scenario: TrashScenario) -> Self {
        Self {
            scenario,
            ..Self::default()
        }
    }

    pub fn with_tree(tree: std::sync::Arc<Mutex<Tree>>, scenario: TrashScenario) -> Self {
        Self {
            scenario,
            tree,
            ..Self::default()
        }
    }

    pub fn calls(&self) -> usize {
        self.calls.load(Relaxed)
    }

    pub fn arm_write_gate(&self) -> WriteGate {
        let (entered, observed) = oneshot::channel();
        let (release, resumed) = oneshot::channel();
        *self.late_gate.lock().unwrap() = Some((entered, resumed));
        WriteGate {
            entered: observed,
            release,
        }
    }
}
