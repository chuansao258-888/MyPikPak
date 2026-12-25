#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
//! SPC-B02/B03 on the cloud service: several links stop at the first refusal,
//! and a tar status keeps the quota code the page reads.

#[path = "cloud_common/mod.rs"]
mod cloud_common;

use cloud_common::{CloudFixture, input, line};
use mypikpak_core::cloud::{CloudCreateInput, CloudCreateLine, TarCreateInput};
use mypikpak_domain::{
    cloud::{CloudTaskKind, TarAction, TarPackRequest, TarStop, TarTaskSnapshot, TarTaskState},
    error::DomainError,
    transfers::OperationId,
};

fn links(count: u32) -> CloudCreateInput {
    let lines: Vec<CloudCreateLine> = (0..count)
        .map(|index| {
            line(
                index,
                CloudTaskKind::Url,
                Some(&format!("https://mirror.example/{index}.bin")),
                None,
                &format!("op-{index}"),
            )
        })
        .collect();
    input("req-spc", lines)
}

/// SPC-B03: the first refusal ends the submission; the remaining links are
/// never sent and get no admission row.
#[tokio::test]
async fn spc_b03_cloud_links_stop_at_the_first_refusal() {
    let fixture = CloudFixture::new().await;
    {
        let mut state = fixture.peer.state.lock().unwrap();
        state.create_error = Some(DomainError::DriveSpaceFull);
        state.create_error_from = 1;
    }
    let admissions = fixture
        .service
        .create_tasks(&fixture.sid, links(3))
        .await
        .unwrap();
    assert_eq!(admissions.len(), 2, "the third link has no row");
    assert!(
        admissions[0].task_id.is_some(),
        "the first link was created"
    );
    assert_eq!(admissions[1].error, Some(DomainError::DriveSpaceFull));
    assert_eq!(
        fixture
            .peer
            .creates
            .load(std::sync::atomic::Ordering::Relaxed),
        2
    );
}

/// SPC-B03: an ordinary refusal keeps today's behaviour — every line is sent.
#[tokio::test]
async fn spc_b03_an_ordinary_refusal_does_not_stop_the_lines() {
    let fixture = CloudFixture::new().await;
    {
        let mut state = fixture.peer.state.lock().unwrap();
        state.create_error = Some(DomainError::InvalidInput);
        state.create_error_from = 1;
    }
    let admissions = fixture
        .service
        .create_tasks(&fixture.sid, links(3))
        .await
        .unwrap();
    assert_eq!(admissions.len(), 3);
    assert_eq!(
        fixture
            .peer
            .creates
            .load(std::sync::atomic::Ordering::Relaxed),
        3
    );
}

fn pack_request(request_id: &str) -> TarCreateInput {
    TarCreateInput {
        request_id: request_id.into(),
        request: TarPackRequest {
            action: TarAction::Pack,
            entry_ids: vec!["entry-a".into(), "entry-b".into()],
            origin_folder_id: Some("folder-a".into()),
            file_name: String::new(),
        },
    }
}

/// SPC-B02: a refused pack reports the shared quota code, not the generic one.
#[tokio::test]
async fn spc_b02_tar_create_keeps_the_quota_code() {
    for (error, expected) in [
        (DomainError::DriveSpaceFull, "drive_space_full"),
        (DomainError::TrafficQuotaReached, "traffic_quota_reached"),
        (DomainError::DailyTaskLimit, "daily_task_limit"),
    ] {
        let fixture = CloudFixture::new().await;
        fixture.peer.state.lock().unwrap().tar_stop = Some(TarStop {
            converted: 1,
            error,
        });
        let created = fixture
            .service
            .create_tar_pack(
                &fixture.sid,
                pack_request("123e4567-e89b-42d3-a456-426614174201"),
            )
            .await
            .unwrap();
        assert_eq!(created.state, TarTaskState::Failed);
        assert_eq!(created.error_code.as_deref(), Some(expected));
        assert_eq!(created.converted_ids, vec!["entry-a".to_owned()]);
        assert_eq!(created.stopped_id.as_deref(), Some("entry-b"));
    }
}

/// SPC-B02: a read-back status keeps a quota code and collapses any other one.
#[tokio::test]
async fn spc_b02_tar_status_keeps_the_quota_code() {
    for (raw, expected) in [
        ("drive_space_full", "drive_space_full"),
        ("traffic_quota_reached", "traffic_quota_reached"),
        ("daily_task_limit", "daily_task_limit"),
        ("tar_rejected", "tar_rejected"),
        ("something_else", "tar_pack_failed"),
    ] {
        let fixture = CloudFixture::new().await;
        let created = fixture
            .service
            .create_tar_pack(
                &fixture.sid,
                pack_request("123e4567-e89b-42d3-a456-426614174202"),
            )
            .await
            .unwrap();
        fixture.peer.state.lock().unwrap().tar.insert(
            created.operation_id.0.clone(),
            TarTaskSnapshot {
                operation_id: OperationId(created.operation_id.0.clone()),
                state: TarTaskState::Failed,
                file_name: None,
                origin_label: None,
                error_code: Some(raw.into()),
            },
        );
        let status = fixture
            .service
            .get_tar_status(&fixture.sid, &created.operation_id)
            .await
            .unwrap();
        assert_eq!(status.error_code.as_deref(), Some(expected), "{raw}");
    }
}
