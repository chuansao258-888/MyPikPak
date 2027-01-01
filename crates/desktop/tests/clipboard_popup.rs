#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, AtomicUsize, Ordering},
};

use mypikpak_core::clipboard::{MainPresence, parse_clipboard_download_links};
use mypikpak_core::settings::PreferenceStore;
use mypikpak_desktop::{
    platform::{
        clock::MonotonicClock,
        credentials::FakeCredentialStore,
        pickers::{FakeDirectoryPicker, FakePick},
        transfer_fs::DisabledFs,
    },
    wiring::{
        AppState, ClipboardMagnetHit, SearchAssembly, SettingsAssembly, TransferAssembly,
        clip_popup::{ClipPopupKind, ClipPopupShare, ClipboardPopupHost},
        settings::InMemoryPreferenceStore,
    },
};
use mypikpak_domain::settings::{PreferenceKey, PreferenceScope, PreferenceValue};
use mypikpak_provider_fake::{
    auth::Account,
    cloud::{CloudScenario, FakeCloud},
    drive::{DriveScenario, FakeDrive},
};

const T0_MS: i64 = 1_760_000_000_000;
const TWELVE_HOURS_MS: i64 = 43_200_000;
const HASH_A: &str = "a1b2c3d4e5f60718293a4b5c6d7e8f9012345678";
const HASH_B: &str = "b2c3d4e5f6a7b8c9d0e1f2a3b4c5d6e7f8a9b0c1";

fn magnet_arg(hash: &str) -> String {
    format!("magnet:?xt=urn:btih:{hash}")
}

fn magnet_links(count: usize) -> String {
    (0..count)
        .map(|index| format!("magnet:?xt=urn:btih:{:040x}", index + 1))
        .collect::<Vec<_>>()
        .join(" ")
}

#[derive(Default)]
struct RecordingHost {
    presence: Mutex<Option<MainPresence>>,
    hits: Mutex<Vec<ClipboardMagnetHit>>,
    open_create: Mutex<Vec<Vec<ClipboardMagnetHit>>>,
    shares: Mutex<Vec<ClipPopupShare>>,
    popups: Mutex<Vec<(String, ClipPopupKind)>>,
    open_labels: Mutex<Vec<String>>,
    updated: Mutex<Vec<String>>,
    closed: Mutex<Vec<String>>,
    workspace_exists: AtomicBool,
    fail_open: AtomicBool,
}

impl RecordingHost {
    fn new(presence: MainPresence) -> Self {
        Self {
            presence: Mutex::new(Some(presence)),
            workspace_exists: AtomicBool::new(true),
            ..Self::default()
        }
    }

    fn set_presence(&self, presence: MainPresence) {
        *self.presence.lock().unwrap() = Some(presence);
    }

    fn set_workspace_exists(&self, exists: bool) {
        self.workspace_exists.store(exists, Ordering::SeqCst);
    }

    fn set_fail_open(&self, fail: bool) {
        self.fail_open.store(fail, Ordering::SeqCst);
    }

    fn hits(&self) -> Vec<ClipboardMagnetHit> {
        self.hits.lock().unwrap().clone()
    }

    fn popups(&self) -> Vec<(String, ClipPopupKind)> {
        self.popups.lock().unwrap().clone()
    }

    fn open_creates(&self) -> Vec<Vec<ClipboardMagnetHit>> {
        self.open_create.lock().unwrap().clone()
    }

    fn shares(&self) -> Vec<ClipPopupShare> {
        self.shares.lock().unwrap().clone()
    }

    fn open_labels(&self) -> Vec<String> {
        self.open_labels.lock().unwrap().clone()
    }

    fn updated(&self) -> Vec<String> {
        self.updated.lock().unwrap().clone()
    }

    fn closed(&self) -> Vec<String> {
        self.closed.lock().unwrap().clone()
    }

    /// The user closed a popup window (the real host's Destroyed handler also
    /// forgets the payload; `forget_clip_popup` does that half in tests).
    fn simulate_user_close(&self, label: &str) {
        self.open_labels
            .lock()
            .unwrap()
            .retain(|open| open != label);
    }
}

impl ClipboardPopupHost for RecordingHost {
    fn main_presence(&self) -> Option<MainPresence> {
        *self.presence.lock().unwrap()
    }

    fn workspace_window_exists(&self) -> bool {
        self.workspace_exists.load(Ordering::SeqCst)
    }

    fn emit_link_hit(&self, hit: ClipboardMagnetHit) {
        self.hits.lock().unwrap().push(hit);
    }

    fn emit_open_create(&self, hits: Vec<ClipboardMagnetHit>) {
        self.open_create.lock().unwrap().push(hits);
    }

    fn emit_share_hit(&self, share: ClipPopupShare) {
        self.shares.lock().unwrap().push(share);
    }

    fn open_popup(&self, label: String, kind: ClipPopupKind) -> bool {
        if self.fail_open.load(Ordering::SeqCst) {
            return false;
        }
        self.popups.lock().unwrap().push((label.clone(), kind));
        self.open_labels.lock().unwrap().push(label);
        true
    }

    fn popup_exists(&self, label: &str) -> bool {
        self.open_labels
            .lock()
            .unwrap()
            .iter()
            .any(|open| open == label)
    }

    fn notify_payload_updated(&self, label: &str) {
        self.updated.lock().unwrap().push(label.to_owned());
    }

    fn close_popup(&self, label: &str) {
        self.closed.lock().unwrap().push(label.to_owned());
        self.open_labels
            .lock()
            .unwrap()
            .retain(|open| open != label);
    }
}

const FOCUSED: MainPresence = MainPresence {
    visible: true,
    minimized: false,
    focused: true,
};

const MINIMIZED: MainPresence = MainPresence {
    visible: true,
    minimized: true,
    focused: false,
};

const HIDDEN: MainPresence = MainPresence {
    visible: false,
    minimized: false,
    focused: false,
};

fn state(
    instance: &str,
    store: Arc<InMemoryPreferenceStore>,
    text: String,
) -> (Arc<AtomicUsize>, AppState, Arc<RecordingHost>) {
    state_with_credentials(instance, store, text, true)
}

fn state_with_credentials(
    instance: &str,
    store: Arc<InMemoryPreferenceStore>,
    text: String,
    logged_in: bool,
) -> (Arc<AtomicUsize>, AppState, Arc<RecordingHost>) {
    let credential = if logged_in {
        Some(Account::A.credential())
    } else {
        None
    };
    let state = AppState::with_settings_services(
        instance.into(),
        Arc::new(FakeCredentialStore::new(credential)),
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
        Some(text.clone())
    });
    let host = Arc::new(RecordingHost::new(MINIMIZED));
    state.set_clip_popup_host(host.clone());
    (reads, state, host)
}

fn cloud_state(instance: &str, attach_host: bool) -> (AppState, Arc<RecordingHost>) {
    let state = AppState::with_cloud_services(
        instance.into(),
        Arc::new(mypikpak_provider_fake::auth::FakeAuth::default()),
        Arc::new(FakeCredentialStore::new(Some(Account::A.credential()))),
        Arc::new(FakeDrive::new(DriveScenario::Normal)),
        TransferAssembly {
            remote: None,
            store: None,
            ledger: None,
            fs: Arc::new(DisabledFs),
            clock: Arc::new(MonotonicClock::new()),
            picker: Arc::new(FakeDirectoryPicker::new(FakePick::Cancel)),
            default_directory: None,
        },
        Some(Arc::new(FakeCloud::new(CloudScenario::Normal))),
        None,
        SearchAssembly::new(None, None, None),
    )
    .unwrap();
    let host = Arc::new(RecordingHost::new(HIDDEN));
    if attach_host {
        state.set_clip_popup_host(host.clone());
    }
    (state, host)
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

/// R-CLD1b: the listener is always registered, but with the switch off the
/// entry point performs zero clipboard reads and opens nothing.
#[test]
fn cld_pop_listener_registers_only_when_enabled() {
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
        // LC-115 R1: either switch keeps the listener active, so disable both
        // to verify zero reads when monitoring is off.
        store
            .put(
                &PreferenceScope::Device,
                PreferenceKey::GeneralClipboardShare,
                &mypikpak_core::settings::StoredPreferenceValue::Bool(false),
                1,
                100,
            )
            .unwrap();
        let (reads, state, host) = state("cld-pop-off", store, magnet_links(1));
        assert!(state.settings.apply_persisted().await.is_empty());
        state.on_clipboard_update(T0_MS).await;
        state.on_clipboard_update(T0_MS + 1_000).await;
        assert_eq!(reads.load(Ordering::SeqCst), 0);
        assert!(host.popups().is_empty());
        assert!(host.hits().is_empty());
    });
}

/// R-CLD1b: toggling the switch at runtime takes effect on the next change.
#[test]
fn cld_pop_toggle_on_at_runtime_takes_effect() {
    let rt = runtime();
    rt.block_on(async {
        let store = Arc::new(InMemoryPreferenceStore::default());
        let (reads, state, host) = state("cld-pop-toggle", store, magnet_links(1));
        let sid = session_id(&state).await;
        state
            .settings
            .update(
                &sid,
                PreferenceKey::GeneralClipboardMagnet,
                PreferenceValue::Bool(false),
            )
            .await
            .unwrap();
        // LC-115 R1: disable the share switch too so both switches are off.
        state
            .settings
            .update(
                &sid,
                PreferenceKey::GeneralClipboardShare,
                PreferenceValue::Bool(false),
            )
            .await
            .unwrap();
        state.on_clipboard_update(T0_MS).await;
        assert_eq!(reads.load(Ordering::SeqCst), 0);
        assert!(host.popups().is_empty());

        state
            .settings
            .update(
                &sid,
                PreferenceKey::GeneralClipboardMagnet,
                PreferenceValue::Bool(true),
            )
            .await
            .unwrap();
        state.on_clipboard_update(T0_MS + 1_000).await;
        assert_eq!(reads.load(Ordering::SeqCst), 1);
        assert_eq!(host.popups().len(), 1);
    });
}

/// R-CLD1b: no committed session means no popup and no clipboard read.
#[test]
fn cld_pop_not_logged_in_no_popup() {
    let rt = runtime();
    rt.block_on(async {
        let store = Arc::new(InMemoryPreferenceStore::default());
        let (reads, state, host) =
            state_with_credentials("cld-pop-signed-out", store, magnet_links(1), false);
        host.set_presence(FOCUSED);
        state.on_clipboard_update(T0_MS).await;
        assert_eq!(reads.load(Ordering::SeqCst), 0);
        assert!(host.popups().is_empty());
        assert!(host.hits().is_empty());
    });
}

/// R-CLD1/R-CLD2: the same group is presented once per 12 h.
#[test]
fn cld_pop_dedup_same_links_12h() {
    let rt = runtime();
    rt.block_on(async {
        let store = Arc::new(InMemoryPreferenceStore::default());
        let (reads, state, host) = state("cld-pop-dedup", store, magnet_links(2));
        let _sid = session_id(&state).await;
        state.on_clipboard_update(T0_MS).await;
        assert_eq!(reads.load(Ordering::SeqCst), 1);
        assert_eq!(host.popups().len(), 2);

        state.on_clipboard_update(T0_MS + TWELVE_HOURS_MS - 1).await;
        assert_eq!(
            host.popups().len(),
            2,
            "inside the window must not re-present"
        );

        state.on_clipboard_update(T0_MS + TWELVE_HOURS_MS).await;
        assert_eq!(
            host.popups().len(),
            4,
            "after 12 h the group may present again"
        );
    });
}

/// R-CLD1: the focused-main in-page path uses the same single de-dupe.
#[test]
fn cld_pop_dedup_focused_main() {
    let rt = runtime();
    rt.block_on(async {
        let store = Arc::new(InMemoryPreferenceStore::default());
        let (reads, state, host) = state("cld-pop-dedup-focused", store, magnet_links(1));
        host.set_presence(FOCUSED);
        let _sid = session_id(&state).await;
        state.on_clipboard_update(T0_MS).await;
        assert_eq!(host.hits().len(), 1);
        state.on_clipboard_update(T0_MS + TWELVE_HOURS_MS - 1).await;
        assert_eq!(reads.load(Ordering::SeqCst), 2);
        assert_eq!(host.hits().len(), 1, "same group must not re-prompt");
        state.on_clipboard_update(T0_MS + TWELVE_HOURS_MS).await;
        assert_eq!(host.hits().len(), 2);
    });
}

/// R-CLD1: a visible, focused main window gets the in-page dialog, bound to
/// the workspace label (never a popup).
#[test]
fn cld_pop_focused_main_uses_in_app_dialog() {
    let rt = runtime();
    rt.block_on(async {
        let store = Arc::new(InMemoryPreferenceStore::default());
        let (reads, state, host) = state("cld-pop-focused", store, magnet_links(1));
        host.set_presence(FOCUSED);
        let sid = session_id(&state).await;
        state.on_clipboard_update(T0_MS).await;
        assert_eq!(reads.load(Ordering::SeqCst), 1);
        assert!(host.popups().is_empty());
        let hits = host.hits();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].kind, "magnet");
        let resolved = state
            .resolve_cloud_link_grant(
                &hits[0].grant_id,
                "workspace",
                &sid,
                mypikpak_domain::cloud::CloudTaskKind::Magnet,
            )
            .unwrap();
        assert!(resolved.starts_with("magnet:?"));
        // The same grant is not spendable from an unrelated window.
        assert!(
            state
                .resolve_cloud_link_grant(
                    &hits[0].grant_id,
                    "viewer",
                    &sid,
                    mypikpak_domain::cloud::CloudTaskKind::Magnet,
                )
                .is_err()
        );
    });
}

/// CLD-POP-2 (user「只弹窗」): minimized opens a popup and never restores the
/// main window (the host records only popup opens, no in-page hit).
#[test]
fn cld_pop_minimized_opens_popup_without_restoring_main() {
    let rt = runtime();
    rt.block_on(async {
        let store = Arc::new(InMemoryPreferenceStore::default());
        let (reads, state, host) = state("cld-pop-minimized", store, magnet_links(1));
        host.set_presence(MINIMIZED);
        let sid = session_id(&state).await;
        state.on_clipboard_update(T0_MS).await;
        assert_eq!(reads.load(Ordering::SeqCst), 1);
        assert!(host.hits().is_empty(), "must not raise the main window");
        let popups = host.popups();
        assert_eq!(popups.len(), 1);
        let (label, kind) = &popups[0];
        assert!(label.starts_with("clip-popup-"));
        assert_eq!(*kind, ClipPopupKind::Link);
        let payload = state.clip_popup_payload(label).expect("payload stored");
        assert_eq!(payload.items.len(), 1);
        // The popup-bound grant resolves from the popup label only.
        assert!(
            state
                .resolve_cloud_link_grant(
                    &payload.items[0].grant_id,
                    label,
                    &sid,
                    mypikpak_domain::cloud::CloudTaskKind::Magnet,
                )
                .is_ok()
        );
        assert!(
            state
                .resolve_cloud_link_grant(
                    &payload.items[0].grant_id,
                    "workspace",
                    &sid,
                    mypikpak_domain::cloud::CloudTaskKind::Magnet,
                )
                .is_err()
        );
    });
}

/// R-CLD2: 0 / 1 / 5 / 6 links parse to exactly that many entries.
#[test]
fn cld_pop_parse_links_0_1_5_6() {
    for (count, expected) in [(0usize, 0usize), (1, 1), (5, 5), (6, 6)] {
        assert_eq!(
            parse_clipboard_download_links(&magnet_links(count)).len(),
            expected,
            "count={count}"
        );
    }
    // The same link twice is one entry; order is preserved.
    let duplicated = format!("{} {}", magnet_links(1), magnet_links(1));
    assert_eq!(parse_clipboard_download_links(&duplicated).len(), 1);
}

/// R-CLD2: more than five links collapse into one summary window.
#[test]
fn cld_pop_more_than_five_links_summary_popup() {
    let rt = runtime();
    rt.block_on(async {
        let store = Arc::new(InMemoryPreferenceStore::default());
        let (_reads, state, host) = state("cld-pop-summary", store, magnet_links(6));
        host.set_presence(HIDDEN);
        let _sid = session_id(&state).await;
        state.on_clipboard_update(T0_MS).await;
        let popups = host.popups();
        assert_eq!(popups.len(), 1, "one summary window, not six");
        assert_eq!(popups[0].0, "clip-popup-summary");
        assert_eq!(popups[0].1, ClipPopupKind::Summary);
        let payload = state.clip_popup_payload("clip-popup-summary").unwrap();
        assert!(payload.summary);
        assert_eq!(payload.items.len(), 6);
    });
}

/// F1: a focused main with two or more links preflights the create dialog with
/// every grant (the summary 「在主窗口查看」 event); it never drops links after
/// the first, and >5 groups go to the workspace instead of a summary popup.
#[test]
fn cld_pop_focused_main_multiple_links_reach_workspace() {
    let rt = runtime();
    rt.block_on(async {
        let store = Arc::new(InMemoryPreferenceStore::default());
        let (reads, state, host) = state("cld-pop-focused-multi", store, magnet_links(3));
        host.set_presence(FOCUSED);
        let sid = session_id(&state).await;

        state.on_clipboard_update(T0_MS).await;
        assert_eq!(reads.load(Ordering::SeqCst), 1);
        assert!(
            host.hits().is_empty(),
            "2+ links use the prefilled create dialog, not the single prompt"
        );
        assert!(host.popups().is_empty());
        let batches = host.open_creates();
        assert_eq!(batches.len(), 1);
        assert_eq!(
            batches[0].len(),
            3,
            "every parsed link reaches the workspace"
        );
        for hit in &batches[0] {
            let resolved = state
                .resolve_cloud_link_grant(
                    &hit.grant_id,
                    "workspace",
                    &sid,
                    mypikpak_domain::cloud::CloudTaskKind::Magnet,
                )
                .unwrap();
            assert!(resolved.starts_with("magnet:?"));
        }

        // >5 links under a focused main still go to the workspace, all of them.
        state.set_clipboard_share_source(|| Some(magnet_links(6)));
        state.on_clipboard_update(T0_MS + 1_000).await;
        let batches = host.open_creates();
        assert_eq!(batches.len(), 2);
        assert_eq!(
            batches[1].len(),
            6,
            "the >5 group is not reduced to a popup"
        );
        assert!(host.popups().is_empty());

        // One link keeps the single in-page prompt.
        state.set_clipboard_share_source(|| Some(magnet_links(1)));
        state.on_clipboard_update(T0_MS + 2_000).await;
        assert_eq!(host.hits().len(), 1);
        assert_eq!(host.open_creates().len(), 2);
    });
}

/// F2: the summary window label is fixed, so a second >5 group while it is
/// open replaces the payload and asks that window to reload instead of trying
/// to build a duplicate label.
#[test]
fn cld_pop_second_summary_reuses_window() {
    let rt = runtime();
    rt.block_on(async {
        let store = Arc::new(InMemoryPreferenceStore::default());
        let (_reads, state, host) = state("cld-pop-summary-reuse", store, magnet_links(6));
        host.set_presence(HIDDEN);
        let _sid = session_id(&state).await;

        state.on_clipboard_update(T0_MS).await;
        let popups = host.popups();
        assert_eq!(popups.len(), 1);
        assert_eq!(popups[0].0, "clip-popup-summary");
        assert_eq!(
            state
                .clip_popup_payload("clip-popup-summary")
                .unwrap()
                .items
                .len(),
            6
        );

        state.set_clipboard_share_source(|| Some(magnet_links(7)));
        state.on_clipboard_update(T0_MS + 1_000).await;
        assert_eq!(
            host.popups().len(),
            1,
            "the fixed label is reused, never built twice"
        );
        assert_eq!(host.updated(), vec!["clip-popup-summary".to_owned()]);
        assert_eq!(host.open_labels(), vec!["clip-popup-summary".to_owned()]);
        assert_eq!(
            state
                .clip_popup_payload("clip-popup-summary")
                .unwrap()
                .items
                .len(),
            7,
            "the reused window's payload is replaced"
        );
    });
}

/// F3: per-link popups use increasing sequence labels; closed windows free
/// their slot and a sixth open popup evicts the oldest, so at most five are
/// open at once.
#[test]
fn cld_pop_at_most_five_popups_open() {
    let rt = runtime();
    rt.block_on(async {
        let store = Arc::new(InMemoryPreferenceStore::default());
        let (_reads, state, host) = state("cld-pop-cap", store, magnet_links(5));
        host.set_presence(HIDDEN);
        let _sid = session_id(&state).await;

        state.on_clipboard_update(T0_MS).await;
        let first = host.open_labels();
        assert_eq!(first.len(), 5);
        assert!(host.closed().is_empty());
        let labels: Vec<&str> = first.iter().map(String::as_str).collect();
        assert_eq!(
            labels,
            [
                "clip-popup-0",
                "clip-popup-1",
                "clip-popup-2",
                "clip-popup-3",
                "clip-popup-4"
            ]
        );

        // Three more links: the cap evicts the three oldest before opening.
        state.set_clipboard_share_source(|| Some(magnet_links(3)));
        state.on_clipboard_update(T0_MS + 1_000).await;
        assert_eq!(
            host.closed(),
            vec![
                "clip-popup-0".to_owned(),
                "clip-popup-1".to_owned(),
                "clip-popup-2".to_owned()
            ]
        );
        assert_eq!(
            host.open_labels().len(),
            5,
            "a sixth popup closes the oldest first"
        );
        assert!(state.clip_popup_payload("clip-popup-0").is_none());
        assert!(state.clip_popup_payload("clip-popup-3").is_some());

        // A user-closed popup frees its slot: the next link opens without an
        // eviction.
        state.forget_clip_popup("clip-popup-4");
        host.simulate_user_close("clip-popup-4");
        state.set_clipboard_share_source(|| Some(magnet_links(1)));
        state.on_clipboard_update(T0_MS + 2_000).await;
        assert_eq!(host.closed().len(), 3, "a freed slot is not evicted again");
        let open = host.open_labels();
        assert_eq!(open.len(), 5);
        assert_eq!(open.last().map(String::as_str), Some("clip-popup-8"));
        assert_eq!(
            host.popups()
                .iter()
                .map(|(label, _)| label.as_str())
                .collect::<Vec<_>>(),
            [
                "clip-popup-0",
                "clip-popup-1",
                "clip-popup-2",
                "clip-popup-3",
                "clip-popup-4",
                "clip-popup-5",
                "clip-popup-6",
                "clip-popup-7",
                "clip-popup-8"
            ]
        );
    });
}

/// LNK-1: a browser magnet click with a session opens one popup and never
/// brings the main window forward; a second click is a second request.
#[test]
fn lnk1_click_with_session_opens_popup_and_does_not_activate() {
    let rt = runtime();
    rt.block_on(async {
        let (state, host) = cloud_state("lnk1-session", true);
        assert_eq!(state.queue_external_magnets([magnet_arg(HASH_A)]), 1);
        assert!(
            !state.open_external_magnets().await,
            "the popup opened, so the main window stays put"
        );
        let popups = host.popups();
        assert_eq!(popups.len(), 1);
        let (label, kind) = &popups[0];
        assert_eq!(*kind, ClipPopupKind::Link);
        let payload = state.clip_popup_payload(label).expect("payload stored");
        assert_eq!(payload.items.len(), 1);
        assert_eq!(payload.items[0].fingerprint, HASH_A);
        assert!(host.hits().is_empty(), "no in-page hit for a popup click");

        // No 12 h de-dupe: the same link again opens a second popup.
        assert_eq!(state.queue_external_magnets([magnet_arg(HASH_A)]), 1);
        assert!(!state.open_external_magnets().await);
        assert_eq!(host.popups().len(), 2);
        assert_ne!(host.popups()[0].0, host.popups()[1].0);
    });
}

/// LNK-1: without a session the link stays queued and the main window is activated.
#[test]
fn lnk1_no_session_keeps_link_and_activates() {
    let rt = runtime();
    rt.block_on(async {
        let store = Arc::new(InMemoryPreferenceStore::default());
        let (_, state, host) =
            state_with_credentials("lnk1-no-session", store, String::new(), false);
        assert_eq!(state.queue_external_magnets([magnet_arg(HASH_A)]), 1);
        assert!(state.open_external_magnets().await);
        assert!(host.popups().is_empty());
        assert!(host.hits().is_empty());
        let kept = state
            .take_pending_magnet("workspace", "any")
            .expect("link waits for login");
        assert_eq!(kept.fingerprint, HASH_A);
    });
}

/// LNK-1: without the cloud create capability the link stays queued and the
/// main window is activated.
#[test]
fn lnk1_no_capability_keeps_link_and_activates() {
    let rt = runtime();
    rt.block_on(async {
        let store = Arc::new(InMemoryPreferenceStore::default());
        let (_, state, host) =
            state_with_credentials("lnk1-no-capability", store, String::new(), true);
        let sid = session_id(&state).await;
        assert_eq!(state.queue_external_magnets([magnet_arg(HASH_A)]), 1);
        assert!(state.open_external_magnets().await);
        assert!(host.popups().is_empty());
        let kept = state
            .take_pending_magnet("workspace", &sid)
            .expect("link stays queued");
        assert_eq!(kept.fingerprint, HASH_A);
    });
}

/// LNK-1: without a popup host the link stays queued and the main window is activated.
#[test]
fn lnk1_no_host_keeps_link_and_activates() {
    let rt = runtime();
    rt.block_on(async {
        let (state, host) = cloud_state("lnk1-no-host", false);
        let sid = session_id(&state).await;
        assert_eq!(state.queue_external_magnets([magnet_arg(HASH_A)]), 1);
        assert!(state.open_external_magnets().await);
        assert!(host.popups().is_empty());
        let kept = state
            .take_pending_magnet("workspace", &sid)
            .expect("link stays queued");
        assert_eq!(kept.fingerprint, HASH_A);
    });
}

/// LNK-1/F4: without a workspace window the link stays queued and activates main.
#[test]
fn lnk1_no_workspace_window_keeps_link_and_activates() {
    let rt = runtime();
    rt.block_on(async {
        let (state, host) = cloud_state("lnk1-no-workspace", true);
        host.set_workspace_exists(false);
        let sid = session_id(&state).await;
        assert_eq!(state.queue_external_magnets([magnet_arg(HASH_A)]), 1);
        assert!(state.open_external_magnets().await);
        assert!(host.popups().is_empty());
        let kept = state
            .take_pending_magnet("workspace", &sid)
            .expect("link stays queued");
        assert_eq!(kept.fingerprint, HASH_A);
    });
}

/// LNK-1: a window that cannot be built puts its link back at the front, ends
/// the section and leaves the main window activation path.
#[test]
fn lnk1_failed_window_puts_link_back_and_activates() {
    let rt = runtime();
    rt.block_on(async {
        let (state, host) = cloud_state("lnk1-fail-window", true);
        let sid = session_id(&state).await;
        host.set_fail_open(true);
        assert_eq!(state.queue_external_magnets([magnet_arg(HASH_A)]), 1);
        assert_eq!(state.queue_external_magnets([magnet_arg(HASH_B)]), 1);
        assert!(state.open_external_magnets().await);
        assert!(host.popups().is_empty());
        let first = state.take_pending_magnet("workspace", &sid).unwrap();
        let second = state.take_pending_magnet("workspace", &sid).unwrap();
        assert_eq!(
            first.fingerprint, HASH_A,
            "the failed link returns to the front"
        );
        assert_eq!(second.fingerprint, HASH_B);

        // Once the host can build again the next section opens both.
        host.set_fail_open(false);
        assert_eq!(state.queue_external_magnets([magnet_arg(HASH_A)]), 1);
        assert_eq!(state.queue_external_magnets([magnet_arg(HASH_B)]), 1);
        assert!(!state.open_external_magnets().await);
        assert_eq!(host.popups().len(), 2);
    });
}

/// LNK-1/F3: the sixth popup closes the oldest, the same cap as a copied link.
#[test]
fn lnk1_sixth_popup_closes_the_oldest() {
    let rt = runtime();
    rt.block_on(async {
        let (state, host) = cloud_state("lnk1-six", true);
        for index in 0..6 {
            let hash = format!("{:040x}", index + 101);
            assert_eq!(state.queue_external_magnets([magnet_arg(&hash)]), 1);
            let _ = state.open_external_magnets().await;
        }
        assert_eq!(host.popups().len(), 6);
        assert_eq!(host.closed(), vec!["clip-popup-0".to_owned()]);
        assert_eq!(host.open_labels().len(), 5);
        assert!(state.clip_popup_payload("clip-popup-0").is_none());
        assert!(state.clip_popup_payload("clip-popup-5").is_some());
    });
}

/// LNK-1: two sections racing each other never lose or double a queued link.
#[test]
fn lnk1_concurrent_sections_open_each_link_once() {
    let rt = runtime();
    rt.block_on(async {
        let (state, host) = cloud_state("lnk1-concurrent", true);
        assert_eq!(state.queue_external_magnets([magnet_arg(HASH_A)]), 1);
        assert_eq!(state.queue_external_magnets([magnet_arg(HASH_B)]), 1);
        let (first, second) =
            tokio::join!(state.open_external_magnets(), state.open_external_magnets());
        assert!(!first && !second, "no link is left for the main window");
        assert_eq!(host.popups().len(), 2);
        let mut fingerprints: Vec<String> = host
            .open_labels()
            .iter()
            .map(|label| {
                state.clip_popup_payload(label).unwrap().items[0]
                    .fingerprint
                    .clone()
            })
            .collect();
        fingerprints.sort();
        let mut expected = vec![HASH_A.to_owned(), HASH_B.to_owned()];
        expected.sort();
        assert_eq!(fingerprints, expected);
    });
}

/// F4: the single-instance callback must not panic before AppState is managed.
#[test]
fn lnk1_second_instance_without_managed_state_does_not_panic() {
    let app = tauri::test::mock_app();
    mypikpak_desktop::on_second_instance(app.handle(), [magnet_arg(HASH_A)]);
}

/// LC-9: the leftover link is the workspace's business; no viewer hears of it.
#[test]
fn external_magnet_notice_reaches_the_workspace_only() {
    use tauri::{Listener, Manager, WebviewWindowBuilder};
    let app = tauri::test::mock_app();
    // No popup host: the link is left over and falls back to the workspace.
    let (state, _host) = cloud_state("lc9-magnet", false);
    app.manage(state);
    let (heard, received) = std::sync::mpsc::channel();
    for label in ["workspace", "viewer-1"] {
        let heard = heard.clone();
        WebviewWindowBuilder::new(&app, label, Default::default())
            .build()
            .unwrap()
            .listen("external_magnet_received", move |_| {
                heard.send(label).unwrap();
            });
    }
    mypikpak_desktop::on_second_instance(app.handle(), [magnet_arg(HASH_A)]);
    let mut windows = vec![
        received
            .recv_timeout(std::time::Duration::from_secs(5))
            .expect("the workspace is told about the leftover link"),
    ];
    while let Ok(label) = received.recv_timeout(std::time::Duration::from_millis(200)) {
        windows.push(label);
    }
    assert_eq!(windows, ["workspace"]);
}

const SHARE_CODE_A: &str = "QW8Er9Ty7U1i3O5p9A2s";
const SHARE_PASS_A: &str = "k7f2";
const SHARE_TEXT_A: &str = "https://mypikpak.com/s/QW8Er9Ty7U1i3O5p9A2s\nk7f2";

#[test]
fn lc115_a_copied_share_opens_a_small_window() {
    let rt = runtime();
    rt.block_on(async {
        let store = Arc::new(InMemoryPreferenceStore::default());
        let (reads, state, host) = state("lc115-share-popup", store, SHARE_TEXT_A.to_owned());
        host.set_presence(MINIMIZED);
        let sid = session_id(&state).await;
        state.on_clipboard_update(T0_MS).await;
        assert_eq!(reads.load(Ordering::SeqCst), 1);
        assert!(host.shares().is_empty());
        assert!(host.hits().is_empty());
        let popups = host.popups();
        assert_eq!(popups.len(), 1);
        let (label, kind) = &popups[0];
        assert!(label.starts_with("clip-popup-"));
        assert_eq!(*kind, ClipPopupKind::Share);
        let payload = state.clip_popup_payload(label).expect("share payload");
        assert!(payload.items.is_empty());
        let share = payload.share.expect("share grant present");
        assert!(share.has_passcode);
        let resolved = state
            .resolve_clip_share(&share.grant_id, label, &sid)
            .unwrap();
        assert_eq!(resolved.share_code, SHARE_CODE_A);
        assert_eq!(resolved.passcode.as_deref(), Some(SHARE_PASS_A));

        // Same share inside the 12 h window is deduped even with different text.
        state.set_clipboard_share_source(|| Some(format!("https://mypikpak.com/s/{SHARE_CODE_A}")));
        state.on_clipboard_update(T0_MS + 1_000).await;
        assert_eq!(host.popups().len(), 1);
    });
}

#[test]
fn lc115_the_front_window_gets_the_share_event() {
    let rt = runtime();
    rt.block_on(async {
        let store = Arc::new(InMemoryPreferenceStore::default());
        let (reads, state, host) = state("lc115-share-front", store, SHARE_TEXT_A.to_owned());
        host.set_presence(FOCUSED);
        let sid = session_id(&state).await;
        state.on_clipboard_update(T0_MS).await;
        assert_eq!(reads.load(Ordering::SeqCst), 1);
        assert!(host.popups().is_empty());
        let shares = host.shares();
        assert_eq!(shares.len(), 1);
        assert!(shares[0].has_passcode);
        let resolved = state
            .resolve_clip_share(&shares[0].grant_id, "workspace", &sid)
            .unwrap();
        assert_eq!(resolved.share_code, SHARE_CODE_A);
        assert_eq!(resolved.passcode.as_deref(), Some(SHARE_PASS_A));
    });
}

#[test]
fn lc115_links_come_before_shares_and_the_text_is_read_once() {
    let rt = runtime();
    rt.block_on(async {
        let store = Arc::new(InMemoryPreferenceStore::default());
        let combined = format!("{}\n{}", magnet_arg(HASH_A), SHARE_TEXT_A);
        let (reads, state, host) = state("lc115-links-first", store, combined);
        host.set_presence(FOCUSED);
        let _sid = session_id(&state).await;
        state.on_clipboard_update(T0_MS).await;
        assert_eq!(reads.load(Ordering::SeqCst), 1, "clipboard is read once");
        assert_eq!(host.hits().len(), 1, "link hit wins");
        assert!(
            host.shares().is_empty(),
            "share is skipped when a link matched"
        );
    });
}

#[test]
fn lc115_each_switch_works_alone() {
    let rt = runtime();
    rt.block_on(async {
        let combined = format!("{}\n{}", magnet_arg(HASH_A), SHARE_TEXT_A);
        // Only shares on: magnet ignored, share emitted.
        let store = Arc::new(InMemoryPreferenceStore::default());
        let (reads, app_state, host) = state("lc115-only-share", store, combined.clone());
        host.set_presence(FOCUSED);
        let sid = session_id(&app_state).await;
        app_state
            .settings
            .update(
                &sid,
                PreferenceKey::GeneralClipboardMagnet,
                PreferenceValue::Bool(false),
            )
            .await
            .unwrap();
        app_state.on_clipboard_update(T0_MS).await;
        assert_eq!(reads.load(Ordering::SeqCst), 1);
        assert!(host.hits().is_empty());
        assert_eq!(host.shares().len(), 1);

        // Only links on: share ignored, link emitted.
        let store2 = Arc::new(InMemoryPreferenceStore::default());
        let (reads2, state2, host2) = state("lc115-only-link", store2, SHARE_TEXT_A.to_owned());
        host2.set_presence(FOCUSED);
        let sid2 = session_id(&state2).await;
        state2
            .settings
            .update(
                &sid2,
                PreferenceKey::GeneralClipboardShare,
                PreferenceValue::Bool(false),
            )
            .await
            .unwrap();
        state2.on_clipboard_update(T0_MS).await;
        assert_eq!(reads2.load(Ordering::SeqCst), 1);
        assert!(host2.shares().is_empty());
        assert!(host2.popups().is_empty());
    });
}

#[test]
fn lc115_the_focus_read_skips_what_the_listener_saw() {
    let rt = runtime();
    rt.block_on(async {
        let store = Arc::new(InMemoryPreferenceStore::default());
        let (reads, state, host) = state("lc115-focus-skip", store, SHARE_TEXT_A.to_owned());
        let seq = Arc::new(std::sync::atomic::AtomicU32::new(42));
        let seq_src = seq.clone();
        state.set_clipboard_sequence_source(move || Some(seq_src.load(Ordering::SeqCst)));
        host.set_presence(FOCUSED);
        let _sid = session_id(&state).await;

        state.on_clipboard_update(T0_MS).await;
        assert_eq!(reads.load(Ordering::SeqCst), 1);
        assert_eq!(host.shares().len(), 1);

        // Same sequence number: focus read must skip without reading again.
        assert!(state.clipboard_share_hit(T0_MS + 10_000).is_none());
        assert_eq!(reads.load(Ordering::SeqCst), 1);

        // Next sequence number is read normally by focus read.
        seq.store(43, Ordering::SeqCst);
        assert!(state.clipboard_share_hit(T0_MS + 20_000).is_some());
        assert_eq!(reads.load(Ordering::SeqCst), 2);
    });
}

#[test]
fn lc115_own_copies_are_silent() {
    let rt = runtime();
    rt.block_on(async {
        let store = Arc::new(InMemoryPreferenceStore::default());
        let (reads, state, host) = state("lc115-own-copy", store, SHARE_TEXT_A.to_owned());
        let seq = Arc::new(std::sync::atomic::AtomicU32::new(77));
        let seq_src = seq.clone();
        state.set_clipboard_sequence_source(move || Some(seq_src.load(Ordering::SeqCst)));
        host.set_presence(FOCUSED);
        let sid = session_id(&state).await;

        state.record_own_clipboard_write();
        state.on_clipboard_update(T0_MS).await;
        assert!(state.clipboard_share_hit(T0_MS + 10_000).is_none());
        assert!(
            state
                .clipboard_magnet_hit("workspace", &sid, T0_MS + 10_000)
                .is_none()
        );
        assert_eq!(reads.load(Ordering::SeqCst), 0);
        assert!(host.shares().is_empty());
        assert!(host.popups().is_empty());

        // A new external copy moves the sequence number and is detected.
        seq.store(78, Ordering::SeqCst);
        state.on_clipboard_update(T0_MS + 20_000).await;
        assert_eq!(reads.load(Ordering::SeqCst), 1);
        assert_eq!(host.shares().len(), 1);
    });
}

#[test]
fn lc115_code_and_password_stay_in_the_host() {
    let rt = runtime();
    rt.block_on(async {
        let store = Arc::new(InMemoryPreferenceStore::default());
        let (_reads, state, host) = state("lc115-no-leak", store, SHARE_TEXT_A.to_owned());
        host.set_presence(MINIMIZED);
        let sid = session_id(&state).await;
        state.on_clipboard_update(T0_MS).await;
        let label = &host.popups()[0].0;
        let payload = state.clip_popup_payload(label).unwrap();
        let dto = mypikpak_desktop::commands::cloud::ClipPopupPayloadDto::from(payload.clone());
        let json = serde_json::to_string(&dto).unwrap();
        assert!(!json.contains(SHARE_CODE_A), "{json}");
        assert!(!json.contains(SHARE_PASS_A), "{json}");
        assert!(!json.contains("mypikpak.com"), "{json}");

        let share = payload.share.unwrap();
        let value = state
            .resolve_clip_share(&share.grant_id, label, &sid)
            .unwrap();
        let debug = format!("{value:?}");
        assert!(!debug.contains(SHARE_CODE_A), "{debug}");
        assert!(!debug.contains(SHARE_PASS_A), "{debug}");
    });
}

#[test]
fn sr5_save_order_queue_refuses_new_when_full() {
    use mypikpak_desktop::wiring::clip_popup::ClipPopupSaveOrder;

    const CAP: usize = 32;
    let (state, _host) = cloud_state("sr5-full", false);
    let make_order = |name: String| ClipPopupSaveOrder::Links {
        session_id: "s1".into(),
        hits: vec![],
        target_folder_id: None,
        target_folder_name: name,
    };

    for i in 0..CAP {
        state
            .push_clip_popup_save_order(make_order(format!("folder-{i}")))
            .expect("within capacity");
    }

    let err = state
        .push_clip_popup_save_order(make_order("overflow".into()))
        .expect_err("must refuse above cap");
    assert_eq!(err, mypikpak_domain::error::DomainError::RateLimited);

    let taken = state.take_clip_popup_save_orders("s1");
    assert_eq!(taken.len(), CAP);
    let first_name = match &taken[0] {
        ClipPopupSaveOrder::Links {
            target_folder_name, ..
        } => target_folder_name.as_str(),
        _ => panic!("expected links order"),
    };
    let last_name = match taken.last().unwrap() {
        ClipPopupSaveOrder::Links {
            target_folder_name, ..
        } => target_folder_name.as_str(),
        _ => panic!("expected links order"),
    };
    assert_eq!(first_name, "folder-0", "oldest order must be kept");
    assert_eq!(
        last_name,
        format!("folder-{}", CAP - 1),
        "newest accepted order must be kept"
    );
}

#[test]
fn sr5_take_save_orders_drops_other_sessions() {
    use mypikpak_desktop::wiring::clip_popup::{ClipPopupSaveOrder, ClipPopupShare};

    let (state, _host) = cloud_state("sr5-sessions", false);
    state
        .push_clip_popup_save_order(ClipPopupSaveOrder::Share {
            session_id: "s1".into(),
            share: ClipPopupShare {
                grant_id: "g1".into(),
                has_passcode: true,
            },
            title: Some("secret".into()),
            item_count: Some(1),
            size_bytes: None,
            passcode: Some("1234".into()),
            target_folder_id: None,
            target_folder_name: "Pack From Shared".into(),
            stay_in_shared: true,
        })
        .unwrap();
    state
        .push_clip_popup_save_order(ClipPopupSaveOrder::Links {
            session_id: "s2".into(),
            hits: vec![],
            target_folder_id: None,
            target_folder_name: "s2-folder".into(),
        })
        .unwrap();

    let s2_orders = state.take_clip_popup_save_orders("s2");
    assert_eq!(s2_orders.len(), 1);
    let s1_orders = state.take_clip_popup_save_orders("s1");
    assert!(
        s1_orders.is_empty(),
        "orders of another session must be dropped when workspace takes its own"
    );
}
