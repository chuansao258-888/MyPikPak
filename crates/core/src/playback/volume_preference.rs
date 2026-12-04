use std::{
    sync::{Arc, Mutex},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use mypikpak_domain::settings::{PreferenceKey, PreferenceScope};

use crate::settings::{PreferenceStore, StoredPreferenceValue};

const WRITE_DELAY: Duration = Duration::from_millis(300);

struct State {
    value: (u8, bool),
    revision: u64,
    writer_running: bool,
}

pub(super) struct VolumePreference {
    state: Mutex<State>,
    store: Option<Arc<dyn PreferenceStore>>,
}

impl VolumePreference {
    pub(super) fn new(store: Option<Arc<dyn PreferenceStore>>) -> Self {
        let value = store
            .as_ref()
            .and_then(|store| store.load_all(&PreferenceScope::Device).ok())
            .and_then(|loaded| loaded.entries.get(&PreferenceKey::PlayerVolume).cloned())
            .and_then(|entry| match entry.value {
                StoredPreferenceValue::Text(text) => parse(&text),
                _ => None,
            })
            .unwrap_or((100, false));
        Self {
            state: Mutex::new(State {
                value,
                revision: 0,
                writer_running: false,
            }),
            store,
        }
    }

    pub(super) fn get(&self) -> (u8, bool) {
        self.state.lock().unwrap().value
    }

    pub(super) fn set(self: &Arc<Self>, volume: u8, muted: bool) {
        let mut state = self.state.lock().unwrap();
        state.value = (volume, muted);
        state.revision += 1;
        if state.writer_running || self.store.is_none() {
            return;
        }
        state.writer_running = true;
        drop(state);
        let this = Arc::clone(self);
        tokio::spawn(async move { this.write_after_idle().await });
    }

    async fn write_after_idle(self: Arc<Self>) {
        loop {
            let revision = self.state.lock().unwrap().revision;
            tokio::time::sleep(WRITE_DELAY).await;
            let value = {
                let state = self.state.lock().unwrap();
                if state.revision != revision {
                    continue;
                }
                state.value
            };
            let store = Arc::clone(self.store.as_ref().expect("writer requires store"));
            let _ = tokio::task::spawn_blocking(move || {
                let timestamp = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map_or(0, |duration| {
                        i64::try_from(duration.as_millis()).unwrap_or(i64::MAX)
                    });
                store.put(
                    &PreferenceScope::Device,
                    PreferenceKey::PlayerVolume,
                    &StoredPreferenceValue::Text(format!("{}:{}", value.0, value.1)),
                    1,
                    timestamp,
                )
            })
            .await;
            let mut state = self.state.lock().unwrap();
            if state.revision == revision {
                state.writer_running = false;
                return;
            }
        }
    }
}

fn parse(text: &str) -> Option<(u8, bool)> {
    let (volume, muted) = text.split_once(':')?;
    let volume = volume
        .parse::<u8>()
        .ok()
        .filter(|volume| *volume <= 100)
        .unwrap_or(100);
    Some((volume, muted.parse().ok()?))
}
