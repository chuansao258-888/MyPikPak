//! LUP L1: one job per top folder of a large drop (LUP-B10..B1A).
//!
//! `admit` turns path-only folder grants into job rows, `feeder` reads the
//! next portion of the first feedable job, `settle` ends a file in ONE store
//! transaction, `check` compares each finished target directory with its
//! source once, and `view` builds the wire shapes. Job files reuse the normal
//! upload worker; their operation ids carry `UPLOAD_JOB_OPERATION_PREFIX`.

pub(in crate::transfers) mod admit;
pub(in crate::transfers) mod check;
pub(in crate::transfers) mod feeder;
pub(in crate::transfers) mod settle;
pub(in crate::transfers) mod view;

use std::collections::{HashMap, HashSet};

use mypikpak_domain::transfers::UploadFolderJobRecord;

/// Who a background count belongs to: a grant while the confirm dialog is
/// open (platform scan), or a job after a restart (core scan).
#[derive(Clone, Debug)]
pub(in crate::transfers) enum FolderScanKey {
    Grant(String),
    Job(String),
}

/// Engine-side state of one job. The durable truth is the job row plus the
/// task rows; everything here is either a cache of a row count or walk
/// bookkeeping that a restart rebuilds by walking again.
pub(in crate::transfers) struct FolderJobRuntime {
    pub record: UploadFolderJobRecord,
    /// Cache of `count_upload_folder_failures`; the rows stay the authority
    /// (LUP-B15).
    pub files_failed: u64,
    pub failure_streak: u32,
    /// The portion walk reached the end of the folder. A restart re-walks
    /// once from the cursor to learn this again.
    pub walk_done: bool,
    /// Target directories already pre-listed before their first file
    /// (LUP-B14).
    pub listed_dirs: HashSet<String>,
    /// Directories seen in portions; the end check covers these plus the
    /// source walk's own directory list.
    pub known_dirs: HashSet<String>,
    /// Directories whose end comparison passed (LUP-B18).
    pub checked_dirs: HashSet<String>,
    /// The end check walked the source directory list at least once.
    pub dirs_walked: bool,
    /// Directories that got their one re-send and await the second compare.
    pub resent_dirs: HashSet<String>,
    /// LUP-B17: last completion-observer notify per target directory.
    pub last_list_notify_ms: HashMap<String, u64>,
    pub open_tasks: usize,
    pub speed_window: (u64, u64),
    pub speed_bps: u64,
}

impl FolderJobRuntime {
    pub(in crate::transfers) fn new(
        record: UploadFolderJobRecord,
        files_failed: u64,
        now: u64,
    ) -> Self {
        let bytes_done = record.bytes_done;
        Self {
            record,
            files_failed,
            failure_streak: 0,
            walk_done: false,
            listed_dirs: HashSet::new(),
            known_dirs: HashSet::new(),
            checked_dirs: HashSet::new(),
            dirs_walked: false,
            resent_dirs: HashSet::new(),
            last_list_notify_ms: HashMap::new(),
            open_tasks: 0,
            speed_window: (now, bytes_done),
            speed_bps: 0,
        }
    }
}
