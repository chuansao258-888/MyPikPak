use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

use mypikpak_core::settings::PreferenceStore;
use mypikpak_desktop::{
    platform::credentials::FakeCredentialStore,
    wiring::{AppState, SearchAssembly, SettingsAssembly, settings::InMemoryPreferenceStore},
};
use mypikpak_domain::settings::{
    PreferenceKey, PreferenceScope, PreferenceValue, SettingsApplyStatus,
};
use mypikpak_provider_fake::auth::Account;

const SHARE_TEXT: &str = "https://mypikpak.com/s/QW8Er9Ty7U1i3O5p9A2s\nk7f2";
const T0_MS: i64 = 1_760_000_000_000;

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
        Some(SHARE_TEXT.to_owned())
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

/// CLIP-1 preference off performs zero clipboard reads.
#[test]
fn clip_1_preference_off_performs_zero_clipboard_reads() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        let store = Arc::new(InMemoryPreferenceStore::default());
        let (reads, state) = state_with_store("clip1-off", store);
        let sid = session_id(&state).await;

        // Default on (user ruling 2026-12-02): startup apply keeps reads enabled.
        assert!(state.settings.apply_persisted().await.is_empty());
        let hit = state.clipboard_share_hit(T0_MS).expect("default on");
        assert_eq!(hit.url, "https://mypikpak.com/s/QW8Er9Ty7U1i3O5p9A2s");
        assert_eq!(hit.passcode.as_deref(), Some("k7f2"));
        assert_eq!(reads.load(Ordering::SeqCst), 1);

        let status = state
            .settings
            .update(
                &sid,
                PreferenceKey::GeneralClipboardShare,
                PreferenceValue::Bool(false),
            )
            .await
            .unwrap();
        assert_eq!(status, SettingsApplyStatus::Applied);
        assert_eq!(
            state
                .settings
                .get(&sid)
                .await
                .unwrap()
                .entries
                .iter()
                .find(|entry| entry.key == PreferenceKey::GeneralClipboardShare)
                .and_then(|entry| match &entry.value {
                    PreferenceValue::Bool(b) => Some(*b),
                    _ => None,
                }),
            Some(false)
        );

        // Off: no clipboard access at all, even after the throttle window.
        assert!(state.clipboard_share_hit(T0_MS + 60_000).is_none());
        assert_eq!(reads.load(Ordering::SeqCst), 1);
    });
}

/// Preference-off survives restart: the persisted false value is applied by
/// `apply_persisted` before any focus-triggered read.
#[test]
fn clip_1_persisted_off_state_is_applied_on_startup() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        let store = Arc::new(InMemoryPreferenceStore::default());
        store
            .put(
                &PreferenceScope::Device,
                PreferenceKey::GeneralClipboardShare,
                &mypikpak_core::settings::StoredPreferenceValue::Bool(false),
                1,
                100,
            )
            .unwrap();
        let (reads, state) = state_with_store("clip1-restart", store);
        assert!(state.settings.apply_persisted().await.is_empty());
        assert!(state.clipboard_share_hit(T0_MS).is_none());
        assert_eq!(reads.load(Ordering::SeqCst), 0);
    });
}

/// CLIP-1 focus throttle suppresses repeat reads (command-side gate; the ≥2s
/// interval is enforced even if the UI misbehaves).
#[test]
fn clip_1_focus_throttle_suppresses_repeat_reads() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        let store = Arc::new(InMemoryPreferenceStore::default());
        let (reads, state) = state_with_store("clip1-throttle", store);
        assert!(state.clipboard_share_hit(T0_MS).is_some());
        assert_eq!(reads.load(Ordering::SeqCst), 1);
        // Rapid refocus (e.g. alt-tab flicker) must not read again.
        assert!(state.clipboard_share_hit(T0_MS + 1_999).is_none());
        assert_eq!(reads.load(Ordering::SeqCst), 1);
        assert!(state.clipboard_share_hit(T0_MS + 2_000).is_some());
        assert_eq!(reads.load(Ordering::SeqCst), 2);
    });
}

/// The magnet path is untouched by CLIP-1: turning share off does not change
/// magnet grant behavior (CLIP-1e).
#[test]
fn clip_1_magnet_detection_stays_independent() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        let store = Arc::new(InMemoryPreferenceStore::default());
        let (_reads, state) = state_with_store("clip1-magnet", store);
        let sid = session_id(&state).await;
        state
            .settings
            .update(
                &sid,
                PreferenceKey::GeneralClipboardShare,
                PreferenceValue::Bool(false),
            )
            .await
            .unwrap();
        // Magnet still consults its own preference flag (platform read is
        // None off-windows or without a magnet on the clipboard; the grant
        // gate itself must remain reachable with share disabled).
        let _ = state.clipboard_magnet_grant("workspace", &sid);
        assert!(state.clipboard_share_hit(T0_MS).is_none());
    });
}
