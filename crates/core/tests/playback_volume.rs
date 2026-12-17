#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
mod playback_common;

use mypikpak_core::settings::{
    LoadedPreferences, PreferenceStore, StoredPreference, StoredPreferenceValue,
};
use mypikpak_domain::{
    error::DomainError,
    playback::PlaybackAction,
    settings::{PreferenceKey, PreferenceScope},
};
use playback_common::Harness;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicUsize, Ordering},
};

#[derive(Default)]
struct Store {
    value: Mutex<Option<StoredPreference>>,
    writes: AtomicUsize,
}

impl PreferenceStore for Store {
    fn load_all(&self, scope: &PreferenceScope) -> Result<LoadedPreferences, DomainError> {
        assert_eq!(*scope, PreferenceScope::Device);
        let mut result = LoadedPreferences::default();
        if let Some(value) = self.value.lock().unwrap().clone() {
            result.entries.insert(PreferenceKey::PlayerVolume, value);
        }
        Ok(result)
    }
    fn put(
        &self,
        scope: &PreferenceScope,
        key: PreferenceKey,
        value: &StoredPreferenceValue,
        version: u32,
        updated_at_ms: i64,
    ) -> Result<(), DomainError> {
        assert_eq!(*scope, PreferenceScope::Device);
        assert_eq!(key, PreferenceKey::PlayerVolume);
        *self.value.lock().unwrap() = Some(StoredPreference {
            value: value.clone(),
            version,
            updated_at_ms,
        });
        self.writes.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }
    fn remove(&self, _: &PreferenceScope, _: PreferenceKey) -> Result<(), DomainError> {
        Ok(())
    }
}

#[tokio::test]
async fn player_volume_remembered_for_next_open() {
    let h = Harness::new().await;
    let first = h.open("one", "v1").await.unwrap();
    h.service
        .set_volume(&first.key, &h.session_id, 37, false)
        .await
        .unwrap();
    let second = h.open("two", "a1").await.unwrap();
    assert_eq!(second.state.volume, 37);
    assert_eq!(
        h.ports
            .m8b
            .started_with
            .lock()
            .unwrap()
            .last()
            .unwrap()
            .1
            .volume,
        37
    );
    let warm = h.open("one", "v2").await.unwrap();
    assert_eq!(warm.state.volume, 37);
    h.service
        .set_volume(&second.key, &h.session_id, 64, true)
        .await
        .unwrap();
    let switched = h
        .control(&warm.key, PlaybackAction::StepPrev)
        .await
        .unwrap();
    assert_eq!((switched.state.volume, switched.state.muted), (64, true));
}

#[tokio::test]
async fn player_mute_remembered_for_next_open() {
    let h = Harness::new().await;
    let first = h.open("one", "v1").await.unwrap();
    h.service
        .set_volume(&first.key, &h.session_id, 23, true)
        .await
        .unwrap();
    let second = h.open("two", "a1").await.unwrap();
    assert_eq!((second.state.volume, second.state.muted), (23, true));
    assert!(
        h.ports
            .m8b
            .started_with
            .lock()
            .unwrap()
            .last()
            .unwrap()
            .1
            .muted
    );
}

async fn wait_for_writes(store: &Store, count: usize) {
    tokio::time::timeout(std::time::Duration::from_secs(5), async {
        while store.writes.load(Ordering::SeqCst) < count {
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn player_volume_survives_restart_via_store() {
    let store = Arc::new(Store::default());
    let first = Harness::with_preferences(store.clone()).await;
    let opened = first.open("one", "v1").await.unwrap();
    first
        .service
        .set_volume(&opened.key, &first.session_id, 61, true)
        .await
        .unwrap();
    wait_for_writes(&store, 1).await;
    drop(first);
    let restarted = Harness::with_preferences(store).await;
    let opened = restarted.open("two", "v1").await.unwrap();
    assert_eq!((opened.state.volume, opened.state.muted), (61, true));
}

#[tokio::test(start_paused = true)]
async fn player_volume_drag_coalesces_writes() {
    let store = Arc::new(Store::default());
    let h = Harness::with_preferences(store.clone()).await;
    let opened = h.open("one", "v1").await.unwrap();
    for volume in 1..=40 {
        h.service
            .set_volume(&opened.key, &h.session_id, volume, false)
            .await
            .unwrap();
        tokio::task::yield_now().await;
        tokio::time::advance(std::time::Duration::from_millis(10)).await;
    }
    assert_eq!(store.writes.load(Ordering::SeqCst), 0);
    tokio::task::yield_now().await;
    tokio::time::advance(std::time::Duration::from_millis(601)).await;
    wait_for_writes(&store, 1).await;
    assert_eq!(store.writes.load(Ordering::SeqCst), 1);
    assert_eq!(
        store.value.lock().unwrap().as_ref().unwrap().value,
        StoredPreferenceValue::Text("40:false".into())
    );
}

#[tokio::test]
async fn invalid_stored_volume_falls_back() {
    let store = Arc::new(Store::default());
    *store.value.lock().unwrap() = Some(StoredPreference {
        value: StoredPreferenceValue::Text("101:true".into()),
        version: 1,
        updated_at_ms: 0,
    });
    let h = Harness::with_preferences(store).await;
    let opened = h.open("one", "v1").await.unwrap();
    assert_eq!(opened.state.volume, 100);
    assert!(opened.state.muted);
    assert_eq!(
        h.ports
            .m8b
            .started_with
            .lock()
            .unwrap()
            .last()
            .unwrap()
            .1
            .volume,
        100
    );
}
