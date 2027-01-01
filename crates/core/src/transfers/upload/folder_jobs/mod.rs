//! LUP L1: one job per top folder of a large drop (LUP-B10..B1A).
//!
//! `admit` turns path-only folder grants into job rows, `feeder` reads the
//! next portion of the first feedable job, `settle` ends a file in ONE store
//! transaction, `check` compares each finished target directory with its
//! source once, and `view` builds the wire shapes. Job files reuse the normal
//! upload worker; their operation ids carry `UPLOAD_JOB_OPERATION_PREFIX`.

pub(in crate::transfers) mod admit;
pub(in crate::transfers) mod check;
mod control;
mod counts;
pub(in crate::transfers) mod feeder;
pub mod files;
mod held;
mod notices;
pub(in crate::transfers) mod runs;
pub(in crate::transfers) mod settle;
pub(in crate::transfers) mod target;
pub(in crate::transfers) mod view;

use mypikpak_domain::transfers::{UploadFolderJobRecord, UploadFolderJobState};

/// Who a background count belongs to: a grant while the confirm dialog is
/// open (platform scan), or a job after a restart (core scan).
#[derive(Clone, Debug)]
pub(in crate::transfers) enum FolderScanKey {
    Grant(String),
    Job { id: String, epoch: u64, retry: bool },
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
    /// LUP-B29: own list failures in a row, and [`UploadPace::opened`] at the
    /// last one.
    ///
    /// [`UploadPace::opened`]: crate::transfers::UploadPace::opened
    pub list_failures: (u32, u64),
    /// The portion walk reached the end of the folder. A restart re-walks
    /// once from the cursor to learn this again.
    pub walk_done: bool,
    pub source_finished: bool,
    pub recreating_target: bool,
    /// Target directories already pre-listed before their first file
    /// (LUP-B14).
    pub listings: Vec<std::sync::Arc<feeder::DirectoryListing>>,
    pub open_tasks: usize,
    pub speed_window: (u64, u64),
    pub speed_bps: u64,
    pub speed_seen: u64,
    /// When the last flush saw a file of this job being sent.
    pub sent_at: Option<u64>,
    /// CLI-R16: paused in memory only, by a start without a window.
    pub held: Option<(UploadFolderJobState, Option<String>)>,
}

impl FolderJobRuntime {
    /// Bytes that count as done although this app did not send them now.
    pub fn add_unsent(&mut self, bytes: u64) {
        self.speed_seen += bytes;
        self.speed_window.1 += bytes;
    }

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
            list_failures: (0, 0),
            walk_done: false,
            source_finished: false,
            recreating_target: false,
            listings: Vec::new(),
            open_tasks: 0,
            speed_window: (now, bytes_done),
            speed_bps: 0,
            speed_seen: bytes_done,
            sent_at: None,
            held: None,
        }
    }

    /// LUP-B25: stopped by the daily number. It goes on by itself, so nobody
    /// has to be told that it waits.
    pub(in crate::transfers) fn waits_for_tomorrow(&self) -> bool {
        self.record.state == UploadFolderJobState::Stopped
            && self.record.reason.as_deref() == Some("daily")
    }
}
