#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
//! DRV-11 / API-I29 tar adapter on the `CloudRemote` port: in-place
//! `files/pack`, then read-back of the same ids. Fixtures are synthetic.

mod common;

use common::{Fake, resp, timed};
use mypikpak_core::cloud::ports::CloudRemote;
use mypikpak_domain::{
    cloud::{TarAction, TarPackReceipt, TarPackRequest, TarStop, TarTaskSnapshot, TarTaskState},
    error::DomainError,
    transfers::OperationId,
};
use mypikpak_provider_pikpak::{ApiHost, ApiResponse, PikPakCloud, TransportError};
use serde_json::{Value, json};

type Scripted = Result<ApiResponse, TransportError>;

fn packed() -> Scripted {
    Ok(resp(200, json!({})))
}

fn rejected(status: u16, code: &str) -> Scripted {
    Ok(resp(
        status,
        json!({"error": code, "error_description": "synthetic"}),
    ))
}

fn detail(body: Value) -> Scripted {
    Ok(resp(200, body))
}

/// LIVE detail shape of a packed entry: no `params.tar_file_unpack`.
fn tar_detail(id: &str, name: &str) -> Scripted {
    detail(json!({"id": id, "kind": "drive#file", "name": name, "params": {}}))
}

fn folder_detail(id: &str) -> Scripted {
    detail(json!({"id": id, "kind": "drive#folder", "name": "synthetic"}))
}

fn build(responses: Vec<Scripted>) -> (Fake, PikPakCloud<Fake>) {
    let fake = Fake::make(responses);
    (fake.clone(), PikPakCloud::new(fake))
}

async fn pack(
    cloud: &PikPakCloud<Fake>,
    operation: &str,
    ids: &[&str],
) -> Result<TarPackReceipt, DomainError> {
    let receipt = convert(cloud, TarAction::Pack, operation, ids).await?;
    match receipt.stopped {
        Some(stop) => Err(stop.error),
        None => Ok(receipt),
    }
}

async fn convert(
    cloud: &PikPakCloud<Fake>,
    action: TarAction,
    operation: &str,
    ids: &[&str],
) -> Result<TarPackReceipt, DomainError> {
    let request = TarPackRequest {
        action,
        entry_ids: ids.iter().map(|id| (*id).to_owned()).collect(),
        origin_folder_id: Some("origin-1".into()),
        file_name: "requested-name.tar".into(),
    };
    timed(cloud.create_tar_pack(&"acct".into(), &request, &OperationId(operation.into()))).await
}

async fn status(cloud: &PikPakCloud<Fake>, operation: &str) -> TarTaskSnapshot {
    timed(cloud.get_tar_status(&"acct".into(), &OperationId(operation.into())))
        .await
        .unwrap()
}

#[tokio::test]
async fn pack_posts_each_id_in_order_without_name_or_task() {
    let (fake, cloud) = build(vec![packed(), packed()]);
    let receipt = pack(&cloud, "op", &["d1", "d2"]).await.unwrap();
    assert_eq!(receipt.remote_task_id, None);
    let requests = fake.requests();
    assert_eq!(requests.len(), 2);
    for (sent, id) in requests.iter().zip(["d1", "d2"]) {
        assert_eq!(sent.method, "POST");
        assert_eq!(sent.host, ApiHost::Drive);
        assert_eq!(sent.path, "/drive/v1/files/pack");
        assert!(sent.segments.is_empty() && sent.query.is_empty());
        assert!(sent.headers.is_empty());
        // Neither the requested name nor the origin folder is sent.
        assert_eq!(sent.body, Some(json!({ "folderId": id })));
    }
}

#[tokio::test]
async fn empty_folder_rejection_is_invalid_input_and_untracked() {
    // Synthetic envelope: LIVE recorded only a 4xx for an empty folder.
    let (fake, cloud) = build(vec![rejected(400, "invalid_argument")]);
    let error = pack(&cloud, "op", &["empty"]).await.unwrap_err();
    assert_eq!(error, DomainError::InvalidInput);
    let snapshot = status(&cloud, "op").await;
    assert_eq!(snapshot.state, TarTaskState::OutcomeUnknown);
    assert_eq!(fake.count(), 1);
}

/// LC-54: the live answer for a folder without any file. The run says which
/// entry it was, so the notice can name the folder.
#[tokio::test]
async fn lc54_an_empty_folder_is_its_own_error_and_names_the_entry() {
    let (fake, cloud) = build(vec![packed(), rejected(400, "cannot_pack_empty_folder")]);
    let receipt = convert(&cloud, TarAction::Pack, "op", &["d1", "empty", "d3"])
        .await
        .unwrap();
    assert_eq!(
        receipt.stopped,
        Some(TarStop {
            converted: 1,
            error: DomainError::TarFolderEmpty,
        })
    );
    assert_eq!(fake.count(), 2);
}

/// LC-56: the way back. Same order, same id, its own path.
#[tokio::test]
async fn lc56_unpack_posts_each_id_in_order_and_reads_folders_back() {
    let (fake, cloud) = build(vec![
        packed(),
        packed(),
        folder_detail("t1"),
        tar_detail("t2", "b.tar"),
        folder_detail("t1"),
        folder_detail("t2"),
    ]);
    let receipt = convert(&cloud, TarAction::Unpack, "op", &["t1", "t2"])
        .await
        .unwrap();
    assert_eq!(receipt.stopped, None);
    for (sent, id) in fake.requests().iter().zip(["t1", "t2"]) {
        assert_eq!(sent.method, "POST");
        assert_eq!(sent.path, "/drive/v1/files/unpack");
        assert_eq!(sent.body, Some(json!({ "folderId": id })));
    }
    // A file that is still a tar is not unpacked yet.
    assert_eq!(status(&cloud, "op").await.state, TarTaskState::Running);
    assert_eq!(status(&cloud, "op").await.state, TarTaskState::Confirmed);
}

#[tokio::test]
async fn definite_rejections_keep_the_sibling_error_mapping() {
    for (code, wire_code, expected) in [
        (401, "unauthenticated", DomainError::AuthExpired),
        (403, "permission_denied", DomainError::PermissionDenied),
        (404, "file_not_found", DomainError::DriveNotFound),
        (429, "too_many_requests", DomainError::RateLimited),
    ] {
        let (fake, cloud) = build(vec![rejected(code, wire_code)]);
        let error = pack(&cloud, "op", &["d1"]).await.unwrap_err();
        assert_eq!(error, expected, "status {code}");
        assert_eq!(fake.count(), 1, "status {code}");
    }
}

#[tokio::test]
async fn partial_batch_stops_at_the_first_rejection() {
    let (fake, cloud) = build(vec![packed(), rejected(400, "invalid_argument")]);
    let error = pack(&cloud, "op", &["d1", "d2", "d3"]).await.unwrap_err();
    assert_eq!(error, DomainError::InvalidInput);
    assert_eq!(fake.count(), 2);
    let snapshot = status(&cloud, "op").await;
    assert_eq!(snapshot.state, TarTaskState::OutcomeUnknown);
    assert_eq!(fake.count(), 2);
}

#[tokio::test]
async fn ambiguous_last_post_is_unknown_and_reconciles_by_read_back() {
    for answer in [
        Err(TransportError),
        rejected(408, "timeout"),
        rejected(502, "bad_gateway"),
    ] {
        let (fake, cloud) = build(vec![answer, tar_detail("d1", "server.tar")]);
        let error = pack(&cloud, "op", &["d1"]).await.unwrap_err();
        assert_eq!(error, DomainError::OutcomeUnknown);
        // Sent exactly once.
        assert_eq!(fake.count(), 1);
        assert_eq!(status(&cloud, "op").await.state, TarTaskState::Confirmed);
    }
}

#[tokio::test]
async fn ambiguous_middle_post_leaves_the_operation_unknown() {
    let (fake, cloud) = build(vec![Err(TransportError)]);
    let error = pack(&cloud, "op", &["d1", "d2"]).await.unwrap_err();
    assert_eq!(error, DomainError::OutcomeUnknown);
    let snapshot = status(&cloud, "op").await;
    assert_eq!(snapshot.state, TarTaskState::OutcomeUnknown);
    assert_eq!(fake.count(), 1);
}

#[tokio::test]
async fn empty_selection_sends_nothing() {
    let (fake, cloud) = build(vec![]);
    let error = pack(&cloud, "op", &[]).await.unwrap_err();
    assert_eq!(error, DomainError::InvalidInput);
    let snapshot = status(&cloud, "op").await;
    assert_eq!(snapshot.state, TarTaskState::OutcomeUnknown);
    assert_eq!(fake.count(), 0);
}

#[tokio::test]
async fn unknown_operation_is_unknown_without_reads() {
    let (fake, cloud) = build(vec![]);
    let snapshot = status(&cloud, "never").await;
    assert_eq!(snapshot.operation_id, OperationId("never".into()));
    assert_eq!(snapshot.state, TarTaskState::OutcomeUnknown);
    assert_eq!(snapshot.file_name, None);
    assert_eq!(fake.count(), 0);
}

#[tokio::test]
async fn confirmed_reads_every_id_and_reports_the_first_server_name() {
    let (fake, cloud) = build(vec![
        packed(),
        packed(),
        tar_detail("d1", "server-a.tar"),
        tar_detail("d2", "server-b.tar"),
    ]);
    pack(&cloud, "op", &["d1", "d2"]).await.unwrap();
    let snapshot = status(&cloud, "op").await;
    assert_eq!(snapshot.state, TarTaskState::Confirmed);
    assert_eq!(snapshot.file_name.as_deref(), Some("server-a.tar"));
    assert_eq!(snapshot.error_code, None);
    let requests = fake.requests();
    for (sent, id) in requests[2..].iter().zip(["d1", "d2"]) {
        assert_eq!(sent.method, "GET");
        assert_eq!(sent.path, "/drive/v1/files");
        assert_eq!(sent.segments, vec![id.to_owned()]);
    }
}

#[tokio::test]
async fn tar_file_unpack_in_detail_is_optional_never_required() {
    // LIVE detail lacks `params.tar_file_unpack`; conversion is kind+name, so
    // a server that does send it must confirm the same way.
    let (fake, cloud) = build(vec![
        packed(),
        detail(json!({
            "id": "d1",
            "kind": "drive#file",
            "name": "server.tar",
            "params": {"tar_file_unpack": "1"}
        })),
    ]);
    pack(&cloud, "op", &["d1"]).await.unwrap();
    let snapshot = status(&cloud, "op").await;
    assert_eq!(snapshot.state, TarTaskState::Confirmed);
    assert_eq!(snapshot.file_name.as_deref(), Some("server.tar"));
    assert_eq!(fake.count(), 2);
}

#[tokio::test]
async fn a_remaining_folder_is_running_then_confirms() {
    let (_fake, cloud) = build(vec![
        packed(),
        packed(),
        tar_detail("d1", "a.tar"),
        folder_detail("d2"),
        tar_detail("d1", "a.tar"),
        tar_detail("d2", "b.tar"),
    ]);
    pack(&cloud, "op", &["d1", "d2"]).await.unwrap();
    let snapshot = status(&cloud, "op").await;
    assert_eq!(snapshot.state, TarTaskState::Running);
    assert_eq!(snapshot.file_name, None);
    assert_eq!(status(&cloud, "op").await.state, TarTaskState::Confirmed);
}

#[tokio::test]
async fn read_errors_and_unrecognized_shapes_are_unknown() {
    // PV-09: reads retry a transport failure up to three attempts, so that
    // case scripts every attempt and still ends `OutcomeUnknown`.
    let cases: Vec<(&str, Vec<Scripted>)> = vec![
        ("not found", vec![rejected(404, "file_not_found")]),
        (
            "transport",
            vec![
                Err(TransportError),
                Err(TransportError),
                Err(TransportError),
            ],
        ),
        (
            "file without suffix",
            vec![detail(
                json!({"id": "d2", "kind": "drive#file", "name": "a.zip"}),
            )],
        ),
        (
            "no kind",
            vec![detail(json!({"id": "d2", "name": "a.tar"}))],
        ),
        (
            "no name",
            vec![detail(json!({"id": "d2", "kind": "drive#file"}))],
        ),
    ];
    for (label, second_reads) in cases {
        // A folder read first must not mask the later unreadable entry.
        let mut responses = vec![packed(), packed(), folder_detail("d1")];
        responses.extend(second_reads);
        let (_fake, cloud) = build(responses);
        pack(&cloud, "op", &["d1", "d2"]).await.unwrap();
        let snapshot = status(&cloud, "op").await;
        assert_eq!(snapshot.state, TarTaskState::OutcomeUnknown, "{label}");
        assert_eq!(snapshot.file_name, None, "{label}");
    }
}
