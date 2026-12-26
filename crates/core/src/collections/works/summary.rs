use super::{Cover, CoverSource, SUMMARY_CHILD_LIMIT, choose_cover, pair_subtitles};
use mypikpak_domain::{
    drive::{DriveEntry, EntryCategory, EntryId, EntryKind},
    drive_sort::natural_case_insensitive_cmp,
    error::DomainError,
    playback::HistoryStatus,
};
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WorkCoverage {
    Complete,
    Partial,
    None,
}
#[derive(Clone, Debug)]
pub struct WorkRead {
    pub folder_id: String,
    pub folder_name: String,
    pub coverage: WorkCoverage,
    pub children: Vec<DriveEntry>,
    pub manual_cover: Option<String>,
    pub manual_cover_outside_sample: Option<DriveEntry>,
    pub also_in: Vec<String>,
    pub truncated: bool,
}
pub trait WorkStore: Send + Sync {
    fn read_works(
        &self,
        account: &str,
        folder_ids: &[String],
        detail: bool,
    ) -> Result<Vec<WorkRead>, DomainError>;
    fn set_manual_cover(
        &self,
        account: &str,
        folder_id: &str,
        image_id: Option<&str>,
    ) -> Result<(), DomainError>;
}
pub trait WorkProgressSource: Send + Sync {
    /// `(position_ms, duration_ms, updated_at_ms)` per requested entry.
    fn progress(&self, account: &str, entry_ids: &[EntryId]) -> HashMap<EntryId, (u64, u64, i64)>;
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkProgress {
    pub entry_id: String,
    pub position_ms: u64,
    pub duration_ms: u64,
    pub updated_at_ms: i64,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WorkHistory {
    pub position_ms: u64,
    pub duration_ms: u64,
    pub status: HistoryStatus,
}
#[derive(Clone, Debug)]
pub struct WorkSummary {
    pub folder_id: String,
    pub coverage: WorkCoverage,
    pub is_work: bool,
    pub video_count: usize,
    pub image_count: usize,
    pub subtitle_count: usize,
    pub counts_truncated: bool,
    pub cover: Option<Cover>,
    pub first_video_id: Option<String>,
    pub resume: Option<WorkProgress>,
}
#[derive(Clone, Debug)]
pub struct WorkVideo {
    pub entry: DriveEntry,
    pub subtitle_entry_ids: Vec<String>,
    pub history: Option<WorkHistory>,
}
#[derive(Clone, Debug)]
pub struct WorkDetail {
    pub folder_id: String,
    pub coverage: WorkCoverage,
    pub cover: Option<Cover>,
    pub total_size_bytes: u64,
    pub videos: Vec<WorkVideo>,
    pub stills: Vec<DriveEntry>,
    pub subfolders: Vec<DriveEntry>,
    pub others: Vec<DriveEntry>,
    pub also_in: Vec<String>,
}

fn resumable(position_ms: u64, duration_ms: u64) -> bool {
    duration_ms > 0
        && position_ms > 0
        && position_ms.saturating_mul(100) < duration_ms.saturating_mul(99)
}

fn sort_natural(entries: &mut [DriveEntry]) {
    entries.sort_by(|a, b| {
        natural_case_insensitive_cmp(&a.name, &b.name).then_with(|| a.id.0.cmp(&b.id.0))
    });
}

fn sort_videos(videos: &mut [WorkVideo]) {
    videos.sort_by(|a, b| {
        natural_case_insensitive_cmp(&a.entry.name, &b.entry.name)
            .then_with(|| a.entry.id.0.cmp(&b.entry.id.0))
    });
}

pub(super) fn make_summary(
    read: WorkRead,
    progress: &HashMap<EntryId, (u64, u64, i64)>,
) -> WorkSummary {
    let truncated = read.truncated;
    let mut files = read
        .children
        .into_iter()
        .filter(|entry| entry.kind != EntryKind::Folder)
        .collect::<Vec<_>>();
    if files.len() > SUMMARY_CHILD_LIMIT {
        files.truncate(SUMMARY_CHILD_LIMIT);
    }
    let mut videos = files
        .iter()
        .filter(|entry| entry.category == EntryCategory::Video)
        .collect::<Vec<_>>();
    videos.sort_by(|a, b| {
        natural_case_insensitive_cmp(&a.name, &b.name).then_with(|| a.id.0.cmp(&b.id.0))
    });
    let images = files
        .iter()
        .filter(|entry| entry.category == EntryCategory::Image)
        .count();
    let paired = pair_subtitles(&files);
    // Latest resumable progress by server updated time; ties keep the first
    // item in natural order.
    let mut resume: Option<(WorkProgress, i64)> = None;
    for video in &videos {
        let Some(&(position, duration, updated_at)) = progress.get(&video.id) else {
            continue;
        };
        if !resumable(position, duration) {
            continue;
        }
        if resume.as_ref().is_some_and(|(_, best)| *best >= updated_at) {
            continue;
        }
        resume = Some((
            WorkProgress {
                entry_id: video.id.0.clone(),
                position_ms: position,
                duration_ms: duration,
                updated_at_ms: updated_at,
            },
            updated_at,
        ));
    }
    let cover_candidates = read
        .manual_cover_outside_sample
        .as_ref()
        .map(std::slice::from_ref)
        .unwrap_or(&files);
    let cover = choose_cover(
        &read.folder_name,
        cover_candidates,
        read.manual_cover.as_deref(),
    );
    WorkSummary {
        folder_id: read.folder_id,
        coverage: read.coverage,
        is_work: !videos.is_empty(),
        video_count: videos.len(),
        image_count: images,
        subtitle_count: paired
            .values()
            .flatten()
            .collect::<std::collections::HashSet<_>>()
            .len(),
        counts_truncated: truncated,
        cover: (cover.source != CoverSource::None).then_some(cover),
        first_video_id: videos.first().map(|entry| entry.id.0.clone()),
        resume: resume.map(|(progress, _)| progress),
    }
}

pub(super) fn make_detail(
    read: WorkRead,
    progress: &HashMap<EntryId, (u64, u64, i64)>,
) -> WorkDetail {
    let cover = choose_cover(
        &read.folder_name,
        &read.children,
        read.manual_cover.as_deref(),
    );
    let paired = pair_subtitles(&read.children);
    let mut videos = Vec::new();
    let mut stills = Vec::new();
    let mut subfolders = Vec::new();
    let mut others = Vec::new();
    let mut total_size_bytes = 0u64;
    for entry in read.children {
        if entry.kind != EntryKind::Folder {
            total_size_bytes = total_size_bytes.saturating_add(entry.size_bytes.unwrap_or(0));
        }
        match (entry.kind, entry.category) {
            (EntryKind::Folder, _) => subfolders.push(entry),
            (_, EntryCategory::Video) => videos.push(WorkVideo {
                subtitle_entry_ids: paired.get(&entry.id.0).cloned().unwrap_or_default(),
                history: progress
                    .get(&entry.id)
                    .map(|&(position, duration, _)| WorkHistory {
                        position_ms: position,
                        duration_ms: duration,
                        status: if resumable(position, duration) {
                            HistoryStatus::Resumable
                        } else {
                            HistoryStatus::Unavailable
                        },
                    }),
                entry,
            }),
            (_, EntryCategory::Image) if cover.entry_id.as_deref() != Some(entry.id.0.as_str()) => {
                stills.push(entry)
            }
            (_, EntryCategory::Image) => {}
            // UI-83: the page shows what an NFO file says, not the file.
            _ if entry.name.to_ascii_lowercase().ends_with(".nfo") => {}
            _ => others.push(entry),
        }
    }
    sort_videos(&mut videos);
    sort_natural(&mut stills);
    sort_natural(&mut subfolders);
    sort_natural(&mut others);
    WorkDetail {
        folder_id: read.folder_id,
        coverage: read.coverage,
        cover: (cover.source != CoverSource::None).then_some(cover),
        total_size_bytes,
        videos,
        stills,
        subfolders,
        others,
        also_in: read.also_in,
    }
}
