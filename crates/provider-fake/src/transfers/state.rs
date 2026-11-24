use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed},
};

use mypikpak_core::transfers::ports::Clock;
use mypikpak_domain::transfers::UploadReceipt;

use crate::drive::Tree;

use super::scenarios::{TransferScenario, UploadScenario};

pub(super) type UploadKey = (String, String);

#[derive(Default)]
pub(super) struct FakeUploadState {
    pub(super) receipts: std::collections::HashMap<UploadKey, UploadReceipt>,
    pub(super) offsets: std::collections::HashMap<UploadKey, u64>,
    pub(super) roots: std::collections::HashMap<UploadKey, String>,
}

pub struct FakeUpload {
    pub(super) scenario: UploadScenario,
    pub(super) tree: Arc<Mutex<Tree>>,
    pub(super) state: Mutex<FakeUploadState>,
    pub(super) part_failed: AtomicBool,
    pub(super) checkpoint_rejected: AtomicBool,
    pub(super) probes: AtomicUsize,
    pub(super) parts: AtomicUsize,
    pub(super) submissions: AtomicUsize,
    pub(super) reconciles: AtomicUsize,
}

impl FakeUpload {
    pub fn new(tree: Arc<Mutex<Tree>>, scenario: UploadScenario) -> Self {
        Self {
            scenario,
            tree,
            state: Mutex::default(),
            part_failed: AtomicBool::new(false),
            checkpoint_rejected: AtomicBool::new(false),
            probes: AtomicUsize::new(0),
            parts: AtomicUsize::new(0),
            submissions: AtomicUsize::new(0),
            reconciles: AtomicUsize::new(0),
        }
    }

    pub fn counts(&self) -> (usize, usize, usize, usize) {
        (
            self.probes.load(Relaxed),
            self.parts.load(Relaxed),
            self.submissions.load(Relaxed),
            self.reconciles.load(Relaxed),
        )
    }
}

pub struct FakeTransfer {
    pub(super) scenario: TransferScenario,
    pub(super) clock: Arc<dyn Clock>,
    pub(super) expired: AtomicBool,
    pub(super) rate_limited: AtomicBool,
    pub(super) midstream_failed: Arc<AtomicBool>,
    pub(super) segment_failed: AtomicBool,
    pub(super) resolve_calls: AtomicUsize,
    pub(super) open_calls: AtomicUsize,
    pub(super) folder_calls: AtomicUsize,
}

impl FakeTransfer {
    pub fn new(scenario: TransferScenario, clock: Arc<dyn Clock>) -> Self {
        Self {
            scenario,
            clock,
            expired: AtomicBool::new(false),
            rate_limited: AtomicBool::new(false),
            midstream_failed: Arc::new(AtomicBool::new(false)),
            segment_failed: AtomicBool::new(false),
            resolve_calls: AtomicUsize::new(0),
            open_calls: AtomicUsize::new(0),
            folder_calls: AtomicUsize::new(0),
        }
    }

    pub fn calls(&self) -> usize {
        self.resolve_calls() + self.open_calls() + self.folder_calls()
    }

    pub fn resolve_calls(&self) -> usize {
        self.resolve_calls.load(Relaxed)
    }

    pub fn open_calls(&self) -> usize {
        self.open_calls.load(Relaxed)
    }

    pub fn folder_calls(&self) -> usize {
        self.folder_calls.load(Relaxed)
    }
}
