#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
use std::sync::{
    Arc,
    atomic::{AtomicU32, AtomicUsize, Ordering},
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
const SHARE_AND_MAGNET_TEXT: &str = "https://mypikpak.com/s/QW8Er9Ty7U1i3O5p9A2s\nk7f2\nmagnet:?xt=urn:btih:a1b2c3d4e5f60718293a4b5c6d7e8f9012345678&dn=Example";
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

/// CLIP-WIN-3: an unchanged clipboard sequence number short-circuits
/// focus-triggered reads without touching the clipboard; each detector keeps
/// its own tracker and the explicit magnet action is never short-circuited.
#[test]
fn clip_win_sequence_number_short_circuits_unchanged_focus_reads() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        let store = Arc::new(InMemoryPreferenceStore::default());
        let (reads, state) = state_with_store("clip-win-sequence", store);
        let sid = session_id(&state).await;
        let counted = reads.clone();
        state.set_clipboard_share_source(move || {
            counted.fetch_add(1, Ordering::SeqCst);
            Some(SHARE_AND_MAGNET_TEXT.to_owned())
        });
        let sequence = Arc::new(AtomicU32::new(10));
        let sequence_source = sequence.clone();
        state.set_clipboard_sequence_source(move || Some(sequence_source.load(Ordering::SeqCst)));

        // Share detector: read once for seq 10.
        assert!(state.clipboard_share_hit(T0_MS).is_some());
        assert_eq!(reads.load(Ordering::SeqCst), 1);
        // Throttle elapsed but the clipboard is unchanged: zero extra reads.
        assert!(state.clipboard_share_hit(T0_MS + 2_000).is_none());
        assert_eq!(reads.load(Ordering::SeqCst), 1);
        // A new sequence number re-enables the read.
        sequence.store(11, Ordering::SeqCst);
        assert!(state.clipboard_share_hit(T0_MS + 4_000).is_some());
        assert_eq!(reads.load(Ordering::SeqCst), 2);

        // Magnet detector tracks its own sequence, independent of share.
        assert!(
            state
                .clipboard_magnet_hit("workspace", &sid, T0_MS)
                .is_some()
        );
        assert_eq!(reads.load(Ordering::SeqCst), 3);
        assert!(
            state
                .clipboard_magnet_hit("workspace", &sid, T0_MS + 2_000)
                .is_none()
        );
        assert_eq!(reads.load(Ordering::SeqCst), 3);
        sequence.store(12, Ordering::SeqCst);
        assert!(
            state
                .clipboard_magnet_hit("workspace", &sid, T0_MS + 4_000)
                .is_some()
        );
        assert_eq!(reads.load(Ordering::SeqCst), 4);

        // The explicit action ignores the sequence number: it always reads.
        assert!(state.clipboard_magnet_grant("workspace", &sid).is_some());
        assert_eq!(reads.load(Ordering::SeqCst), 5);
    });
}

/// CLIP-WIN-1/2: concurrent focus reads across threads neither panic nor
/// deadlock, and the read accounting stays exact (one throttled focus read per
/// path, one read per explicit grant).
#[test]
fn clip_win_concurrent_clipboard_reads_are_serialized() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        let store = Arc::new(InMemoryPreferenceStore::default());
        let (reads, state) = state_with_store("clip-win-concurrent", store);
        let sid = session_id(&state).await;
        let counted = reads.clone();
        state.set_clipboard_share_source(move || {
            counted.fetch_add(1, Ordering::SeqCst);
            Some(SHARE_AND_MAGNET_TEXT.to_owned())
        });
        let state = Arc::new(state);

        let mut handles = Vec::new();
        for _ in 0..8 {
            let state = state.clone();
            let sid = sid.clone();
            handles.push(std::thread::spawn(move || {
                // Exercise the platform lock / sequence probe off the UI thread.
                let _ = mypikpak_desktop::platform::clipboard::sequence_number();
                let _ = mypikpak_desktop::platform::clipboard::read_text();
                // All calls share one instant: the focus throttle admits one.
                let _ = state.clipboard_share_hit(T0_MS);
                let _ = state.clipboard_magnet_hit("workspace", &sid, T0_MS);
                // The explicit grant is unthrottled: every thread reads.
                let _ = state.clipboard_magnet_grant("workspace", &sid);
            }));
        }
        for handle in handles {
            handle.join().expect("no thread panicked");
        }

        // 1 share focus read + 1 magnet focus read + 8 explicit grants.
        assert_eq!(reads.load(Ordering::SeqCst), 10);
    });
}
