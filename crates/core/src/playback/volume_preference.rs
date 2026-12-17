use std::{
    sync::{Arc, Mutex},
    time::Duration,
};

use mypikpak_domain::settings::{PreferenceKey, PreferenceScope};

use crate::settings::{PreferenceStore, SettingsClock, StoredPreferenceValue};

const WRITE_DELAY: Duration = Duration::from_millis(crate::limits::VOLUME_WRITE_DELAY_MS);

struct State {
    value: (u8, bool),
    revision: u64,
    writer_running: bool,
}

pub(super) struct VolumePreference {
    state: Mutex<State>,
    store: Option<Arc<dyn PreferenceStore>>,
    clock: Option<Arc<dyn SettingsClock>>,
    tasks: crate::shared::tasks::TaskRegistry,
}

impl VolumePreference {
    pub(super) fn new(
        store: Option<Arc<dyn PreferenceStore>>,
        clock: Option<Arc<dyn SettingsClock>>,
    ) -> Self {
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
            clock,
            tasks: crate::shared::tasks::TaskRegistry::default(),
        }
    }

    pub(super) fn get(&self) -> (u8, bool) {
        crate::shared::sync::lock(&self.state).value
    }

    pub(super) fn set(self: &Arc<Self>, volume: u8, muted: bool) {
        let mut state = crate::shared::sync::lock(&self.state);
        state.value = (volume, muted);
        state.revision += 1;
        if state.writer_running || self.store.is_none() {
            return;
        }
        state.writer_running = true;
        drop(state);
        let this = Arc::clone(self);
        self.tasks.spawn_poller(
            "playback.volume-write",
            crate::shared::tasks::TaskScope::Global,
            crate::shared::tasks::PollSpec::new(0),
            move |_state| {
                let this = Arc::clone(&this);
                async move { this.write_after_idle_tick().await }
            },
        );
    }

    // reuse-ignore: debounced volume-preference store writer vs cloud poll-loop launcher; both drive shared::tasks pollers but own unrelated state machines
    async fn write_after_idle_tick(self: Arc<Self>) -> crate::shared::tasks::PollTick {
        let Some(store) = self.store.as_ref().map(Arc::clone) else {
            crate::shared::sync::lock(&self.state).writer_running = false;
            return crate::shared::tasks::PollTick::Stop;
        };
        let revision = crate::shared::sync::lock(&self.state).revision;
        crate::shared::retry::sleep_for(WRITE_DELAY).await;
        let value = {
            let state = crate::shared::sync::lock(&self.state);
            if state.revision != revision {
                return crate::shared::tasks::PollTick::Idle;
            }
            state.value
        };
        let clock = self.clock.clone();
        let _ = crate::tasks::spawn_blocking(move || {
            let timestamp = clock.as_ref().map_or(0, |clock| clock.now_ms());
            store.put(
                &PreferenceScope::Device,
                PreferenceKey::PlayerVolume,
                &StoredPreferenceValue::Text(format!("{}:{}", value.0, value.1)),
                1,
                timestamp,
            )
        })
        .await;
        let mut state = crate::shared::sync::lock(&self.state);
        if state.revision == revision {
            state.writer_running = false;
            crate::shared::tasks::PollTick::Stop
        } else {
            crate::shared::tasks::PollTick::Idle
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
