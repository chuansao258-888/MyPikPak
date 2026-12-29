#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use mypikpak_desktop::wiring::notifications::{
    MAX_SEEN_TERMINAL_EVENTS, NotificationBridge, notification_copy,
};
use mypikpak_domain::settings::{
    NotificationKind, NotificationPermission, NotificationSummary, NotificationTopic,
    TerminalEvent, TerminalSource,
};
use mypikpak_provider_fake::settings::FakeNotificationPort;
use tokio::{sync::mpsc, task::JoinHandle};

const TRANSFER_TOPICS: &[NotificationTopic] =
    &[NotificationTopic::Upload, NotificationTopic::Download];

fn terminal_event(source: TerminalSource, kind: NotificationKind) -> TerminalEvent {
    TerminalEvent {
        task_id: "task".into(),
        kind,
        files_done: u32::from(kind == NotificationKind::TaskCompleted),
        files_failed: u32::from(kind == NotificationKind::TaskFailed),
        revision: 1,
        source,
    }
}

fn upload_event(index: u32, kind: NotificationKind) -> TerminalEvent {
    TerminalEvent {
        task_id: format!("task-{index}"),
        kind,
        files_done: u32::from(kind == NotificationKind::TaskCompleted),
        files_failed: u32::from(kind == NotificationKind::TaskFailed),
        revision: u64::from(index),
        source: TerminalSource::Upload,
    }
}

fn spawn_transfer_observer(
    bridge: &Arc<NotificationBridge>,
    busy: Arc<AtomicBool>,
) -> (mpsc::UnboundedSender<TerminalEvent>, JoinHandle<()>) {
    let (tx, rx) = mpsc::unbounded_channel();
    let worker = tokio::spawn(
        bridge
            .clone()
            .run(rx, TRANSFER_TOPICS, move || busy.load(Ordering::Relaxed)),
    );
    (tx, worker)
}

async fn settle() {
    for _ in 0..8 {
        tokio::task::yield_now().await;
    }
}

#[test]
fn notif_download_completed_is_silent() {
    assert!(!NotificationBridge::accept_event(&terminal_event(
        TerminalSource::Download,
        NotificationKind::TaskCompleted
    )));
}

#[tokio::test(start_paused = true)]
async fn lc104_no_notification_in_the_foreground() {
    let port = Arc::new(FakeNotificationPort::default());
    let bridge = Arc::new(NotificationBridge::new(port.clone()));
    let busy = Arc::new(AtomicBool::new(false));
    let (tx, worker) = spawn_transfer_observer(&bridge, busy);

    bridge.set_focused(true);
    tx.send(upload_event(1, NotificationKind::TaskCompleted))
        .unwrap();
    settle().await;
    tokio::time::advance(Duration::from_secs(3)).await;
    settle().await;
    assert!(port.delivered().is_empty());
    bridge.set_focused(false);
    tokio::time::advance(Duration::from_secs(3)).await;
    settle().await;
    assert!(port.delivered().is_empty());

    tx.send(upload_event(2, NotificationKind::TaskCompleted))
        .unwrap();
    settle().await;
    tokio::time::advance(Duration::from_secs(1)).await;
    settle().await;
    bridge.set_focused(true);
    tokio::time::advance(Duration::from_secs(2)).await;
    settle().await;
    bridge.set_focused(false);
    tokio::time::advance(Duration::from_secs(3)).await;
    settle().await;
    assert!(port.delivered().is_empty());
    assert_eq!(bridge.seen_len(), 2);
    drop(tx);
    worker.await.unwrap();
}

#[tokio::test(start_paused = true)]
async fn lc104_many_uploads_are_one_notification() {
    let port = Arc::new(FakeNotificationPort::default());
    let bridge = Arc::new(NotificationBridge::new(port.clone()));
    let busy = Arc::new(AtomicBool::new(false));
    let (tx, worker) = spawn_transfer_observer(&bridge, busy);

    for index in 0..12 {
        tx.send(upload_event(index, NotificationKind::TaskCompleted))
            .unwrap();
        settle().await;
        if index < 11 {
            tokio::time::advance(Duration::from_millis(80)).await;
            settle().await;
        }
    }
    tokio::time::advance(Duration::from_secs(1)).await;
    settle().await;
    assert!(port.delivered().is_empty());
    tokio::time::advance(Duration::from_secs(1)).await;
    settle().await;
    assert_eq!(
        port.delivered(),
        vec![NotificationSummary {
            topic: NotificationTopic::Upload,
            done: 12,
            none: 0,
            failed: 0,
        }]
    );
    drop(tx);
    worker.await.unwrap();
}

#[tokio::test(start_paused = true)]
async fn lc104_the_summary_waits_until_nothing_runs() {
    let port = Arc::new(FakeNotificationPort::default());
    let bridge = Arc::new(NotificationBridge::new(port.clone()));
    let busy = Arc::new(AtomicBool::new(true));
    let (tx, worker) = spawn_transfer_observer(&bridge, busy.clone());

    for index in 0..10 {
        let kind = if index < 7 {
            NotificationKind::TaskCompleted
        } else {
            NotificationKind::TaskFailed
        };
        tx.send(upload_event(index, kind)).unwrap();
    }
    settle().await;
    for _ in 0..5 {
        tokio::time::advance(Duration::from_secs(2)).await;
        settle().await;
        assert!(port.delivered().is_empty());
    }
    busy.store(false, Ordering::Relaxed);
    tokio::time::advance(Duration::from_secs(2)).await;
    settle().await;
    assert_eq!(
        port.delivered(),
        vec![NotificationSummary {
            topic: NotificationTopic::Upload,
            done: 7,
            none: 0,
            failed: 3,
        }]
    );
    drop(tx);
    worker.await.unwrap();
}

#[tokio::test(start_paused = true)]
async fn lc104_a_failure_is_counted() {
    let port = Arc::new(FakeNotificationPort::default());
    let bridge = Arc::new(NotificationBridge::new(port.clone()));
    let busy = Arc::new(AtomicBool::new(false));
    let (tx, worker) = spawn_transfer_observer(&bridge, busy);

    for index in 0..12 {
        let kind = if index < 10 {
            NotificationKind::TaskCompleted
        } else {
            NotificationKind::TaskFailed
        };
        tx.send(upload_event(index, kind)).unwrap();
    }
    settle().await;
    tokio::time::advance(Duration::from_secs(2)).await;
    settle().await;
    assert_eq!(
        port.delivered(),
        vec![NotificationSummary {
            topic: NotificationTopic::Upload,
            done: 10,
            none: 0,
            failed: 2,
        }]
    );
    drop(tx);
    worker.await.unwrap();
}

#[test]
fn notif_download_failed_still_notifies() {
    assert!(NotificationBridge::accept_event(&terminal_event(
        TerminalSource::Download,
        NotificationKind::TaskFailed
    )));
}

#[test]
fn notif_upload_and_cloud_completed_unchanged() {
    for source in [TerminalSource::Upload, TerminalSource::Cloud] {
        assert!(NotificationBridge::accept_event(&terminal_event(
            source,
            NotificationKind::TaskCompleted
        )));
    }
}

#[test]
fn notification_bridge_respects_baseline_dedupe_switches_and_permission() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        let port = Arc::new(FakeNotificationPort::default());
        let bridge = NotificationBridge::new(port.clone());

        // Baseline events at subscription are not delivered.
        bridge.record_baseline(&[TerminalEvent {
            task_id: "t-base".to_owned(),
            kind: NotificationKind::TaskCompleted,
            files_done: 1,
            files_failed: 0,
            revision: 1,
            source: TerminalSource::Upload,
        }]);
        assert!(!bridge.collect(TerminalEvent {
            task_id: "t-base".to_owned(),
            kind: NotificationKind::TaskCompleted,
            files_done: 1,
            files_failed: 0,
            revision: 1,
            source: TerminalSource::Upload,
        }));
        assert!(port.delivered().is_empty());

        // New event delivers once; duplicate (task_id, revision) is deduped.
        assert!(bridge.collect(TerminalEvent {
            task_id: "t-1".to_owned(),
            kind: NotificationKind::TaskCompleted,
            files_done: 1,
            files_failed: 0,
            revision: 2,
            source: TerminalSource::Upload,
        }));
        assert!(!bridge.collect(TerminalEvent {
            task_id: "t-1".to_owned(),
            kind: NotificationKind::TaskCompleted,
            files_done: 1,
            files_failed: 0,
            revision: 2,
            source: TerminalSource::Upload,
        }));
        bridge.flush(&[NotificationTopic::Upload]).await;
        assert_eq!(
            port.delivered(),
            vec![NotificationSummary {
                topic: NotificationTopic::Upload,
                done: 1,
                none: 0,
                failed: 0
            }]
        );

        // Switch off -> zero delivery.
        bridge.set_enabled(true, false);
        assert!(bridge.collect(TerminalEvent {
            task_id: "t-2".to_owned(),
            kind: NotificationKind::TaskFailed,
            files_done: 0,
            files_failed: 1,
            revision: 3,
            source: TerminalSource::Upload,
        }));
        bridge.flush(&[NotificationTopic::Upload]).await;
        assert_eq!(
            port.delivered(),
            vec![NotificationSummary {
                topic: NotificationTopic::Upload,
                done: 1,
                none: 0,
                failed: 0
            }]
        );

        // Permission denied -> zero delivery.
        bridge.set_enabled(true, true);
        port.set_permission(NotificationPermission::Denied);
        assert!(bridge.collect(TerminalEvent {
            task_id: "t-3".to_owned(),
            kind: NotificationKind::TaskFailed,
            files_done: 0,
            files_failed: 1,
            revision: 4,
            source: TerminalSource::Upload,
        }));
        bridge.flush(&[NotificationTopic::Upload]).await;
        assert_eq!(
            port.delivered(),
            vec![NotificationSummary {
                topic: NotificationTopic::Upload,
                done: 1,
                none: 0,
                failed: 0
            }]
        );

        // Copy has no filename, path, or account.
        for kind in [
            NotificationKind::TaskCompleted,
            NotificationKind::TaskFailed,
        ] {
            let (title, body) = notification_copy(&NotificationSummary::of(&terminal_event(
                TerminalSource::Upload,
                kind,
            )));
            assert!(!title.is_empty());
            assert!(!body.contains('\\'));
            assert!(!body.contains('/'));
            assert!(!body.contains('@'));
        }
    });
}

#[test]
fn notification_bridge_bounds_seen_ring_and_evicts_oldest_first() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        let port = Arc::new(FakeNotificationPort::default());
        let bridge = NotificationBridge::new(port.clone());

        for i in 0..=MAX_SEEN_TERMINAL_EVENTS {
            assert!(bridge.collect(TerminalEvent {
                task_id: format!("t-{i}"),
                kind: NotificationKind::TaskCompleted,
                files_done: 1,
                files_failed: 0,
                revision: i as u64,
                source: TerminalSource::Upload,
            }));
            bridge.flush(&[NotificationTopic::Upload]).await;
        }
        assert_eq!(bridge.seen_len(), MAX_SEEN_TERMINAL_EVENTS);

        // Newest key is still deduped; oldest key (t-0) was evicted.
        assert!(!bridge.collect(TerminalEvent {
            task_id: format!("t-{MAX_SEEN_TERMINAL_EVENTS}"),
            kind: NotificationKind::TaskCompleted,
            files_done: 1,
            files_failed: 0,
            revision: MAX_SEEN_TERMINAL_EVENTS as u64,
            source: TerminalSource::Upload,
        }));
        assert!(bridge.collect(TerminalEvent {
            task_id: "t-0".to_owned(),
            kind: NotificationKind::TaskCompleted,
            files_done: 1,
            files_failed: 0,
            revision: 0,
            source: TerminalSource::Upload,
        }));
    });
}

#[test]
fn webview_capabilities_grant_no_notification_permissions() {
    for cap_path in ["capabilities/workspace.json", "capabilities/login.json"] {
        let raw = std::fs::read_to_string(cap_path).unwrap();
        assert!(
            !raw.contains("notification"),
            "{cap_path} must not grant notification permissions to webview"
        );
    }
}

#[test]
fn lc104_words_carry_numbers_only() {
    use NotificationTopic::*;
    let rows = [
        (Upload, 2, 0, 0, "上传完成", "2 个文件"),
        (Upload, 2, 0, 3, "上传结束", "2 个完成，3 个失败"),
        (Upload, 0, 0, 3, "上传结束", "3 个失败"),
        (Download, 2, 0, 0, "下载完成", "2 个文件"),
        (Download, 2, 0, 3, "下载结束", "2 个完成，3 个失败"),
        (Download, 0, 0, 3, "下载结束", "3 个失败"),
        (Cloud, 2, 0, 0, "云端任务完成", "2 个任务"),
        (Cloud, 2, 0, 3, "云端任务结束", "2 个完成，3 个失败"),
        (Cloud, 0, 0, 3, "云端任务结束", "3 个失败"),
        (LibraryWrite, 2, 0, 0, "刮削完成", "已写入 2 部"),
        (LibraryWrite, 2, 0, 3, "刮削结束", "2 部已写入，3 部失败"),
        (LibraryWrite, 0, 0, 3, "刮削结束", "3 部失败"),
        (LibrarySubtitle, 2, 0, 0, "字幕", "已找到 2 部"),
        (
            LibrarySubtitle,
            2,
            4,
            3,
            "字幕",
            "已找到 2 部，4 部没有，3 部失败",
        ),
        (LibrarySubtitle, 0, 4, 0, "字幕", "没有找到"),
        (LibrarySubtitle, 0, 0, 3, "字幕", "查找失败"),
        (LibrarySubtitle, 0, 4, 3, "字幕", "4 部没有，3 部失败"),
    ];
    for (topic, done, none, failed, title, body) in rows {
        let actual = notification_copy(&NotificationSummary {
            topic,
            done,
            none,
            failed,
        });
        assert_eq!(actual, (title.to_owned(), body.to_owned()));
        for text in [&actual.0, &actual.1] {
            assert!(!text.contains('/') && !text.contains('\\') && !text.contains('@'));
        }
    }
}

#[test]
fn lc104_switches_hold_for_every_topic() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        let sources = [
            TerminalSource::Upload,
            TerminalSource::Download,
            TerminalSource::Cloud,
            TerminalSource::LibraryWrite {
                written: 2,
                failed: 3,
            },
            TerminalSource::LibrarySubtitle {
                found: 2,
                none: 4,
                failed: 3,
            },
        ];
        for source in sources {
            for (completed, failed) in [(false, true), (true, false), (false, false)] {
                let port = Arc::new(FakeNotificationPort::default());
                let bridge = NotificationBridge::new(port.clone());
                bridge.set_enabled(completed, failed);
                let mut event = terminal_event(source, NotificationKind::TaskFailed);
                event.files_done = 2;
                event.files_failed = 3;
                let topic = NotificationSummary::of(&event).topic;
                assert!(bridge.collect(event));
                bridge.flush(&[topic]).await;
                if completed || failed {
                    let summary = port.delivered()[0];
                    assert_eq!(summary.done, if completed { 2 } else { 0 });
                    assert_eq!(
                        summary.none,
                        if completed && summary.topic == NotificationTopic::LibrarySubtitle {
                            4
                        } else {
                            0
                        }
                    );
                    assert_eq!(summary.failed, if failed { 3 } else { 0 });
                    let (_, body) = notification_copy(&summary);
                    assert_eq!(body.contains('2'), completed);
                    assert_eq!(
                        body.contains('3'),
                        failed && summary.topic != NotificationTopic::LibrarySubtitle
                            || failed && completed
                    );
                } else {
                    assert!(port.delivered().is_empty());
                }
            }
        }
    });
}

#[test]
fn lc124_save_announce_topics_texts_focus_and_switches() {
    use NotificationTopic::*;
    for (topic, done, failed, expected_title, expected_body) in [
        (ShareSave, 1, 0, "转存完成", "已保存 1 项"),
        (ShareSave, 3, 0, "转存完成", "已保存 3 项"),
        (ShareSave, 2, 1, "转存没有成功", "2 项已保存，1 项失败"),
        (ShareSave, 0, 2, "转存没有成功", "2 项失败"),
        (CloudAdd, 1, 0, "已加入云下载", "1 个任务"),
        (CloudAdd, 2, 1, "没有加入云下载", "2 个已加入，1 个失败"),
        (CloudAdd, 0, 1, "没有加入云下载", "1 个失败"),
    ] {
        let (title, body) = notification_copy(&NotificationSummary {
            topic,
            done,
            none: 0,
            failed,
        });
        assert_eq!(title, expected_title);
        assert_eq!(body, expected_body);
    }

    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        // Silent when main window is focused.
        let port = Arc::new(FakeNotificationPort::default());
        let bridge = NotificationBridge::new(port.clone());
        bridge.set_focused(true);
        bridge.announce(ShareSave, 2, 0).await;
        bridge.announce(CloudAdd, 1, 1).await;
        assert!(port.delivered().is_empty());

        // Delivers when unfocused; respects completion/failure switches.
        bridge.set_focused(false);
        bridge.set_enabled(false, true);
        bridge.announce(ShareSave, 2, 0).await;
        assert!(port.delivered().is_empty());
        bridge.announce(ShareSave, 2, 1).await;
        assert_eq!(port.delivered().len(), 1);
        assert_eq!(port.delivered()[0].done, 0);
        assert_eq!(port.delivered()[0].failed, 1);

        bridge.set_enabled(true, false);
        bridge.announce(CloudAdd, 3, 2).await;
        assert_eq!(port.delivered().len(), 2);
        assert_eq!(port.delivered()[1].topic, CloudAdd);
        assert_eq!(port.delivered()[1].done, 3);
        assert_eq!(port.delivered()[1].failed, 0);

        // Non-save topics are ignored by announce.
        bridge.announce(Upload, 5, 0).await;
        assert_eq!(port.delivered().len(), 2);
    });
}
