use serde::{Deserialize, Serialize};

use super::ControlError;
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
    Changed(ControlRow),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum ControlRow {
    Entry(EntryRow),
    Transfer(TransferRow),
    Task(TaskRow),
}

/// A file or a folder of the drive or of the trash.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EntryRow {
    pub id: String,
    pub name: String,
    pub category: EntryCategory,
    /// Where it is, or was before it went to the trash, when the app knows it.
    pub path: Option<String>,
    pub size_bytes: Option<u64>,
    pub modified_at: Option<String>,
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
    Status {
        index: SearchIndexPhase,
        indexed_entries: u64,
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
            id: "42".into(),
            name: "b.mkv".into(),
            category: EntryCategory::Video,
            path: Some("/A/b.mkv".into()),
            size_bytes: Some(7),
            modified_at: None,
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
        });
        let task = ControlRow::Task(TaskRow {
            id: "c1".into(),
            name: "b.mkv".into(),
            state: CloudTaskState::OutcomeUnknown,
            size_bytes: None,
            progress_permille: 500,
            error_code: Some("failed".into()),
        });
        let data = [
            ControlData::Status {
                index: SearchIndexPhase::Active,
                indexed_entries: 9,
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
            AppFrame::Event(ControlEvent::Rows(vec![ControlRow::Entry(entry()), task])),
            AppFrame::Event(ControlEvent::Changed(transfer)),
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
