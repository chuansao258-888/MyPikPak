//! Named limits and durations for the desktop crate (BE-R10 entry point).

use std::time::Duration;

// Clipboard

/// Upper bound on clipboard text copied or pasted in one marshalled call.
pub const MAX_CLIPBOARD_TEXT_CHARS: usize = 4096;
/// How long a window clipboard write waits for the main-thread marshalling reply.
pub const CLIPBOARD_MARSHAL_TIMEOUT: Duration = Duration::from_secs(2);
/// How long clipboard listener startup waits for the listener thread id.
pub const CLIPBOARD_READY_TIMEOUT: Duration = Duration::from_secs(2);

// Diagnostics

/// Rotation threshold of `mypikpak.log` in bytes.
pub const DIAG_MAX_LOG_BYTES: u64 = 5 * 1024 * 1024;
/// Number of rotated log backups kept on disk.
pub const DIAG_MAX_BACKUP_FILES: usize = 4;
/// Per-message byte cap before a log line is truncated.
pub const DIAG_MAX_MESSAGE_BYTES: usize = 512;
/// A UI mark within this window of the click belongs to the current open.
pub const TIMELINE_CLICK_FRESH_WINDOW: Duration = Duration::from_secs(2);
/// Upper bound applied to the UI event lead reported with a timeline mark.
pub const TIMELINE_UI_LEAD_CAP: Duration = Duration::from_secs(60);

/// Clamps a reported UI lead (in seconds) into the allowed timeline range.
pub fn timeline_ui_lead(lead_secs: f64) -> Duration {
    Duration::from_secs_f64(lead_secs.clamp(0.0, TIMELINE_UI_LEAD_CAP.as_millis() as f64) / 1000.0)
}

// mpv

/// Cap on remembered released key bindings before the oldest entry is evicted.
pub const MPV_MAX_RELEASED_KEYS: usize = 256;
/// Minimum spacing between controller tick events.
pub const MPV_CONTROLLER_TICK_MIN_INTERVAL: Duration = Duration::from_millis(100);
/// Timeout applied to mpv commands awaited synchronously.
pub const MPV_COMMAND_TIMEOUT: Duration = Duration::from_secs(5);
/// How long `Player::close` waits for the event thread to exit.
pub const MPV_CLOSE_JOIN_TIMEOUT: Duration = Duration::from_secs(5);
/// How long a switch waits for the candidate player to become ready.
pub const MPV_SWITCH_READY_TIMEOUT: Duration = Duration::from_secs(20);
/// How long a switch waits for the seek-to-position handoff.
pub const MPV_SWITCH_SEEK_TIMEOUT: Duration =
    Duration::from_millis(mypikpak_domain::limits::HTTP_REQUEST_TIMEOUT_MS);
/// Position drift (ms) below which a switch skips its follow-up seek.
pub const MPV_SWITCH_SEEK_SKIP_DRIFT_MS: u64 = 500;
/// Idle pause duration before audio silence is released.
pub const MPV_PAUSE_SILENCE_TIMEOUT: Duration = Duration::from_secs(10 * 60);
/// Age after which temporary subtitle files are removed.
pub const MPV_STALE_SUBTITLE_FILE_AGE: Duration = Duration::from_secs(24 * 60 * 60);
/// How long the pre-warm player keeps its hidden VO alive.
pub const MPV_PREWARM_WARM_WINDOW: Duration = Duration::from_millis(300);
/// Message-pump interval while the pre-warm player brings up.
pub const MPV_PREWARM_PUMP_INTERVAL: Duration = Duration::from_millis(20);
/// Edge length of the off-screen pre-warm surface.
pub const MPV_PREWARM_SURFACE_SIZE: i32 = 64;

// Pickers

/// Lifetime of a native directory picker grant token.
pub const DESTINATION_GRANT_TTL_MS: u64 = 1_800_000;
/// Lifetime of a cloud (torrent/clipboard magnet) grant token.
pub const CLOUD_GRANT_TTL_MS: u64 = 1_800_000;

// Server subtitles

/// Timeout of one presigned server-subtitle download request.
pub const SUBTITLE_FETCH_TIMEOUT: Duration =
    Duration::from_millis(mypikpak_domain::limits::SLOW_OPERATION_TIMEOUT_MS);

// Uploads

/// TRF-DD02: a drop claim is valid for 30 s and nothing longer.
pub const UPLOAD_DROP_TTL_MS: u64 = 30_000;
/// Memory bound: the oldest record is evicted beyond this many live claims.
pub const UPLOAD_DROP_INBOX_CAPACITY: usize = 16;

// Wallpaper

/// Largest wallpaper file accepted from the picker.
pub const MAX_WALLPAPER_BYTES: u64 = 20 * 1024 * 1024;

// Windows and viewer

/// Viewer reveal fallback when the page never reports ready.
pub const VIEWER_READY_FALLBACK: Duration = Duration::from_millis(1_500);
/// Default landscape viewer window size (logical px).
pub const LANDSCAPE_SIZE: (f64, f64) = (1320.0, 860.0);
/// Smallest viewer window edge (logical px).
pub const MIN_VIEWER_DIM: f64 = 480.0;
/// Maximum concurrently open viewer windows.
pub const VIEWER_MAX_WINDOWS: usize = 16;
/// Delay before an NFO rewrite after an entity edit.
pub const NFO_REWRITE_DELAY: Duration = Duration::from_millis(2_000);
/// Media/thumbnail handle cache entries.
pub const HANDLES_MAX_ENTRIES: usize = 500;
/// Maximum play-history entries deleted in one request.
pub const HISTORY_DELETE_MAX_ENTRIES: usize = 5_000;
/// Grace period for a window close request before it is forced.
pub const CLOSE_REQUEST_GRACE: Duration = Duration::from_millis(2_000);
