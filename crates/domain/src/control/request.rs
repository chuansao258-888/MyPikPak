use serde::{Deserialize, Serialize};

use crate::{cloud::CloudTaskState, search::SearchFilter};

/// First frame of a connection.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClientHello {
    pub protocol: u32,
    pub client_version: String,
}

/// What the client sends.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "frame", content = "body", rename_all = "camelCase")]
pub enum ClientFrame {
    Hello(ClientHello),
    Request(ControlRequest),
}

/// Part of every request that changes something.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ControlWrite {
    /// CLI-R12: the same for every try of one command.
    pub request_id: String,
    /// CLI-R8: list what would happen and write nothing.
    pub dry_run: bool,
}

/// When the reply of a command that queues work is sent.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ControlWait {
    /// As soon as the work is in the queue.
    Queued,
    /// `--wait`: when the work has ended.
    Done,
    /// `--follow`: when the work has ended, with an event per change.
    Follow,
}

/// CLI-R14: what an upload does with a name that is taken in the target.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum OnConflict {
    Skip,
    KeepBoth,
    #[default]
    Fail,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TransferSelection {
    All,
    Ids(Vec<String>),
}

/// One variant per command of the first version. CLI-R7: there is no permanent
/// delete, no emptying of the trash and no taking back of a share. The guard
/// `cli_r7_requests_are_the_fixed_list` holds every type of this file.
///
/// `item`, `folder` and `video` are written `/A/B` or `id:<id>` (CLI-R9);
/// a local path is absolute. A missing `limit` means every row.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "command",
    content = "args",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum ControlRequest {
    #[serde(rename = "status")]
    AppStatus,
    Quota,
    Ls {
        /// The root when missing.
        folder: Option<String>,
        limit: Option<u32>,
    },
    Info {
        item: String,
    },
    Search {
        text: String,
        filter: Option<SearchFilter>,
        limit: Option<u32>,
    },
    Mkdir {
        write: ControlWrite,
        path: String,
        parents: bool,
    },
    Mv {
        write: ControlWrite,
        items: Vec<String>,
        folder: String,
    },
    Cp {
        write: ControlWrite,
        items: Vec<String>,
        folder: String,
    },
    Rename {
        write: ControlWrite,
        item: String,
        name: String,
    },
    /// To the trash.
    Rm {
        write: ControlWrite,
        items: Vec<String>,
        /// CLI-R8: the user said yes, on the terminal or with `--yes`.
        confirmed: bool,
    },
    TrashList {
        limit: Option<u32>,
    },
    TrashRestore {
        write: ControlWrite,
        ids: Vec<String>,
    },
    Upload {
        write: ControlWrite,
        local_paths: Vec<String>,
        folder: String,
        on_conflict: OnConflict,
        wait: ControlWait,
    },
    Download {
        write: ControlWrite,
        items: Vec<String>,
        /// The folder of the settings when missing.
        local_folder: Option<String>,
        wait: ControlWait,
    },
    TransfersList,
    TransfersPause {
        write: ControlWrite,
        transfers: TransferSelection,
    },
    TransfersResume {
        write: ControlWrite,
        transfers: TransferSelection,
    },
    TransfersCancel {
        write: ControlWrite,
        transfers: TransferSelection,
        /// CLI-R8, as for `Rm`.
        confirmed: bool,
    },
    /// Offline tasks from links and magnets.
    Add {
        write: ControlWrite,
        links: Vec<String>,
        folder: Option<String>,
        wait: ControlWait,
    },
    TasksList {
        state: Option<CloudTaskState>,
        limit: Option<u32>,
    },
    Subtitle {
        write: ControlWrite,
        video: String,
        to_lang: String,
        wait: ControlWait,
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write() -> ControlWrite {
        ControlWrite {
            request_id: "r-1".into(),
            dry_run: true,
        }
    }

    fn one_of_each() -> Vec<(&'static str, ControlRequest)> {
        use ControlRequest::*;
        let items = || vec!["/A/b.mkv".to_owned(), "id:42".to_owned()];
        vec![
            ("status", AppStatus),
            ("quota", Quota),
            (
                "ls",
                Ls {
                    folder: None,
                    limit: Some(100),
                },
            ),
            (
                "info",
                Info {
                    item: "/A".to_owned(),
                },
            ),
            (
                "search",
                Search {
                    text: "b".to_owned(),
                    filter: Some(SearchFilter::Video),
                    limit: None,
                },
            ),
            (
                "mkdir",
                Mkdir {
                    write: write(),
                    path: "/A/B".to_owned(),
                    parents: true,
                },
            ),
            (
                "mv",
                Mv {
                    write: write(),
                    items: items(),
                    folder: "/B".to_owned(),
                },
            ),
            (
                "cp",
                Cp {
                    write: write(),
                    items: items(),
                    folder: "/B".to_owned(),
                },
            ),
            (
                "rename",
                Rename {
                    write: write(),
                    item: "/A".to_owned(),
                    name: "C".to_owned(),
                },
            ),
            (
                "rm",
                Rm {
                    write: write(),
                    items: items(),
                    confirmed: true,
                },
            ),
            ("trashList", TrashList { limit: Some(5) }),
            (
                "trashRestore",
                TrashRestore {
                    write: write(),
                    ids: vec!["42".to_owned()],
                },
            ),
            (
                "upload",
                Upload {
                    write: write(),
                    local_paths: vec!["C:\\x\\b.mkv".to_owned()],
                    folder: "/B".to_owned(),
                    on_conflict: OnConflict::KeepBoth,
                    wait: ControlWait::Follow,
                },
            ),
            (
                "download",
                Download {
                    write: write(),
                    items: items(),
                    local_folder: None,
                    wait: ControlWait::Queued,
                },
            ),
            ("transfersList", TransfersList),
            (
                "transfersPause",
                TransfersPause {
                    write: write(),
                    transfers: TransferSelection::All,
                },
            ),
            (
                "transfersResume",
                TransfersResume {
                    write: write(),
                    transfers: TransferSelection::Ids(vec!["t1".to_owned()]),
                },
            ),
            (
                "transfersCancel",
                TransfersCancel {
                    write: write(),
                    transfers: TransferSelection::All,
                    confirmed: false,
                },
            ),
            (
                "add",
                Add {
                    write: write(),
                    links: vec!["magnet:?xt=urn:btih:0".to_owned()],
                    folder: None,
                    wait: ControlWait::Done,
                },
            ),
            (
                "tasksList",
                TasksList {
                    state: Some(CloudTaskState::Running),
                    limit: None,
                },
            ),
            (
                "subtitle",
                Subtitle {
                    write: write(),
                    video: "/A/b.mkv".to_owned(),
                    to_lang: "zh".to_owned(),
                    wait: ControlWait::Done,
                },
            ),
        ]
    }

    #[test]
    fn every_request_survives_the_way_over_the_pipe() {
        for (name, request) in one_of_each() {
            let frame = ClientFrame::Request(request);
            let json = serde_json::to_value(&frame).unwrap();
            assert_eq!(json["frame"], "request");
            assert_eq!(json["body"]["command"], name);
            assert_eq!(serde_json::from_value::<ClientFrame>(json).unwrap(), frame);
        }
        let hello = ClientFrame::Hello(ClientHello {
            protocol: crate::control::PROTOCOL_VERSION,
            client_version: "0.13.0".into(),
        });
        let json = serde_json::to_string(&hello).unwrap();
        assert_eq!(
            json,
            r#"{"frame":"hello","body":{"protocol":1,"clientVersion":"0.13.0"}}"#
        );
        assert_eq!(serde_json::from_str::<ClientFrame>(&json).unwrap(), hello);
    }

    #[test]
    fn cli_r7_the_status_command_keeps_its_wire_name() {
        let frame = ClientFrame::Request(ControlRequest::AppStatus);
        let json = serde_json::to_string(&frame).unwrap();
        assert_eq!(json, r#"{"frame":"request","body":{"command":"status"}}"#);
        assert_eq!(serde_json::from_str::<ClientFrame>(&json).unwrap(), frame);
    }

    #[test]
    fn cli_r7_an_unknown_command_or_flag_is_refused() {
        for json in [
            r#"{"command":"deletePermanently","args":{"ids":["1"]}}"#,
            r#"{"command":"emptyTrash"}"#,
            r#"{"command":"status","permanent":true}"#,
            r#"{"command":"rm","args":{"write":{"requestId":"r","dryRun":false},"items":["/a"],"confirmed":true,"permanent":true}}"#,
            r#"{"command":"rm","args":{"write":{"requestId":"r","dryRun":false,"permanent":true},"items":["/a"],"confirmed":true}}"#,
        ] {
            assert!(
                serde_json::from_str::<ControlRequest>(json).is_err(),
                "{json}"
            );
        }
    }
}
