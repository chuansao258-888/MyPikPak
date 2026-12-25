#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
mod cloud_common;

use cloud_common::{CloudFixture, TestClock, input, line, next_snapshot, row_has_secret, task};
use mypikpak_core::cloud::{
    CloudCreateInput, CloudCreateLine,
    ports::CloudClearScope,
    precheck::{LineStatus, LinkInput, TorrentInput, precheck_lines},
};
use mypikpak_domain::{
    cloud::{CloudTaskId, CloudTaskKind, CloudTaskState},
    error::DomainError,
};

#[test]
fn precheck_classifies_lines_without_echoing_raw_text() {
    let checks = precheck_lines(
        &[
            LinkInput {
                index: 0,
                text: "https://mirror.example.org/a.bin".into(),
            },
            LinkInput {
                index: 1,
                text: "magnet:?xt=urn:btih:abc".into(),
            },
            LinkInput {
                index: 2,
                text: "MAGNET:?xt=urn:btih:ABC".into(),
            },
            LinkInput {
                index: 3,
                text: "   ".into(),
            },
            LinkInput {
                index: 4,
                text: "ftp://files.example.org/a.bin".into(),
            },
            LinkInput {
                index: 5,
                text: "just words".into(),
            },
        ],
        &[TorrentInput {
            index: 6,
            display_name: "合集.torrent".into(),
        }],
    );
    let statuses: Vec<_> = checks.iter().map(|check| check.status).collect();
    assert_eq!(
        statuses,
        vec![
            LineStatus::ValidUrl,
            LineStatus::ValidMagnet,
            LineStatus::Duplicate,
            LineStatus::Empty,
            LineStatus::ValidUrl,
            LineStatus::InvalidFormat,
            LineStatus::TorrentPath,
        ]
    );
    assert_eq!(checks[0].display_hint, "mirror.example.org");
    assert_eq!(checks[4].kind, Some(CloudTaskKind::Url));
    assert_eq!(checks[4].display_hint, "files.example.org");
    assert_eq!(checks[1].display_hint, "磁力链接");
    assert_eq!(checks[5].display_hint, "");
    assert!(!checks[1].display_hint.contains("magnet"));
    assert!(!checks[1].display_hint.contains("btih"));
}

#[test]
fn cld_link_1a_ed2k_parsed_with_name_size() {
    let checks = precheck_lines(
        &[LinkInput {
            index: 0,
            text: "ed2k://|file|Example File.zip|12345|ABCDEF0123456789ABCDEF0123456789|/".into(),
        }],
        &[],
    );
    assert_eq!(checks[0].status, LineStatus::ValidUrl);
    assert_eq!(checks[0].kind, Some(CloudTaskKind::Url));
    assert_eq!(checks[0].display_hint, "Example File.zip · 12.1 KB");
}

#[test]
fn cld_link_1a_ed2k_pipe_encoded() {
    let checks = precheck_lines(
        &[LinkInput {
            index: 0,
            text: "ed2k://%7Cfile%7Cfile.bin%7C12%7CABCDEF0123456789ABCDEF0123456789%7C/".into(),
        }],
        &[],
    );
    assert_eq!(checks[0].status, LineStatus::ValidUrl);
    assert_eq!(checks[0].display_hint, "file.bin · 12 B");
}

#[test]
fn cld_link_1a_ed2k_too_few_parts_invalid() {
    let checks = precheck_lines(
        &[LinkInput {
            index: 0,
            text: "ed2k://|file|file.bin|12".into(),
        }],
        &[],
    );
    assert_eq!(checks[0].status, LineStatus::InvalidFormat);
}

#[test]
fn cld_link_1a_ed2k_rejects_server_links() {
    let checks = precheck_lines(
        &[LinkInput {
            index: 0,
            text: "ed2k://|server|1.2.3.4|4661|/".into(),
        }],
        &[],
    );
    assert_eq!(checks[0].status, LineStatus::InvalidFormat);
}

#[test]
fn cld_link_1a_ed2k_requires_hex_hash() {
    let checks = precheck_lines(
        &[
            LinkInput {
                index: 0,
                text: "ed2k://|file|short.bin|12|ABCDEF0123456789ABCDEF012345678|/".into(),
            },
            LinkInput {
                index: 1,
                text: "ed2k://|file|nonhex.bin|12|GGGGGGGGGGGGGGGGGGGGGGGGGGGGGGGG|/".into(),
            },
        ],
        &[],
    );
    assert_eq!(checks[0].status, LineStatus::InvalidFormat);
    assert_eq!(checks[1].status, LineStatus::InvalidFormat);
}

#[test]
fn cld_link_1a_ed2k_decodes_percent_name() {
    let checks = precheck_lines(
        &[LinkInput {
            index: 0,
            text: "ed2k://|file|%E7%94%B5%E5%BD%B1.mp4|1024|0123456789ABCDEF0123456789ABCDEF|/"
                .into(),
        }],
        &[],
    );
    assert_eq!(checks[0].status, LineStatus::ValidUrl);
    assert!(checks[0].display_hint.starts_with("电影.mp4"));
}

#[test]
fn cld_link_1a_ed2k_dedup_by_hash() {
    let checks = precheck_lines(
        &[
            LinkInput {
                index: 0,
                text: "ed2k://|file|first.bin|12|ABCDEF0123456789ABCDEF0123456789|/".into(),
            },
            LinkInput {
                index: 1,
                text: "ed2k://|file|second.bin|99|abcdef0123456789abcdef0123456789|/".into(),
            },
        ],
        &[],
    );
    assert_eq!(checks[0].status, LineStatus::ValidUrl);
    assert_eq!(checks[1].status, LineStatus::Duplicate);
}

#[test]
fn cld_link_1a_ftp_valid() {
    let checks = precheck_lines(
        &[LinkInput {
            index: 0,
            text: "ftp://files.example.org/path".into(),
        }],
        &[],
    );
    assert_eq!(checks[0].status, LineStatus::ValidUrl);
    assert_eq!(checks[0].kind, Some(CloudTaskKind::Url));
    assert_eq!(checks[0].display_hint, "files.example.org");
}

#[test]
fn cld_link_1a_thunder_decodes_to_inner_url() {
    let checks = precheck_lines(
        &[LinkInput {
            index: 0,
            text: "thunder://QUFodHRwOi8vZXhhbXBsZS5jb20vYVpa".into(),
        }],
        &[],
    );
    assert_eq!(checks[0].status, LineStatus::ValidUrl);
    assert_eq!(checks[0].kind, Some(CloudTaskKind::Url));
}

#[test]
fn cld_link_1a_thunder_bad_base64_invalid() {
    let checks = precheck_lines(
        &[LinkInput {
            index: 0,
            text: "thunder://%%%".into(),
        }],
        &[],
    );
    assert_eq!(checks[0].status, LineStatus::InvalidFormat);
}

#[test]
fn cld_link_1a_other_scheme_unsupported() {
    let checks = precheck_lines(
        &[LinkInput {
            index: 0,
            text: "gopher://example.com/file".into(),
        }],
        &[],
    );
    assert_eq!(checks[0].status, LineStatus::Unsupported);
}

#[tokio::test]
async fn cld_link_1b_submits_decoded_thunder_url() {
    let fixture = CloudFixture::new().await;
    fixture
        .create(input(
            "req-thunder",
            vec![url_line(
                0,
                "thunder://QUFodHRwOi8vZXhhbXBsZS5jb20vYVpa",
                "op-thunder",
            )],
        ))
        .await
        .unwrap();
    let state = fixture.peer.state.lock().unwrap();
    assert_eq!(
        state.create_requests[0].text.as_deref(),
        Some("http://example.com/a")
    );
}

fn url_line(index: u32, text: &str, operation: &str) -> CloudCreateLine {
    line(index, CloudTaskKind::Url, Some(text), None, operation)
}

#[tokio::test]
async fn create_admits_each_line_and_replays_without_resubmitting() {
    let fixture = CloudFixture::new().await;
    let lines = vec![
        url_line(0, "https://example.com/a.bin", "op-a"),
        line(
            1,
            CloudTaskKind::Magnet,
            Some("magnet:?xt=urn:btih:ok"),
            None,
            "op-b",
        ),
        url_line(2, "https://example.com/reject.bin", "op-c"),
    ];
    let admitted = fixture.create(input("req-1", lines.clone())).await.unwrap();
    assert_eq!(admitted.len(), 3);
    assert_eq!(admitted[0].operation_id.0, "op-a");
    assert_eq!(
        admitted[0].task_id.as_ref().map(|task| task.0.as_str()),
        Some("task-1")
    );
    assert_eq!(admitted[1].operation_id.0, "op-b");
    assert!(admitted[1].task_id.is_some());
    assert_eq!(admitted[2].error, Some(DomainError::InvalidInput));
    assert!(admitted[2].task_id.is_none());
    assert_eq!(fixture.peer.counters().0, 3);
    assert!(!row_has_secret(
        fixture.row("op-a").as_ref().unwrap(),
        "https://"
    ));
    assert_eq!(fixture.row("op-a").unwrap().remote_ids, ["task-1"]);
    assert_eq!(
        fixture.row("op-c").unwrap().status,
        mypikpak_core::ledger::SubmissionStatus::Failed
    );

    let replay = fixture.create(input("req-1", lines)).await.unwrap();
    assert_eq!(
        replay[0].task_id.as_ref().map(|task| task.0.as_str()),
        Some("task-1")
    );
    assert_eq!(replay[2].error, Some(DomainError::OutcomeUnknown));
    assert_eq!(fixture.peer.counters().0, 3, "replay must not resubmit");

    let conflict = fixture
        .create(input(
            "req-1",
            vec![url_line(0, "https://example.com/changed", "op-a")],
        ))
        .await;
    assert_eq!(conflict.err(), Some(DomainError::RequestConflict));
    assert_eq!(fixture.peer.counters().0, 3);
}

#[tokio::test]
async fn lost_receipts_become_outcome_unknown_and_are_projected_as_pending() {
    let fixture = CloudFixture::new().await;
    fixture.peer.state.lock().unwrap().lost_create_after_effect = true;
    let admitted = fixture
        .create(input(
            "req-lost",
            vec![url_line(0, "https://example.com/a.bin", "op-lost")],
        ))
        .await
        .unwrap();
    assert!(admitted[0].task_id.is_none());
    assert_eq!(admitted[0].error, Some(DomainError::OutcomeUnknown));
    let row = fixture.row("op-lost").unwrap();
    assert_eq!(
        row.status,
        mypikpak_core::ledger::SubmissionStatus::OutcomeUnknown
    );
    assert_eq!(row.attempts, 0);
    let listing = fixture
        .service
        .list_tasks(&fixture.sid, None)
        .await
        .unwrap();
    assert_eq!(listing.pending.len(), 1);
    assert_eq!(listing.pending[0].line_index, 0);
    assert_eq!(listing.pending[0].operation_id.0, "op-lost");
    assert_eq!(listing.tasks.len(), 1);
    assert_eq!(listing.tasks[0].state, CloudTaskState::Queued);
}

#[tokio::test]
async fn validation_and_capability_gates_run_before_any_provider_call() {
    let fixture = CloudFixture::new().await;

    let empty = fixture.create(input("req-empty", Vec::new())).await;
    assert_eq!(empty.err(), Some(DomainError::InvalidInput));

    let duplicate_index = fixture
        .create(input(
            "req-index",
            vec![
                url_line(0, "https://example.com/a", "op-1"),
                url_line(0, "https://example.com/b", "op-2"),
            ],
        ))
        .await;
    assert_eq!(duplicate_index.err(), Some(DomainError::InvalidInput));

    let torrent_with_text = fixture
        .create(input(
            "req-torrent",
            vec![line(
                0,
                CloudTaskKind::Torrent,
                Some("https://not-allowed"),
                Some("x.torrent"),
                "op-3",
            )],
        ))
        .await;
    assert_eq!(torrent_with_text.err(), Some(DomainError::InvalidInput));

    let torrent_never_sent = fixture
        .create(input(
            "req-torrent-direct",
            vec![line(
                0,
                CloudTaskKind::Torrent,
                None,
                Some("x.torrent"),
                "op-3b",
            )],
        ))
        .await;
    assert_eq!(torrent_never_sent.err(), Some(DomainError::InvalidInput));

    let control = fixture
        .create(input(
            "req-control",
            vec![url_line(0, "https://example.com/\u{1}", "op-4")],
        ))
        .await;
    assert_eq!(control.err(), Some(DomainError::InvalidInput));

    let too_many: Vec<_> = (0..65)
        .map(|index| {
            url_line(
                index,
                "https://example.com/item",
                &format!("op-many-{index}"),
            )
        })
        .collect();
    let capped = fixture
        .create(CloudCreateInput {
            request_id: "req-many".into(),
            target_folder_id: None,
            lines: too_many,
        })
        .await;
    assert_eq!(capped.err(), Some(DomainError::InvalidInput));
    assert_eq!(
        fixture.peer.counters().0,
        0,
        "rejected input never reaches the provider"
    );

    let bad_cursor = fixture
        .service
        .list_tasks(&fixture.sid, Some("bad\ncursor"))
        .await;
    assert_eq!(bad_cursor.err(), Some(DomainError::InvalidInput));
    assert_eq!(fixture.peer.counters().1, 0);

    let disabled = CloudFixture::build(false, true, true, TestClock::manual()).await;
    let gated = disabled
        .create(input(
            "req-gated",
            vec![url_line(0, "https://example.com/a", "op-gated")],
        ))
        .await;
    assert_eq!(gated.err(), Some(DomainError::UnsupportedCapability));
    assert_eq!(
        disabled.service.list_tasks(&disabled.sid, None).await.err(),
        Some(DomainError::UnsupportedCapability)
    );
    assert_eq!(disabled.peer.counters(), (0, 0, 0, 0, 0));
    assert_eq!(
        disabled
            .service
            .remove_task(&disabled.sid, &CloudTaskId("task-1".into()), false)
            .await
            .err(),
        Some(DomainError::UnsupportedCapability)
    );

    let stale = fixture
        .service
        .create_tasks(
            "missing-session",
            input("req-x", vec![url_line(0, "https://a", "op-x")]),
        )
        .await;
    assert_eq!(stale.err(), Some(DomainError::SessionChanged));
    fixture.logout().await;
    assert_eq!(
        fixture
            .service
            .create_tasks(
                &fixture.sid,
                input("req-y", vec![url_line(0, "https://a", "op-y")])
            )
            .await
            .err(),
        Some(DomainError::SessionChanged)
    );
    assert_eq!(fixture.peer.counters().0, 0);
}

#[tokio::test]
async fn remove_deletes_the_record_only_and_surfaces_failures() {
    let fixture = CloudFixture::new().await;
    fixture.peer.state.lock().unwrap().tasks = vec![task("t1", CloudTaskState::Queued, 0, 1024)];
    fixture
        .service
        .remove_task(&fixture.sid, &CloudTaskId("t1".into()), false)
        .await
        .unwrap();
    assert_eq!(fixture.peer.counters().4, 1);
    assert!(fixture.peer.state.lock().unwrap().tasks.is_empty());
    assert_eq!(
        fixture
            .service
            .remove_task(&fixture.sid, &CloudTaskId("t1".into()), false)
            .await
            .err(),
        Some(DomainError::TaskNotFound)
    );

    fixture.peer.state.lock().unwrap().tasks = vec![task("t2", CloudTaskState::Queued, 0, 1024)];
    fixture.peer.state.lock().unwrap().remove_error = Some(DomainError::NetworkFailed);
    assert_eq!(
        fixture
            .service
            .remove_task(&fixture.sid, &CloudTaskId("t2".into()), false)
            .await
            .err(),
        Some(DomainError::NetworkFailed)
    );
    assert_eq!(fixture.peer.state.lock().unwrap().tasks.len(), 1);
    assert_eq!(
        fixture
            .service
            .remove_task(&fixture.sid, &CloudTaskId("bad\nid".into()), false)
            .await
            .err(),
        Some(DomainError::InvalidInput)
    );
}

#[tokio::test]
async fn bub2c_remove_forwards_delete_files() {
    // BUB-2c: the service passes the caller's「同时删除云盘文件」choice to the
    // port unchanged, and only the default keeps the record-only behaviour.
    let fixture = CloudFixture::new().await;
    fixture.peer.state.lock().unwrap().tasks = vec![
        task("t1", CloudTaskState::Queued, 0, 1024),
        task("t2", CloudTaskState::Running, 0, 1024),
    ];
    fixture
        .service
        .remove_task(&fixture.sid, &CloudTaskId("t1".into()), true)
        .await
        .unwrap();
    fixture
        .service
        .remove_task(&fixture.sid, &CloudTaskId("t2".into()), false)
        .await
        .unwrap();
    assert_eq!(
        fixture.peer.remove_records(),
        vec![("t1".to_owned(), true), ("t2".to_owned(), false)]
    );
}

#[tokio::test]
async fn bub2d_clear_forwards_delete_files_and_projects_the_scope() {
    // BUB-2d: CLD-07 runs under `cloud.task.remove`, forwards `delete_files`
    // and drops the cleared tasks from the pushed snapshot projection.
    let fixture = CloudFixture::new().await;
    fixture.peer.state.lock().unwrap().tasks = vec![
        task("a", CloudTaskState::Queued, 0, 1024),
        task("b", CloudTaskState::Completed, 1000, 1024),
    ];
    let mut events = fixture.subscribe().await;
    let cleared = fixture
        .service
        .clear_tasks(&fixture.sid, CloudClearScope::All, true)
        .await
        .unwrap();
    assert_eq!(cleared, 2);
    let records = fixture.peer.clear_records();
    assert_eq!(records.len(), 1);
    assert_eq!(records[0].0.len(), 4);
    assert!(records[0].0.contains(&"PHASE_TYPE_COMPLETE".to_owned()));
    assert!(records[0].1);
    assert!(fixture.peer.state.lock().unwrap().tasks.is_empty());
    let snapshot = next_snapshot(&mut events).await;
    assert!(snapshot.active.is_empty());
    assert_eq!(snapshot.completed_count, 0);
    assert_eq!(snapshot.failed_count, 0);
}

#[tokio::test]
async fn bub2d_clear_requires_the_remove_capability() {
    // The clear rides the existing `cloud.task.remove` gate, so a wiring
    // without it reaches no provider call at all.
    let disabled = CloudFixture::build(false, true, true, TestClock::manual()).await;
    assert_eq!(
        disabled
            .service
            .clear_tasks(&disabled.sid, CloudClearScope::Active, false)
            .await
            .err(),
        Some(DomainError::UnsupportedCapability)
    );
    assert!(disabled.peer.clear_records().is_empty());
}
