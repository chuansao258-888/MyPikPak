use serde::{Deserialize, Serialize};

use super::{ControlError, ControlErrorCode, ControlSecret};
use crate::{
    account::AccountQuota,
    cloud::CloudTaskState,
    drive::EntryCategory,
    search::SearchIndexPhase,
    transfers::{TransferKind, TransferState},
};

/// Answer to the hello of the client.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppHello {
    pub protocol: u32,
    pub app_version: String,
    /// CLI-R12: names this run of the app. A command is sent again only to the
    /// same instance.
    pub instance: String,
}

/// What the app sends.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "frame", content = "body", rename_all = "camelCase")]
pub enum AppFrame {
    Hello(AppHello),
    Event(ControlEvent),
    Reply(ControlReply),
}

/// Sent before the reply.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ControlEvent {
    /// The next rows of the answer, at most `CONTROL_EVENT_MAX_ROWS`.
    Rows(Vec<ControlRow>),
    /// `--follow`: this row has changed.
    Changed(Box<ControlRow>),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum ControlRow {
    Entry(EntryRow),
    Transfer(TransferRow),
    Task(TaskRow),
    Item(ItemRow),
    Duplicate(DuplicateRow),
    Archive(ArchiveRow),
    History(HistoryRow),
    Work(WorkRow),
    Name(NameRow),
    Root(RootRow),
    Scrape(ScrapeRow),
    Organize(OrganizeRow),
    Collection(CollectionRow),
    Share(ShareRow),
}

/// A file or a folder of the drive or of the trash.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EntryRow {
    pub id: Option<String>,
    pub name: String,
    pub category: EntryCategory,
    /// Where it is, or was before it went to the trash, when the app knows it.
    pub path: Option<String>,
    pub size_bytes: Option<u64>,
    pub modified_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub purge_at: Option<String>,
    pub old_path: Option<String>,
    pub starred: Option<bool>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TransferRow {
    pub id: String,
    pub name: String,
    pub kind: TransferKind,
    pub state: TransferState,
    pub done_bytes: u64,
    pub total_bytes: Option<u64>,
    pub error_code: Option<String>,
    pub entry_id: Option<String>,
}

/// An offline task.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskRow {
    pub id: String,
    pub name: String,
    pub state: CloudTaskState,
    pub size_bytes: Option<u64>,
    pub progress_permille: u32,
    pub error_code: Option<String>,
    pub entry_id: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ItemRow {
    pub item: String,
    pub code: Option<ControlErrorCode>,
    pub message: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DuplicateRow {
    pub group: u32,
    pub keep: bool,
    pub verified: Option<bool>,
    pub entry: EntryRow,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArchiveRow {
    pub path: String,
    pub folder: bool,
    pub size_bytes: Option<u64>,
    pub modified_at: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryRow {
    pub entry: EntryRow,
    pub position_ms: Option<u64>,
    pub duration_ms: Option<u64>,
    pub played_at: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkRow {
    pub id: String,
    pub path: Option<String>,
    pub code: Option<String>,
    pub title: Option<String>,
    pub release_date: Option<String>,
    pub state: String,
    pub actors: Vec<String>,
    pub tags: Vec<String>,
    pub studio: Option<String>,
    pub series: Option<String>,
    pub more: Option<WorkMore>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkMore {
    pub original_title: Option<String>,
    pub label: Option<String>,
    pub directors: Vec<String>,
    pub rating: Option<String>,
    pub plot: Option<String>,
    pub runtime_min: Option<u32>,
    pub source: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NameRow {
    pub id: i64,
    pub name: String,
    pub count: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RootRow {
    pub id: String,
    pub path: Option<String>,
    pub kind: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScrapeCandidate {
    pub id: String,
    pub title: String,
    pub source: String,
    pub release_date: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScrapeRow {
    pub work: String,
    pub code: Option<String>,
    pub state: String,
    pub candidates: Vec<ScrapeCandidate>,
    pub chosen: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OrganizeRow {
    pub id: String,
    pub work: String,
    pub from: String,
    pub to: String,
    pub state: String,
    pub reason: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CollectionRow {
    pub id: String,
    pub path: String,
    pub items: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShareRow {
    pub id: String,
    pub name: String,
    pub link: Option<String>,
    pub passcode: Option<ControlSecret>,
    pub status: String,
    pub expires: Option<String>,
    pub created_at: Option<String>,
    pub files: Option<u64>,
}

/// Last frame of a connection.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ControlReply {
    /// The label of the signed-in account.
    pub account: Option<String>,
    pub outcome: ControlOutcome,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ControlOutcome {
    Data(ControlData),
    Error(ControlError),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "type",
    content = "value",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum ControlData {
    AppStatus {
        index: SearchIndexPhase,
        indexed_entries: u64,
        index_updated_at: Option<String>,
    },
    Job {
        id: String,
        rows: u64,
        more: bool,
    },
    Quota(AccountQuota),
    Entry(EntryRow),
    /// The rows of a list came as events. `more`: the limit cut it.
    Listed {
        rows: u64,
        more: bool,
    },
    /// What a writing command did, or would do; its rows came as events.
    Written {
        rows: u64,
        dry_run: bool,
    },
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::control::ControlErrorCode;

    fn entry() -> EntryRow {
        EntryRow {
            id: Some("42".into()),
            name: "b.mkv".into(),
            category: EntryCategory::Video,
            path: Some("/A/b.mkv".into()),
            size_bytes: Some(7),
            modified_at: None,
            purge_at: None,
            old_path: None,
            starred: None,
        }
    }

    #[test]
    fn every_answer_survives_the_way_over_the_pipe() {
        let transfer = ControlRow::Transfer(TransferRow {
            id: "t1".into(),
            name: "b.mkv".into(),
            kind: TransferKind::Upload,
            state: TransferState::Running,
            done_bytes: 3,
            total_bytes: Some(7),
            error_code: None,
            entry_id: None,
        });
        let task = ControlRow::Task(TaskRow {
            id: "c1".into(),
            name: "b.mkv".into(),
            state: CloudTaskState::OutcomeUnknown,
            size_bytes: None,
            progress_permille: 500,
            error_code: Some("failed".into()),
            entry_id: None,
        });
        let item = ControlRow::Item(ItemRow {
            item: "/A/b.mkv".into(),
            code: Some(ControlErrorCode::NotFound),
            message: Some("not found".into()),
        });
        let duplicate = ControlRow::Duplicate(DuplicateRow {
            group: 1,
            keep: true,
            verified: Some(false),
            entry: entry(),
        });
        let archive = ControlRow::Archive(ArchiveRow {
            path: "a/b.txt".into(),
            folder: false,
            size_bytes: Some(3),
            modified_at: None,
        });
        let history = ControlRow::History(HistoryRow {
            entry: entry(),
            position_ms: Some(12),
            duration_ms: Some(60),
            played_at: None,
        });
        let work = ControlRow::Work(WorkRow {
            id: "w1".into(),
            path: Some("/Lib/w1".into()),
            code: Some("ABC-1".into()),
            title: Some("Title".into()),
            release_date: None,
            state: "ready".into(),
            actors: vec!["A".into()],
            tags: vec!["T".into()],
            studio: None,
            series: None,
            more: Some(WorkMore {
                original_title: None,
                label: None,
                directors: vec![],
                rating: None,
                plot: None,
                runtime_min: Some(90),
                source: Some("src".into()),
            }),
        });
        let name = ControlRow::Name(NameRow {
            id: 1,
            name: "Actor".into(),
            count: 2,
        });
        let root = ControlRow::Root(RootRow {
            id: "r1".into(),
            path: Some("/Lib".into()),
            kind: "video".into(),
        });
        let scrape = ControlRow::Scrape(ScrapeRow {
            work: "w1".into(),
            code: Some("ABC-1".into()),
            state: "needs_window".into(),
            candidates: vec![ScrapeCandidate {
                id: "c1".into(),
                title: "Title".into(),
                source: "src".into(),
                release_date: None,
            }],
            chosen: Some("c1".into()),
        });
        let organize = ControlRow::Organize(OrganizeRow {
            id: "o1".into(),
            work: "w1".into(),
            from: "/a".into(),
            to: "/b".into(),
            state: "planned".into(),
            reason: None,
        });
        let collection = ControlRow::Collection(CollectionRow {
            id: "col1".into(),
            path: "A/B".into(),
            items: 3,
        });
        let share = ControlRow::Share(ShareRow {
            id: "s1".into(),
            name: "Share".into(),
            link: Some("https://example.invalid/s".into()),
            passcode: Some(ControlSecret("1234".into())),
            status: "active".into(),
            expires: None,
            created_at: None,
            files: Some(1),
        });
        let data = [
            ControlData::AppStatus {
                index: SearchIndexPhase::Active,
                indexed_entries: 9,
                index_updated_at: None,
            },
            ControlData::Job {
                id: "j".into(),
                rows: 1,
                more: false,
            },
            ControlData::Quota(AccountQuota::default()),
            ControlData::Entry(entry()),
            ControlData::Listed {
                rows: 1,
                more: true,
            },
            ControlData::Written {
                rows: 2,
                dry_run: true,
            },
        ];
        let mut frames = vec![
            AppFrame::Hello(AppHello {
                protocol: crate::control::PROTOCOL_VERSION,
                app_version: "0.13.0".into(),
                instance: "i-1".into(),
            }),
            AppFrame::Event(ControlEvent::Rows(vec![
                ControlRow::Entry(entry()),
                task,
                item,
                duplicate,
                archive,
                history,
                work,
                name,
                root,
                scrape,
                organize,
                collection,
                share,
            ])),
            AppFrame::Event(ControlEvent::Changed(Box::new(transfer))),
            AppFrame::Reply(ControlReply {
                account: None,
                outcome: ControlOutcome::Error(ControlError::new(
                    ControlErrorCode::AmbiguousPath,
                    "Two items have this name.",
                    "Use id:<id>.",
                )),
            }),
        ];
        frames.extend(data.map(|data| {
            AppFrame::Reply(ControlReply {
                account: Some("me".into()),
                outcome: ControlOutcome::Data(data),
            })
        }));
        for frame in frames {
            let json = serde_json::to_string(&frame).unwrap();
            assert_eq!(
                serde_json::from_str::<AppFrame>(&json).unwrap(),
                frame,
                "{json}"
            );
        }
    }

    #[test]
    fn a_row_is_flat_so_that_json_output_can_print_it_as_it_is() {
        let json = serde_json::to_value(ControlRow::Entry(entry())).unwrap();
        assert_eq!(json["type"], "entry");
        assert_eq!(json["name"], "b.mkv");
        assert_eq!(json["sizeBytes"], 7);
    }
}
