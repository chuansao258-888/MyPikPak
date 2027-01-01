use serde::{Deserialize, Serialize};

use crate::{cloud::CloudTaskState, search::SearchFilter};

/// A pipe value that must not appear in debug output.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ControlSecret(pub String);

impl std::fmt::Debug for ControlSecret {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("***")
    }
}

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

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FindSort {
    Size,
    Date,
    Name,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RenamePair {
    pub item: String,
    pub name: String,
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
    TransfersList {
        state: Option<String>,
        limit: Option<u32>,
    },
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
    Find {
        folder: Option<String>,
        name: Option<String>,
        filter: Option<SearchFilter>,
        larger: Option<u64>,
        smaller: Option<u64>,
        older: Option<String>,
        newer: Option<String>,
        sort: FindSort,
        limit: Option<u32>,
    },
    RenameMany {
        write: ControlWrite,
        pairs: Vec<RenamePair>,
    },
    Star {
        write: ControlWrite,
        items: Vec<String>,
        starred: bool,
    },
    Duplicates {
        folder: Option<String>,
        larger: Option<u64>,
        verify: bool,
        limit: Option<u32>,
    },
    ArchiveList {
        archive: String,
        inner: Option<String>,
        password: Option<ControlSecret>,
        limit: Option<u32>,
    },
    ArchiveStatus {
        operation: String,
    },
    Unpack {
        write: ControlWrite,
        archive: String,
        folder: Option<String>,
        inner: Vec<String>,
        password: Option<ControlSecret>,
        wait: ControlWait,
    },
    HistoryList {
        limit: Option<u32>,
    },
    LibraryRoots,
    LibraryRootAdd {
        write: ControlWrite,
        folders: Vec<String>,
    },
    LibraryRootRemove {
        write: ControlWrite,
        folder: String,
        confirmed: bool,
    },
    LibraryWorks {
        text: Option<String>,
        actor: Option<String>,
        tag: Option<String>,
        director: Option<String>,
        series: Option<String>,
        studio: Option<String>,
        label: Option<String>,
        state: Option<String>,
        subtitle: Option<bool>,
        sort: Option<String>,
        limit: Option<u32>,
    },
    LibraryInfo {
        work: String,
    },
    LibraryNames {
        kind: String,
        text: Option<String>,
        limit: Option<u32>,
    },
    LibraryTag {
        write: ControlWrite,
        works: Vec<String>,
        add: Vec<String>,
        remove: Vec<String>,
    },
    LibraryTagRename {
        write: ControlWrite,
        tag: String,
        name: String,
        confirmed: bool,
    },
    LibraryCode {
        write: ControlWrite,
        work: String,
        code: Option<String>,
    },
    LibrarySync {
        write: ControlWrite,
    },
    ScrapePreview {
        write: ControlWrite,
        works: Vec<String>,
        wait: ControlWait,
    },
    ScrapeResults {
        job: Option<String>,
        limit: Option<u32>,
    },
    ScrapeChoose {
        write: ControlWrite,
        job: String,
        work: String,
        candidate: String,
    },
    ScrapeApply {
        write: ControlWrite,
        job: String,
        works: Vec<String>,
        overwrite_cover: bool,
        subtitles: bool,
        confirmed: bool,
        wait: ControlWait,
    },
    OrganizePlan {
        write: ControlWrite,
        works: Vec<String>,
        folder: String,
        all_together: bool,
    },
    OrganizeRun {
        write: ControlWrite,
        plan: String,
        rows: Option<Vec<String>>,
        confirmed: bool,
        wait: ControlWait,
    },
    OrganizeStatus,
    OrganizeStop {
        write: ControlWrite,
    },
    OrganizeResume {
        write: ControlWrite,
    },
    OrganizeUndo {
        write: ControlWrite,
        confirmed: bool,
        wait: ControlWait,
    },
    CollectionsList,
    CollectionItems {
        collection: String,
        below: bool,
        limit: Option<u32>,
    },
    CollectionCreate {
        write: ControlWrite,
        name: String,
        parent: Option<String>,
    },
    CollectionRename {
        write: ControlWrite,
        collection: String,
        name: String,
    },
    CollectionMove {
        write: ControlWrite,
        collection: String,
        parent: Option<String>,
    },
    CollectionAdd {
        write: ControlWrite,
        collection: String,
        items: Vec<String>,
    },
    CollectionRemove {
        write: ControlWrite,
        collection: String,
        items: Vec<String>,
    },
    SharesList {
        limit: Option<u32>,
    },
    ShareInfo {
        share: String,
    },
    ShareCreate {
        write: ControlWrite,
        items: Vec<String>,
        days: Option<u32>,
        until: Option<String>,
        password: bool,
        confirmed: bool,
    },
    ShareView {
        link: String,
        passcode: Option<ControlSecret>,
        folder: Option<String>,
        limit: Option<u32>,
    },
    ShareSave {
        write: ControlWrite,
        link: String,
        passcode: Option<ControlSecret>,
        ids: Vec<String>,
        folder: Option<String>,
    },
    Subtitle {
        write: ControlWrite,
        video: String,
        to_lang: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        from_lang: Option<String>,
        wait: ControlWait,
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cli_r6_a_secret_is_never_printed() {
        let secret = ControlSecret("private-password".into());
        assert_eq!(format!("{secret:?}"), "***");
        let wire = serde_json::to_string(&secret).unwrap();
        assert_eq!(
            serde_json::from_str::<ControlSecret>(&wire).unwrap(),
            secret
        );
    }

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
            (
                "find",
                Find {
                    folder: None,
                    name: None,
                    filter: None,
                    larger: None,
                    smaller: None,
                    older: None,
                    newer: None,
                    sort: FindSort::Name,
                    limit: None,
                },
            ),
            (
                "renameMany",
                RenameMany {
                    write: write(),
                    pairs: vec![],
                },
            ),
            (
                "star",
                Star {
                    write: write(),
                    items: vec![],
                    starred: false,
                },
            ),
            (
                "duplicates",
                Duplicates {
                    folder: None,
                    larger: None,
                    verify: false,
                    limit: None,
                },
            ),
            (
                "archiveList",
                ArchiveList {
                    archive: String::new(),
                    inner: None,
                    password: None,
                    limit: None,
                },
            ),
            (
                "archiveStatus",
                ArchiveStatus {
                    operation: String::new(),
                },
            ),
            (
                "unpack",
                Unpack {
                    write: write(),
                    archive: String::new(),
                    folder: None,
                    inner: vec![],
                    password: None,
                    wait: ControlWait::Queued,
                },
            ),
            ("historyList", HistoryList { limit: None }),
            ("libraryRoots", LibraryRoots),
            (
                "libraryRootAdd",
                LibraryRootAdd {
                    write: write(),
                    folders: vec![],
                },
            ),
            (
                "libraryRootRemove",
                LibraryRootRemove {
                    write: write(),
                    folder: String::new(),
                    confirmed: false,
                },
            ),
            (
                "libraryWorks",
                LibraryWorks {
                    text: None,
                    actor: None,
                    tag: None,
                    director: None,
                    series: None,
                    studio: None,
                    label: None,
                    state: None,
                    subtitle: None,
                    sort: None,
                    limit: None,
                },
            ),
            (
                "libraryInfo",
                LibraryInfo {
                    work: String::new(),
                },
            ),
            (
                "libraryNames",
                LibraryNames {
                    kind: String::new(),
                    text: None,
                    limit: None,
                },
            ),
            (
                "libraryTag",
                LibraryTag {
                    write: write(),
                    works: vec![],
                    add: vec![],
                    remove: vec![],
                },
            ),
            (
                "libraryTagRename",
                LibraryTagRename {
                    write: write(),
                    tag: String::new(),
                    name: String::new(),
                    confirmed: false,
                },
            ),
            (
                "libraryCode",
                LibraryCode {
                    write: write(),
                    work: String::new(),
                    code: None,
                },
            ),
            ("librarySync", LibrarySync { write: write() }),
            (
                "scrapePreview",
                ScrapePreview {
                    write: write(),
                    works: vec![],
                    wait: ControlWait::Queued,
                },
            ),
            (
                "scrapeResults",
                ScrapeResults {
                    job: None,
                    limit: None,
                },
            ),
            (
                "scrapeChoose",
                ScrapeChoose {
                    write: write(),
                    job: String::new(),
                    work: String::new(),
                    candidate: String::new(),
                },
            ),
            (
                "scrapeApply",
                ScrapeApply {
                    write: write(),
                    job: String::new(),
                    works: vec![],
                    overwrite_cover: false,
                    subtitles: false,
                    confirmed: false,
                    wait: ControlWait::Queued,
                },
            ),
            (
                "organizePlan",
                OrganizePlan {
                    write: write(),
                    works: vec![],
                    folder: String::new(),
                    all_together: false,
                },
            ),
            (
                "organizeRun",
                OrganizeRun {
                    write: write(),
                    plan: String::new(),
                    rows: None,
                    confirmed: false,
                    wait: ControlWait::Queued,
                },
            ),
            ("organizeStatus", OrganizeStatus),
            ("organizeStop", OrganizeStop { write: write() }),
            ("organizeResume", OrganizeResume { write: write() }),
            (
                "organizeUndo",
                OrganizeUndo {
                    write: write(),
                    confirmed: false,
                    wait: ControlWait::Queued,
                },
            ),
            ("collectionsList", CollectionsList),
            (
                "collectionItems",
                CollectionItems {
                    collection: String::new(),
                    below: false,
                    limit: None,
                },
            ),
            (
                "collectionCreate",
                CollectionCreate {
                    write: write(),
                    name: String::new(),
                    parent: None,
                },
            ),
            (
                "collectionRename",
                CollectionRename {
                    write: write(),
                    collection: String::new(),
                    name: String::new(),
                },
            ),
            (
                "collectionMove",
                CollectionMove {
                    write: write(),
                    collection: String::new(),
                    parent: None,
                },
            ),
            (
                "collectionAdd",
                CollectionAdd {
                    write: write(),
                    collection: String::new(),
                    items: vec![],
                },
            ),
            (
                "collectionRemove",
                CollectionRemove {
                    write: write(),
                    collection: String::new(),
                    items: vec![],
                },
            ),
            ("sharesList", SharesList { limit: None }),
            (
                "shareInfo",
                ShareInfo {
                    share: String::new(),
                },
            ),
            (
                "shareCreate",
                ShareCreate {
                    write: write(),
                    items: vec![],
                    days: None,
                    until: None,
                    password: false,
                    confirmed: false,
                },
            ),
            (
                "shareView",
                ShareView {
                    link: String::new(),
                    passcode: None,
                    folder: None,
                    limit: None,
                },
            ),
            (
                "shareSave",
                ShareSave {
                    write: write(),
                    link: String::new(),
                    passcode: None,
                    ids: vec![],
                    folder: None,
                },
            ),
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
            (
                "transfersList",
                TransfersList {
                    state: None,
                    limit: None,
                },
            ),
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
                    from_lang: Some("ja".to_owned()),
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
