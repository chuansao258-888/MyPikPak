use std::sync::{
    Arc, Mutex,
    atomic::{AtomicUsize, Ordering},
};

use mypikpak_core::clipboard::{MainPresence, parse_clipboard_download_links};
use mypikpak_core::settings::PreferenceStore;
use mypikpak_desktop::{
    platform::credentials::FakeCredentialStore,
    wiring::{
        AppState, ClipboardMagnetHit, SearchAssembly, SettingsAssembly,
        clip_popup::ClipboardPopupHost, settings::InMemoryPreferenceStore,
    },
};
use mypikpak_domain::settings::{PreferenceKey, PreferenceScope, PreferenceValue};
use mypikpak_provider_fake::auth::Account;

const T0_MS: i64 = 1_760_000_000_000;
const TWELVE_HOURS_MS: i64 = 43_200_000;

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
    popups: Mutex<Vec<(String, bool)>>,
}

impl RecordingHost {
    fn new(presence: MainPresence) -> Self {
        Self {
            presence: Mutex::new(Some(presence)),
            ..Self::default()
        }
    }

    fn set_presence(&self, presence: MainPresence) {
        *self.presence.lock().unwrap() = Some(presence);
    }

    fn hits(&self) -> Vec<ClipboardMagnetHit> {
        self.hits.lock().unwrap().clone()
    }

    fn popups(&self) -> Vec<(String, bool)> {
        self.popups.lock().unwrap().clone()
    }
}

impl ClipboardPopupHost for RecordingHost {
    fn main_presence(&self) -> Option<MainPresence> {
        *self.presence.lock().unwrap()
    }

    fn emit_link_hit(&self, hit: ClipboardMagnetHit) {
        self.hits.lock().unwrap().push(hit);
    }

    fn open_popup(&self, label: String, summary: bool) {
        self.popups.lock().unwrap().push((label, summary));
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
        let (label, summary) = &popups[0];
        assert!(label.starts_with("clip-popup-"));
        assert!(!summary);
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
        assert!(popups[0].1);
        let payload = state.clip_popup_payload("clip-popup-summary").unwrap();
        assert!(payload.summary);
        assert_eq!(payload.items.len(), 6);
    });
}
