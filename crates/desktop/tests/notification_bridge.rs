use std::sync::Arc;

use mypikpak_desktop::wiring::notifications::{
    MAX_SEEN_TERMINAL_EVENTS, NotificationBridge, notification_copy,
};
use mypikpak_domain::settings::{NotificationKind, NotificationPermission, TerminalEvent};
use mypikpak_provider_fake::settings::FakeNotificationPort;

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
            revision: 1,
        }]);
        assert!(
            !bridge
                .handle_event(TerminalEvent {
                    task_id: "t-base".to_owned(),
                    kind: NotificationKind::TaskCompleted,
                    revision: 1,
                })
                .await
        );
        assert!(port.delivered().is_empty());

        // New event delivers once; duplicate (task_id, revision) is deduped.
        assert!(
            bridge
                .handle_event(TerminalEvent {
                    task_id: "t-1".to_owned(),
                    kind: NotificationKind::TaskCompleted,
                    revision: 2,
                })
                .await
        );
        assert!(
            !bridge
                .handle_event(TerminalEvent {
                    task_id: "t-1".to_owned(),
                    kind: NotificationKind::TaskCompleted,
                    revision: 2,
                })
                .await
        );
        assert_eq!(port.delivered(), vec![NotificationKind::TaskCompleted]);

        // Switch off -> zero delivery.
        bridge.set_enabled(true, false);
        assert!(
            !bridge
                .handle_event(TerminalEvent {
                    task_id: "t-2".to_owned(),
                    kind: NotificationKind::TaskFailed,
                    revision: 3,
                })
                .await
        );
        assert_eq!(port.delivered(), vec![NotificationKind::TaskCompleted]);

        // Permission denied -> zero delivery.
        bridge.set_enabled(true, true);
        port.set_permission(NotificationPermission::Denied);
        assert!(
            !bridge
                .handle_event(TerminalEvent {
                    task_id: "t-3".to_owned(),
                    kind: NotificationKind::TaskFailed,
                    revision: 4,
                })
                .await
        );
        assert_eq!(port.delivered(), vec![NotificationKind::TaskCompleted]);

        // Copy has no filename, path, or account.
        for kind in [
            NotificationKind::TaskCompleted,
            NotificationKind::TaskFailed,
        ] {
            let (title, body) = notification_copy(kind);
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
            assert!(
                bridge
                    .handle_event(TerminalEvent {
                        task_id: format!("t-{i}"),
                        kind: NotificationKind::TaskCompleted,
                        revision: i as u64,
                    })
                    .await
            );
        }
        assert_eq!(bridge.seen_len(), MAX_SEEN_TERMINAL_EVENTS);

        // Newest key is still deduped; oldest key (t-0) was evicted.
        assert!(
            !bridge
                .handle_event(TerminalEvent {
                    task_id: format!("t-{MAX_SEEN_TERMINAL_EVENTS}"),
                    kind: NotificationKind::TaskCompleted,
                    revision: MAX_SEEN_TERMINAL_EVENTS as u64,
                })
                .await
        );
        assert!(
            bridge
                .handle_event(TerminalEvent {
                    task_id: "t-0".to_owned(),
                    kind: NotificationKind::TaskCompleted,
                    revision: 0,
                })
                .await
        );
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
