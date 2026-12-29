use super::*;
use mypikpak_domain::{
    drive::{DriveEntry, EntryCategory, EntryId, EntryKind},
    error::DomainError,
};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::{collections::HashMap, sync::Arc};

fn entry(id: &str, name: &str, category: EntryCategory) -> DriveEntry {
    DriveEntry {
        width: None,
        height: None,
        id: EntryId(id.into()),
        name: name.into(),
        kind: EntryKind::File,
        category,
        size_bytes: Some(9),
        content_hash: None,
        modified_at: None,
        created_at: None,
        starred: false,
    }
}

struct LocalStore {
    reads: AtomicUsize,
    videos: Vec<DriveEntry>,
}
impl WorkStore for LocalStore {
    fn read_works(&self, _: &str, ids: &[String], _: bool) -> Result<Vec<WorkRead>, DomainError> {
        self.reads.fetch_add(1, Ordering::SeqCst);
        Ok(ids
            .iter()
            .map(|id| WorkRead {
                folder_id: id.clone(),
                folder_name: "Film".into(),
                coverage: WorkCoverage::Complete,
                children: self.videos.clone(),
                manual_cover: None,
                manual_cover_outside_sample: None,
                also_in: Vec::new(),
                truncated: false,
            })
            .collect())
    }
    fn set_manual_cover(&self, _: &str, _: &str, _: Option<&str>) -> Result<(), DomainError> {
        Ok(())
    }
}
struct FixedHistory(HashMap<EntryId, (u64, u64, i64)>);
impl WorkProgressSource for FixedHistory {
    fn progress(&self, _: &str, ids: &[EntryId]) -> HashMap<EntryId, (u64, u64, i64)> {
        ids.iter()
            .filter_map(|id| self.0.get(id).map(|value| (id.clone(), *value)))
            .collect()
    }
}

fn videos() -> Vec<DriveEntry> {
    vec![
        entry("v1", "Film episode 1.mkv", EntryCategory::Video),
        entry("v2", "Film episode 2.mkv", EntryCategory::Video),
        entry("v3", "Film episode 3.mkv", EntryCategory::Video),
    ]
}

#[test]
fn lc100_play_starts_with_the_first_part() {
    let children = vec![
        entry("v2", "[x]abc-476-2.mp4", EntryCategory::Video),
        entry("v3", "[x]abc-476-3.mp4", EntryCategory::Video),
        entry("v4", "[x]abc-476-4.mp4", EntryCategory::Video),
        entry("v1", "[x]abc-476.mp4", EntryCategory::Video),
    ];
    let store = Arc::new(LocalStore {
        reads: AtomicUsize::new(0),
        videos: children,
    });
    let progress = FixedHistory(HashMap::from([
        (EntryId("v1".into()), (10_000, 60_000, 10)),
        (EntryId("v2".into()), (10_000, 60_000, 10)),
        (EntryId("v3".into()), (10_000, 60_000, 10)),
        (EntryId("v4".into()), (10_000, 60_000, 10)),
    ]));
    let svc = WorkService::new(store, Arc::new(progress));
    let summary = svc.summaries("a", &["f".into()]).unwrap().remove(0);
    let detail = svc.detail("a", "f").unwrap();
    let first_row = detail.videos.first().map(|video| video.entry.id.0.as_str());
    assert_eq!(summary.first_video_id.as_deref(), Some("v1"));
    assert_eq!(summary.first_video_id.as_deref(), first_row);
    assert_eq!(
        summary
            .resume
            .as_ref()
            .map(|resume| resume.entry_id.as_str()),
        Some("v1")
    );
}

#[test]
fn col_3b_summaries_single_read_tx_per_chunk() {
    let store = Arc::new(LocalStore {
        reads: AtomicUsize::new(0),
        videos: videos(),
    });
    let svc = WorkService::new(store.clone(), Arc::new(EmptyWorkProgressSource));
    svc.summaries("a", &["f1".into(), "f2".into()]).unwrap();
    assert_eq!(store.reads.load(Ordering::SeqCst), 1);
}

#[test]
fn col_3c_resume_uses_latest_history() {
    let store = Arc::new(LocalStore {
        reads: AtomicUsize::new(0),
        videos: videos(),
    });
    // v1 is further along but older; v2 is younger and must win.
    let progress = FixedHistory(HashMap::from([
        (EntryId("v1".into()), (900_000, 1_000_000, 100)),
        (EntryId("v2".into()), (120_000, 1_000_000, 300)),
        (EntryId("v3".into()), (50_000, 1_000_000, 300)),
        (EntryId("outside-work".into()), (50_000, 1_000_000, 900)),
    ]));
    let svc = WorkService::new(store, Arc::new(progress));
    let summary = svc.summaries("a", &["f".into()]).unwrap().remove(0);
    assert_eq!(
        summary
            .resume
            .as_ref()
            .map(|resume| resume.entry_id.as_str()),
        Some("v2")
    );
    assert_eq!(
        summary.resume.as_ref().map(|resume| resume.position_ms),
        Some(120_000)
    );
}

#[test]
fn work_summary_resume_carries_updated_at() {
    let store = Arc::new(LocalStore {
        reads: AtomicUsize::new(0),
        videos: videos(),
    });
    let progress = FixedHistory(HashMap::from([
        (EntryId("v1".into()), (900_000, 1_000_000, 100)),
        (EntryId("v2".into()), (120_000, 1_000_000, 300)),
    ]));
    let svc = WorkService::new(store, Arc::new(progress));
    let summary = svc.summaries("a", &["f".into()]).unwrap().remove(0);
    assert_eq!(
        summary.resume.as_ref().map(|resume| resume.updated_at_ms),
        Some(300)
    );
}

#[test]
fn ui83_the_other_files_leave_out_nfo_files() {
    let mut children = videos();
    children.push(entry("n1", "movie.nfo", EntryCategory::Doc));
    children.push(entry("n2", "FILM.NFO", EntryCategory::Other));
    children.push(entry("t", "read me.txt", EntryCategory::Doc));
    let store = Arc::new(LocalStore {
        reads: AtomicUsize::new(0),
        videos: children,
    });
    let svc = WorkService::new(store, Arc::new(EmptyWorkProgressSource));
    let detail = svc.detail("a", "f").unwrap();
    let names: Vec<_> = detail.others.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(names, ["read me.txt"]);
}
