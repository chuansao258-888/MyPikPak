//! Named limits, durations and timeouts for the desktop crate (BE-R10).

use std::time::Duration;

// clipboard
pub const MAX_CLIPBOARD_TEXT_CHARS: usize = 4096;
pub const CLIPBOARD_MARSHAL_TIMEOUT: Duration = Duration::from_secs(2);
pub const CLIPBOARD_READY_TIMEOUT: Duration = Duration::from_secs(2);

// diagnostics
pub const MAX_LOG_BYTES: u64 = 5 * 1024 * 1024;
pub const MAX_BACKUP_FILES: usize = 4;
pub const MAX_MESSAGE_BYTES: usize = 512;
pub const TIMELINE_CLICK_FRESH_WINDOW: Duration = Duration::from_secs(2);
pub const TIMELINE_UI_LEAD_CAP: Duration = Duration::from_secs(60);

pub fn timeline_ui_lead(lead_secs: f64) -> Duration {
    Duration::from_secs_f64(lead_secs.clamp(0.0, TIMELINE_UI_LEAD_CAP.as_millis() as f64) / 1000.0)
}

// mpv
pub const MAX_RELEASED_KEYS: usize = 256;
pub const CONTROLLER_TICK_MIN_INTERVAL: Duration = Duration::from_millis(100);
pub const COMMAND_TIMEOUT: Duration = Duration::from_secs(5);
pub const CLOSE_JOIN_TIMEOUT: Duration = Duration::from_secs(5);
pub const SWITCH_READY_TIMEOUT: Duration = Duration::from_secs(20);
pub const SWITCH_SEEK_TIMEOUT: Duration =
    Duration::from_millis(mypikpak_domain::limits::HTTP_REQUEST_TIMEOUT_MS);
pub const SWITCH_SEEK_SKIP_DRIFT_MS: u64 = 500;
pub const PAUSE_SILENCE_TIMEOUT: Duration = Duration::from_secs(10 * 60);
pub const STALE_SUBTITLE_FILE_AGE: Duration = Duration::from_secs(24 * 60 * 60);
pub const PREWARM_WARM_WINDOW: Duration = Duration::from_millis(300);
pub const PREWARM_PUMP_INTERVAL: Duration = Duration::from_millis(20);
pub const PREWARM_SURFACE_SIZE: i32 = 64;

// pickers
pub const DESTINATION_GRANT_TTL_MS: u64 = 1_800_000;
pub const CLOUD_GRANT_TTL_MS: u64 = 1_800_000;

// server subtitles
pub const SUBTITLE_FETCH_TIMEOUT: Duration =
    Duration::from_millis(mypikpak_domain::limits::SLOW_OPERATION_TIMEOUT_MS);

// uploads
pub const DROP_TTL_MS: u64 = 30_000;
pub const DROP_INBOX_CAPACITY: usize = 16;

// wallpaper
pub const MAX_WALLPAPER_BYTES: u64 = 20 * 1024 * 1024;
