use mypikpak_core::{playback::PlaybackClock, settings::SettingsClock};
use std::sync::{Arc, Mutex};

#[derive(Default)]
pub struct FakeClock(pub Mutex<i64>);

impl FakeClock {
    pub fn shared() -> Arc<Self> {
        Arc::new(Self::default())
    }

    pub fn advance(&self, ms: i64) {
        *self.0.lock().unwrap() += ms;
    }
}

impl PlaybackClock for FakeClock {
    fn now_ms(&self) -> i64 {
        *self.0.lock().unwrap()
    }
}

impl SettingsClock for FakeClock {
    fn now_ms(&self) -> i64 {
        *self.0.lock().unwrap()
    }
}
