use serde::{Deserialize, Serialize};
use specta::Type;
use specta_typescript::Number;

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LibraryOrganizePlanInput {
    pub expected_session_id: String,
    pub folder_ids: Vec<String>,
    pub destination_id: String,
    pub all_together: bool,
}

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LibraryOrganizePlanPageInput {
    pub expected_session_id: String,
    pub plan_id: String,
    pub cursor: Option<String>,
    pub limit: u32,
}

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LibraryOrganizeStartInput {
    pub expected_session_id: String,
    pub plan_id: String,
    pub selected_row_ids: Option<Vec<String>>,
}

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LibraryOrganizeStopInput {
    pub expected_session_id: String,
    pub run_id: Option<String>,
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct LibraryOrganizeEntryDto {
    pub entry_id: String,
    pub parent_id: String,
    pub name: String,
    pub kind: String,
    #[specta(type = Option<Number>)]
    pub size_bytes: Option<u64>,
}

impl From<mypikpak_domain::library::OrganizeEntry> for LibraryOrganizeEntryDto {
    fn from(entry: mypikpak_domain::library::OrganizeEntry) -> Self {
        let kind = match entry.kind {
            mypikpak_domain::library::OrganizeEntryKind::Unit => "unit",
            mypikpak_domain::library::OrganizeEntryKind::Video => "video",
            mypikpak_domain::library::OrganizeEntryKind::Picture => "picture",
            mypikpak_domain::library::OrganizeEntryKind::Subtitle => "subtitle",
        };
        Self {
            entry_id: entry.entry_id,
            parent_id: entry.parent_id,
            name: entry.name,
            kind: kind.into(),
            size_bytes: entry.size_bytes,
        }
    }
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct LibraryOrganizeKeyDto {
    pub family: String,
    pub number: String,
}

impl From<mypikpak_domain::library::FamilyNumber> for LibraryOrganizeKeyDto {
    fn from(key: mypikpak_domain::library::FamilyNumber) -> Self {
        Self {
            family: key.family,
            number: key.number,
        }
    }
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct LibraryOrganizeMismatchDto {
    pub unit_name: String,
    pub loose_name: String,
    pub better: Option<LibraryOrganizeKeyDto>,
}

fn organize_decision_str(value: mypikpak_domain::library::OrganizeDecision) -> &'static str {
    match value {
        mypikpak_domain::library::OrganizeDecision::Pair => "pair",
        mypikpak_domain::library::OrganizeDecision::OwnFolder => "own_folder",
        mypikpak_domain::library::OrganizeDecision::MoveOnly => "move_only",
        mypikpak_domain::library::OrganizeDecision::LeftOut => "left_out",
    }
}

// reuse-ignore: wire string projection of OrganizeReason for the IPC DTO
fn organize_reason_str(value: mypikpak_domain::library::OrganizeReason) -> &'static str {
    match value {
        mypikpak_domain::library::OrganizeReason::SeveralUnits => "several_units",
        mypikpak_domain::library::OrganizeReason::LooseWithoutVideo => "loose_without_video",
        mypikpak_domain::library::OrganizeReason::SeveralVideosNotParts => {
            "several_videos_not_parts"
        }
        mypikpak_domain::library::OrganizeReason::NotAllTogether => "not_all_together",
        mypikpak_domain::library::OrganizeReason::IncompleteIndex => "incomplete_index",
        mypikpak_domain::library::OrganizeReason::DepthEnded => "depth_ended",
        mypikpak_domain::library::OrganizeReason::NameTaken => "name_taken",
        mypikpak_domain::library::OrganizeReason::SameNumberDifferentName => {
            "same_number_different_name"
        }
        mypikpak_domain::library::OrganizeReason::Changed => "changed",
        mypikpak_domain::library::OrganizeReason::UnfinishedWrite => "unfinished_write",
        mypikpak_domain::library::OrganizeReason::NotIndexed => "not_indexed",
        mypikpak_domain::library::OrganizeReason::Failed => "failed",
        mypikpak_domain::library::OrganizeReason::Left => "left",
    }
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct LibraryOrganizeRowDto {
    pub row_id: String,
    pub key: LibraryOrganizeKeyDto,
    pub decision: String,
    pub reason: Option<String>,
    pub ticked: bool,
    pub shape: Option<String>,
    pub unit_id: Option<String>,
    pub target_folder_name: Option<String>,
    pub entries: Vec<LibraryOrganizeEntryDto>,
    pub mismatch: Option<LibraryOrganizeMismatchDto>,
}

impl From<mypikpak_domain::library::OrganizeRow> for LibraryOrganizeRowDto {
    // reuse-ignore: IPC DTO projection of OrganizeRow
    fn from(row: mypikpak_domain::library::OrganizeRow) -> Self {
        let row_id = row.row_id();
        Self {
            row_id,
            key: row.key.into(),
            decision: organize_decision_str(row.decision).into(),
            reason: row.reason.map(|reason| organize_reason_str(reason).into()),
            ticked: row.ticked,
            shape: row.shape.map(|shape| organize_decision_str(shape).into()),
            unit_id: row.unit_id,
            target_folder_name: row.target_folder_name,
            entries: row.entries.into_iter().map(Into::into).collect(),
            mismatch: row.mismatch.map(|mismatch| LibraryOrganizeMismatchDto {
                unit_name: mismatch.unit_name,
                loose_name: mismatch.loose_name,
                better: mismatch.better.map(Into::into),
            }),
        }
    }
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct LibraryOrganizeNoticeDto {
    pub folder_id: String,
    pub name: String,
    pub reason: String,
}

impl From<mypikpak_domain::library::OrganizePlanNotice> for LibraryOrganizeNoticeDto {
    // reuse-ignore: IPC DTO projection of OrganizePlanNotice
    fn from(notice: mypikpak_domain::library::OrganizePlanNotice) -> Self {
        let reason = match notice.reason {
            mypikpak_domain::library::OrganizeNoticeReason::IncompleteIndex => "incomplete_index",
            mypikpak_domain::library::OrganizeNoticeReason::DepthEnded => "depth_ended",
            mypikpak_domain::library::OrganizeNoticeReason::NotIndexed => "not_indexed",
        };
        Self {
            folder_id: notice.folder_id,
            name: notice.name,
            reason: reason.into(),
        }
    }
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct LibraryOrganizeMetadataNoteDto {
    pub folder_id: String,
    pub name: String,
}

impl From<mypikpak_domain::library::OrganizeMetadataNote> for LibraryOrganizeMetadataNoteDto {
    fn from(note: mypikpak_domain::library::OrganizeMetadataNote) -> Self {
        Self {
            folder_id: note.folder_id,
            name: note.name,
        }
    }
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct LibraryOrganizePlanDto {
    pub plan_id: String,
    pub destination_id: String,
    pub all_together: bool,
    pub total: u32,
    pub ready: u32,
    pub left_out: u32,
    pub rows: Vec<LibraryOrganizeRowDto>,
    pub next_cursor: Option<String>,
    pub notices: Vec<LibraryOrganizeNoticeDto>,
    pub metadata_kept: Vec<LibraryOrganizeMetadataNoteDto>,
}

impl From<mypikpak_core::library::organize::OrganizePlanStart> for LibraryOrganizePlanDto {
    // reuse-ignore: IPC DTO projection of OrganizePlanStart
    fn from(start: mypikpak_core::library::organize::OrganizePlanStart) -> Self {
        let mypikpak_core::library::organize::OrganizePlanStart {
            plan_id,
            destination_id,
            all_together,
            total,
            ready,
            left_out,
            page,
            notices,
            metadata_kept,
        } = start;
        let mypikpak_domain::library::OrganizePlanPage { rows, next_cursor } = page;
        Self {
            plan_id,
            destination_id,
            all_together,
            total,
            ready,
            left_out,
            rows: rows.into_iter().map(Into::into).collect(),
            next_cursor,
            notices: notices.into_iter().map(Into::into).collect(),
            metadata_kept: metadata_kept.into_iter().map(Into::into).collect(),
        }
    }
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct LibraryOrganizePlanPageDto {
    pub rows: Vec<LibraryOrganizeRowDto>,
    pub next_cursor: Option<String>,
}

impl From<mypikpak_domain::library::OrganizePlanPage> for LibraryOrganizePlanPageDto {
    fn from(page: mypikpak_domain::library::OrganizePlanPage) -> Self {
        Self {
            rows: page.rows.into_iter().map(Into::into).collect(),
            next_cursor: page.next_cursor,
        }
    }
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct LibraryOrganizeStartDto {
    pub run_id: String,
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct LibraryOrganizeRunDto {
    pub run_id: String,
    pub plan_id: String,
    pub status: String,
    pub destination_id: String,
    pub all_together: bool,
    #[specta(type = Number)]
    pub created_at: i64,
    #[specta(type = Number)]
    pub started_at: i64,
    #[specta(type = Number)]
    pub updated_at: i64,
    #[specta(type = Option<Number>)]
    pub finished_at: Option<i64>,
    pub error_code: Option<String>,
    #[specta(type = Option<Number>)]
    pub resume_at: Option<i64>,
}

impl From<mypikpak_domain::library::OrganizeRun> for LibraryOrganizeRunDto {
    // reuse-ignore: IPC DTO projection of OrganizeRun
    fn from(run: mypikpak_domain::library::OrganizeRun) -> Self {
        Self {
            run_id: run.run_id,
            plan_id: run.plan_id,
            status: run.status.as_str().into(),
            destination_id: run.destination_id,
            all_together: run.all_together,
            created_at: run.created_at,
            started_at: run.started_at,
            updated_at: run.updated_at,
            finished_at: run.finished_at,
            error_code: run.error_code,
            resume_at: run.resume_at,
        }
    }
}

#[derive(Default, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct LibraryOrganizeCountsDto {
    pub total: u32,
    pub done: u32,
    pub moved: u32,
    pub skipped: u32,
    pub failed: u32,
}

impl From<mypikpak_domain::library::OrganizeRunCounts> for LibraryOrganizeCountsDto {
    fn from(counts: mypikpak_domain::library::OrganizeRunCounts) -> Self {
        Self {
            total: counts.total,
            done: counts.done,
            moved: counts.moved,
            skipped: counts.skipped,
            failed: counts.failed,
        }
    }
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct LibraryOrganizeIssueDto {
    pub group_key: String,
    pub name: String,
    pub outcome: String,
    pub reason: String,
}

impl From<mypikpak_domain::library::OrganizeIssue> for LibraryOrganizeIssueDto {
    fn from(issue: mypikpak_domain::library::OrganizeIssue) -> Self {
        Self {
            group_key: issue.group_key,
            name: issue.name,
            outcome: issue.outcome.as_str().into(),
            reason: issue.reason,
        }
    }
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct LibraryOrganizeStatusDto {
    #[specta(type = Number)]
    pub seq: u64,
    pub run: Option<LibraryOrganizeRunDto>,
    pub counts: LibraryOrganizeCountsDto,
    pub current_name: Option<String>,
    pub can_undo: bool,
    pub issues: Vec<LibraryOrganizeIssueDto>,
    pub issues_total: u32,
    pub undo: LibraryOrganizeUndoDto,
}

impl From<mypikpak_domain::library::OrganizeStatusView> for LibraryOrganizeStatusDto {
    // reuse-ignore: IPC DTO projection of OrganizeStatusView
    fn from(view: mypikpak_domain::library::OrganizeStatusView) -> Self {
        Self {
            seq: view.seq,
            run: Some(view.run.into()),
            counts: view.counts.into(),
            current_name: view.current_name,
            can_undo: view.can_undo,
            issues: view.issues.into_iter().map(Into::into).collect(),
            issues_total: view.issues_total,
            undo: view.undo.into(),
        }
    }
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct LibraryOrganizeUndoLeftDto {
    pub entry_id: String,
    pub name: String,
    pub reason: String,
}

#[derive(Default, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct LibraryOrganizeUndoDto {
    pub restored: u32,
    pub trashed_folders: u32,
    pub left: Vec<LibraryOrganizeUndoLeftDto>,
    pub left_total: u32,
}

impl From<mypikpak_domain::library::OrganizeUndoResult> for LibraryOrganizeUndoDto {
    // reuse-ignore: IPC DTO projection of OrganizeUndoResult
    fn from(result: mypikpak_domain::library::OrganizeUndoResult) -> Self {
        Self {
            restored: result.restored,
            trashed_folders: result.trashed_folders,
            left: result
                .left
                .into_iter()
                .map(|item| LibraryOrganizeUndoLeftDto {
                    entry_id: item.entry_id,
                    name: item.name,
                    reason: item.reason.as_str().into(),
                })
                .collect(),
            left_total: result.left_total,
        }
    }
}

#[derive(Clone, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct LibraryOrganizeProgressDto {
    pub session_id: String,
    pub run_id: String,
    #[specta(type = Number)]
    pub seq: u64,
    pub status: String,
    pub total: u32,
    pub done: u32,
    pub moved: u32,
    pub skipped: u32,
    pub failed: u32,
    pub error_code: Option<String>,
}

impl From<mypikpak_domain::library::OrganizeProgressEvent> for LibraryOrganizeProgressDto {
    // reuse-ignore: IPC DTO projection of OrganizeProgressEvent
    fn from(event: mypikpak_domain::library::OrganizeProgressEvent) -> Self {
        Self {
            session_id: event.session_id,
            run_id: event.run_id,
            seq: event.seq,
            status: event.status.as_str().into(),
            total: event.total,
            done: event.done,
            moved: event.moved,
            skipped: event.skipped,
            failed: event.failed,
            error_code: event.error_code,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mypikpak_domain::library::{
        OrganizeIssue, OrganizeIssueOutcome, OrganizeRun, OrganizeRunCounts, OrganizeRunStatus,
        OrganizeStatusView, OrganizeUndoLeft, OrganizeUndoLeftReason, OrganizeUndoResult,
    };

    #[test]
    fn lib_b53_status_dto_760_groups_300_issues_is_under_100kb_without_entries() {
        let cap = mypikpak_core::library::organize::LIBRARY_ORGANIZE_STATUS_ITEMS_MAX;
        let view = OrganizeStatusView {
            seq: 7,
            run: OrganizeRun {
                run_id: "r1".to_owned(),
                plan_id: "p1".to_owned(),
                status: OrganizeRunStatus::Done,
                destination_id: "dest".to_owned(),
                all_together: true,
                created_at: 1,
                started_at: 1,
                updated_at: 1,
                finished_at: Some(2),
                error_code: None,
                resume_at: None,
            },
            counts: OrganizeRunCounts {
                total: 760,
                done: 760,
                moved: 460,
                skipped: 150,
                failed: 150,
            },
            current_name: None,
            can_undo: true,
            issues: (0..cap)
                .map(|i| OrganizeIssue {
                    group_key: format!("tokyo_hot|n{i:04}"),
                    name: format!("n{i:04}.星降る夜の手紙.朝霧みなと"),
                    outcome: if i < 150 {
                        OrganizeIssueOutcome::Failed
                    } else {
                        OrganizeIssueOutcome::Skipped
                    },
                    reason: if i < 150 {
                        "failed".to_owned()
                    } else {
                        "name_taken".to_owned()
                    },
                })
                .collect(),
            issues_total: 300,
            undo: OrganizeUndoResult {
                restored: 460,
                trashed_folders: 100,
                left: (0..cap)
                    .map(|i| OrganizeUndoLeft {
                        entry_id: format!("e{i}"),
                        name: format!("n{i:04}.星降る夜の手紙.wmv"),
                        reason: OrganizeUndoLeftReason::MovedAgain,
                    })
                    .collect(),
                left_total: 250,
            },
        };
        let dto = LibraryOrganizeStatusDto::from(view);
        let value = serde_json::to_value(&dto).unwrap();
        assert_eq!(value["seq"], 7);
        assert!(value.get("entries").is_none());
        assert_eq!(value["issuesTotal"], 300);
        assert_eq!(value["undo"]["leftTotal"], 250);
        assert_eq!(value["canUndo"], true);
        let bytes = serde_json::to_vec(&dto).unwrap();
        assert!(
            bytes.len() < 100_000,
            "serialized status DTO was {} bytes",
            bytes.len()
        );
    }
}
