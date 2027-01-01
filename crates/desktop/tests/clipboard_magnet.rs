#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

use mypikpak_core::settings::PreferenceStore;
use mypikpak_desktop::{
    platform::{
        credentials::FakeCredentialStore,
        magnet_protocol::{default_icon, is_owned_by, open_command},
    },
    wiring::{
        AppState, MAX_PENDING_EXTERNAL_MAGNETS, SearchAssembly, SettingsAssembly,
        settings::InMemoryPreferenceStore,
    },
};
use mypikpak_domain::settings::{
    LoginItemState, PreferenceKey, PreferenceScope, PreferenceValue, SettingsApplyStatus,
};
use mypikpak_provider_fake::auth::Account;
use std::path::{Path, PathBuf};

const T0_MS: i64 = 1_760_000_000_000;
const HASH_A: &str = "a1b2c3d4e5f60718293a4b5c6d7e8f9012345678";
const HASH_B: &str = "b2c3d4e5f6a7b8c9d0e1f2a3b4c5d6e7f8a9b0c1";

fn magnet_text(hash: &str) -> String {
    format!("分享一个资源 magnet:?xt=urn:btih:{hash}&dn=%E7%A4%BA%E4%BE%8B 用完删除")
}

fn state_with_store(
    instance: &str,
    store: Arc<InMemoryPreferenceStore>,
) -> (Arc<AtomicUsize>, AppState) {
    let state = AppState::with_settings_services(
        instance.into(),
        Arc::new(FakeCredentialStore::new(Some(Account::A.credential()))),
        SearchAssembly::new(None, None, None),
        SettingsAssembly {
            store,
            secrets: None,
            login_item: None,
            magnet_protocol: None,
            cli_switch: None,
            notifications: None,
            wallpaper: None,
            proxy_tester: None,
            proxy_consumer: None,
            update_feed: None,
        },
        None,
        None,
    )
    .unwrap();
    let reads = Arc::new(AtomicUsize::new(0));
    let counted = reads.clone();
    state.set_clipboard_share_source(move || {
        counted.fetch_add(1, Ordering::SeqCst);
        Some(magnet_text(HASH_A))
    });
    (reads, state)
}

async fn session_id(state: &AppState) -> String {
    state
        .session
        .restore_or_get_session()
        .await
        .unwrap()
        .session
        .unwrap()
        .session_id
}

fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
}

/// CLIP-2b: preference off performs zero clipboard reads, on reads once.
#[test]
fn clip2b_preference_off_performs_zero_clipboard_reads() {
    let rt = runtime();
    rt.block_on(async {
        let store = Arc::new(InMemoryPreferenceStore::default());
        let (reads, state) = state_with_store("clip2b-off", store.clone());
        let sid = session_id(&state).await;

        // Default on: startup apply keeps focus detection enabled.
        assert!(state.settings.apply_persisted().await.is_empty());
        let hit = state
            .clipboard_magnet_hit("workspace", &sid, T0_MS)
            .expect("default on");
        assert_eq!(hit.fingerprint, HASH_A);
        assert_eq!(hit.display_name, "示例");
        assert_eq!(reads.load(Ordering::SeqCst), 1);

        let status = state
            .settings
            .update(
                &sid,
                PreferenceKey::GeneralClipboardMagnet,
                PreferenceValue::Bool(false),
            )
            .await
            .unwrap();
        assert_eq!(status, SettingsApplyStatus::Applied);

        // Off: no clipboard access at all, even long after the throttle window.
        assert!(
            state
                .clipboard_magnet_hit("workspace", &sid, T0_MS + 3_600_000)
                .is_none()
        );
        assert_eq!(reads.load(Ordering::SeqCst), 1);
        // The manual action obeys the same switch.
        assert!(state.clipboard_magnet_grant("workspace", &sid).is_none());
        assert_eq!(reads.load(Ordering::SeqCst), 1);
    });
}

/// CLIP-2b: a persisted off state is applied before any focus read (restart).
#[test]
fn clip2b_persisted_off_state_is_applied_on_startup() {
    let rt = runtime();
    rt.block_on(async {
        let store = Arc::new(InMemoryPreferenceStore::default());
        store
            .put(
                &PreferenceScope::Device,
                PreferenceKey::GeneralClipboardMagnet,
                &mypikpak_core::settings::StoredPreferenceValue::Bool(false),
                1,
                100,
            )
            .unwrap();
        let (reads, state) = state_with_store("clip2b-restart", store);
        assert!(state.settings.apply_persisted().await.is_empty());
        assert!(
            state
                .clipboard_magnet_hit("workspace", "any", T0_MS)
                .is_none()
        );
        assert_eq!(reads.load(Ordering::SeqCst), 0);
    });
}

/// CLIP-2b: the magnet path has its own throttle, independent of CLIP-1 share.
#[test]
fn clip2b_focus_throttle_reads_at_most_once_per_interval() {
    let rt = runtime();
    rt.block_on(async {
        let store = Arc::new(InMemoryPreferenceStore::default());
        let (reads, state) = state_with_store("clip2b-throttle", store);
        let sid = session_id(&state).await;
        assert!(
            state
                .clipboard_magnet_hit("workspace", &sid, T0_MS)
                .is_some()
        );
        // Alt-tab flicker inside 2 s must not read again.
        assert!(
            state
                .clipboard_magnet_hit("workspace", &sid, T0_MS + 1_999)
                .is_none()
        );
        assert_eq!(reads.load(Ordering::SeqCst), 1);
        assert!(
            state
                .clipboard_magnet_hit("workspace", &sid, T0_MS + 2_000)
                .is_some()
        );
        assert_eq!(reads.load(Ordering::SeqCst), 2);
        // The manual 「读取剪贴板磁力」 button stays unthrottled.
        assert!(state.clipboard_magnet_grant("workspace", &sid).is_some());
        assert_eq!(reads.load(Ordering::SeqCst), 3);
    });
}

/// CLIP-2b: clipboard text without a magnet yields no hit, no grant and no
/// leaked content.
#[test]
fn clip2b_unmatched_text_leaks_nothing() {
    let rt = runtime();
    rt.block_on(async {
        let store = Arc::new(InMemoryPreferenceStore::default());
        let (_reads, state) = state_with_store("clip2b-unmatched", store);
        let sid = session_id(&state).await;
        state.set_clipboard_share_source(|| {
            Some("https://mypikpak.com/s/NOTAMAGNET00000".to_owned())
        });
        assert!(
            state
                .clipboard_magnet_hit("workspace", &sid, T0_MS)
                .is_none()
        );
        state.set_clipboard_share_source(|| Some("magnet:?<not a link>".to_owned()));
        assert!(
            state
                .clipboard_magnet_hit("workspace", &sid, T0_MS + 60_000)
                .is_none()
        );
        // Neither attempt issued a grant: nothing can be resolved.
        assert!(state.resolve_magnet_grant("", "workspace", &sid).is_err());
    });
}

/// CLIP-2b: a hit issues a one-shot grant carrying the exact magnet URI.
#[test]
fn clip2b_hit_issues_grant_consumable_by_create() {
    let rt = runtime();
    rt.block_on(async {
        let store = Arc::new(InMemoryPreferenceStore::default());
        let (_reads, state) = state_with_store("clip2b-grant", store);
        let sid = session_id(&state).await;
        let hit = state
            .clipboard_magnet_hit("workspace", &sid, T0_MS)
            .expect("magnet hit");
        assert!(!hit.grant_id.is_empty());
        let resolved = state
            .resolve_magnet_grant(&hit.grant_id, "workspace", &sid)
            .expect("grant resolves");
        assert_eq!(
            resolved,
            format!("magnet:?xt=urn:btih:{HASH_A}&dn=%E7%A4%BA%E4%BE%8B")
        );
        // Another window or session may not spend this grant.
        assert!(
            state
                .resolve_magnet_grant(&hit.grant_id, "viewer", &sid)
                .is_err()
        );
    });
}

/// CLD-LINK-1d: focus detection issues a typed grant for a non-magnet URL.
#[test]
fn cld_link_1d_focus_hit_issues_url_grant() {
    let rt = runtime();
    rt.block_on(async {
        let state = AppState::with_settings_services(
            "cld-link-1d-ftp".into(),
            Arc::new(FakeCredentialStore::new(Some(Account::A.credential()))),
            SearchAssembly::new(None, None, None),
            SettingsAssembly {
                store: Arc::new(InMemoryPreferenceStore::default()),
                secrets: None,
                login_item: None,
                magnet_protocol: None,
                cli_switch: None,
                notifications: None,
                wallpaper: None,
                proxy_tester: None,
                proxy_consumer: None,
                update_feed: None,
            },
            None,
            None,
        )
        .unwrap();
        state.set_clipboard_share_source(|| Some("ftp://files.example.org/sample.bin".into()));
        let sid = session_id(&state).await;
        let hit = state
            .clipboard_magnet_hit("workspace", &sid, T0_MS)
            .expect("FTP clipboard hit");
        assert_eq!(hit.kind, "ftp");
        assert_eq!(hit.display_name, "files.example.org");
        assert_eq!(
            state
                .resolve_cloud_link_grant(
                    &hit.grant_id,
                    "workspace",
                    &sid,
                    mypikpak_domain::cloud::CloudTaskKind::Url,
                )
                .unwrap(),
            "ftp://files.example.org/sample.bin"
        );
        assert!(
            state
                .resolve_cloud_link_grant(
                    &hit.grant_id,
                    "workspace",
                    &sid,
                    mypikpak_domain::cloud::CloudTaskKind::Magnet,
                )
                .is_err()
        );
    });
}

/// MAG-1b: the pending queue is FIFO and capped; overflow drops the oldest.
#[test]
fn mag1b_pending_queue_is_fifo_and_capped() {
    let rt = runtime();
    rt.block_on(async {
        let store = Arc::new(InMemoryPreferenceStore::default());
        let (_reads, state) = state_with_store("mag1b-queue", store);
        let sid = session_id(&state).await;

        for index in 0..(MAX_PENDING_EXTERNAL_MAGNETS + 3) {
            let hash = format!("{:04x}", 0xa000 + index);
            let padded = format!("{hash:<width$}", hash = hash, width = 40).replace(' ', "0");
            let added = state.queue_external_magnets([&format!("magnet:?xt=urn:btih:{padded}")]);
            assert_eq!(added, 1, "enqueue {index}");
        }

        // The first three were dropped; the remaining eight come out in order.
        let mut fingerprints = Vec::new();
        while let Some(hit) = state.take_pending_magnet("workspace", &sid) {
            fingerprints.push(hit.fingerprint);
        }
        assert_eq!(fingerprints.len(), MAX_PENDING_EXTERNAL_MAGNETS);
        let mut sorted = fingerprints.clone();
        sorted.sort();
        assert_eq!(sorted, fingerprints, "queue must be FIFO");
        assert_eq!(
            fingerprints.first().unwrap(),
            "a003000000000000000000000000000000000000"
        );
        assert!(state.take_pending_magnet("workspace", &sid).is_none());
    });
}

/// MAG-1b: non-magnet argv enqueues nothing; a magnet inside argv is found.
#[test]
fn mag1b_argv_scanning_ignores_non_magnet_arguments() {
    let rt = runtime();
    rt.block_on(async {
        let store = Arc::new(InMemoryPreferenceStore::default());
        let (_reads, state) = state_with_store("mag1b-argv", store);
        let sid = session_id(&state).await;
        assert_eq!(
            state.queue_external_magnets(["MyPikPak.exe", "--flag", "C:\\tmp\\a.txt"]),
            0
        );
        assert!(state.take_pending_magnet("workspace", &sid).is_none());
        assert_eq!(
            state
                .queue_external_magnets(["MyPikPak.exe", &format!("magnet:?xt=urn:btih:{HASH_B}")]),
            1
        );
        let hit = state.take_pending_magnet("workspace", &sid).unwrap();
        assert_eq!(hit.fingerprint, HASH_B);
    });
}

/// MAG-1c: taking a pending magnet issues a consumable grant and drains it.
#[test]
fn mag1c_take_pending_magnet_issues_grant() {
    let rt = runtime();
    rt.block_on(async {
        let store = Arc::new(InMemoryPreferenceStore::default());
        let (_reads, state) = state_with_store("mag1c-take", store);
        let sid = session_id(&state).await;
        assert_eq!(state.queue_external_magnets([&magnet_text(HASH_A)]), 1);
        let hit = state.take_pending_magnet("workspace", &sid).unwrap();
        assert_eq!(hit.display_name, "示例");
        assert_eq!(
            state
                .resolve_magnet_grant(&hit.grant_id, "workspace", &sid)
                .unwrap(),
            format!("magnet:?xt=urn:btih:{HASH_A}&dn=%E7%A4%BA%E4%BE%8B")
        );
        // The queue is drained: a second take returns nothing and issues nothing.
        assert!(state.take_pending_magnet("workspace", &sid).is_none());
    });
}

/// MAG-1d: the registry command template matches what the installer writes and
/// what the ownership check compares against. Pure string logic only — these
/// tests never touch the host registry.
#[test]
fn mag1d_open_command_template_and_icon() {
    let exe = Path::new("C:\\Program Files\\MyPikPak\\MyPikPak.exe");
    assert_eq!(
        open_command(exe),
        "\"C:\\Program Files\\MyPikPak\\MyPikPak.exe\" \"%1\""
    );
    assert_eq!(
        default_icon(exe),
        "\"C:\\Program Files\\MyPikPak\\MyPikPak.exe\",0"
    );
    // A relative path is absolutized by the caller, never by the formatter.
    assert_eq!(
        open_command(Path::new("MyPikPak.exe")),
        "\"MyPikPak.exe\" \"%1\""
    );
}

/// MAG-1d: ownership is case-insensitive on the whole command, so a renamed
/// casing of the same install directory is still ours and other clients are
/// never deleted.
#[test]
fn mag1d_ownership_matching_is_case_insensitive_and_exact() {
    let ours = open_command(&PathBuf::from("C:\\Program Files\\MyPikPak\\MyPikPak.exe"));
    assert!(is_owned_by(&ours, &ours));
    assert!(is_owned_by(
        "\"c:\\program files\\mypikpak\\mypikpak.exe\" \"%1\"",
        &ours
    ));
    assert!(is_owned_by(&format!("  {ours}  "), &ours));
    assert!(!is_owned_by("\"C:\\Tools\\OtherMagnet.exe\" \"%1\"", &ours));
    assert!(!is_owned_by(
        "\"C:\\Program Files\\MyPikPak\\MyPikPak.exe\"",
        &ours
    ));
}

/// MAG-1e: the desktop state exposes the protocol port through the OS-bound
/// apply path; without a port (tests, non-Windows) the toggle reports OsDenied
/// and stores nothing, mirroring `desktop.launch_at_login`.
#[test]
fn mag1e_magnet_protocol_key_is_os_bound_without_port() {
    let rt = runtime();
    rt.block_on(async {
        let store = Arc::new(InMemoryPreferenceStore::default());
        let (_reads, state) = state_with_store("mag1e-nostate", store.clone());
        let sid = session_id(&state).await;
        let status = state
            .settings
            .update(
                &sid,
                PreferenceKey::DesktopMagnetProtocol,
                PreferenceValue::Bool(true),
            )
            .await
            .unwrap();
        assert_eq!(status, SettingsApplyStatus::OsDenied);
        let snapshot = state.settings.get(&sid).await.unwrap();
        let stored = snapshot
            .entries
            .iter()
            .find(|entry| entry.key == PreferenceKey::DesktopMagnetProtocol)
            .map(|entry| entry.value.clone());
        assert_eq!(stored, Some(PreferenceValue::Bool(false)));
        assert_eq!(
            snapshot.summary.magnet_protocol_state,
            LoginItemState::Unknown
        );
    });
}

/// CLIP-3b: a task preview handle is window-scoped, is a local proxy URL and
/// carries no trace of the provider's signed link.
#[test]
fn clip3b_preview_handle_is_window_scoped_and_link_free() {
    let rt = runtime();
    rt.block_on(async {
        let (_reads, state) = state_with_store(
            "clip3b-preview",
            Arc::new(InMemoryPreferenceStore::default()),
        );
        let sid = session_id(&state).await;
        let link =
            mypikpak_domain::settings::SecretText::new("https://cdn.invalid/thumb.jpg?sig=secret");
        let handle = state
            .thumbnail_handles
            .insert_preview(
                "workspace",
                &sid,
                Account::A.credential().account_scope,
                "cloud-task-1",
                link.clone(),
                mypikpak_core::thumbnails::ThumbnailCancelToken::default(),
            )
            .expect("handle issued");
        let url = mypikpak_desktop::wiring::thumb_handle_url(&handle);
        // Only the local scheme crosses IPC; the signed link never does.
        assert!(!url.contains("invalid"));
        assert!(!url.contains("secret"));
        assert!(url.starts_with(&mypikpak_desktop::wiring::thumb_handle_url("")));

        let uri: tauri::http::Uri = url.parse().unwrap();
        // Another window may not spend this handle.
        let foreign = mypikpak_desktop::thumb_http_response_async(&state, "viewer-1", &uri).await;
        assert_eq!(foreign.status(), 404);
        // Its own window resolves the handle; with no content plane wired the
        // answer is a bare 404, never a redirect to the external link.
        let own = mypikpak_desktop::thumb_http_response_async(&state, "workspace", &uri).await;
        assert_eq!(own.status(), 404);
        let body = String::from_utf8_lossy(own.body());
        assert!(!body.contains("invalid"));
        assert!(!body.contains("secret"));

        // Re-registering the same (window, session, task, link) is stable.
        let again = state
            .thumbnail_handles
            .insert_preview(
                "workspace",
                &sid,
                Account::A.credential().account_scope,
                "cloud-task-1",
                link,
                mypikpak_core::thumbnails::ThumbnailCancelToken::default(),
            )
            .expect("handle issued");
        assert_eq!(again, handle);
    });
}
