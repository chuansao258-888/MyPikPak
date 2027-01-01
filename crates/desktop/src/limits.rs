//! Named limits and durations for the desktop crate (BE-R10 entry point).

use std::time::Duration;

use mypikpak_core::retry::RetryPolicy;

// Clipboard

/// Upper bound on clipboard text copied or pasted in one marshalled call.
pub const MAX_CLIPBOARD_TEXT_CHARS: usize = 4096;
/// How long a window clipboard write waits for the main-thread marshalling reply.
pub const CLIPBOARD_MARSHAL_TIMEOUT: Duration = Duration::from_secs(2);
/// How long clipboard listener startup waits for the listener thread id.
pub const CLIPBOARD_READY_TIMEOUT: Duration = Duration::from_secs(2);
/// Upper bound on queued popup save orders waiting for the workspace to drain them.
pub const MAX_PENDING_SAVE_ORDERS: usize = 32;

// Command line (CLI)

/// Connections of the command line at once; one more is told `busy`.
pub const CONTROL_MAX_CONNECTIONS: usize = 8;
/// Extra pipe instances so the next one exists before a client is served (CLI-R3).
pub const CONTROL_PIPE_INSTANCE_HEADROOM: usize = 2;
/// CLI-R12: how long the answer to a `request_id` is kept.
pub const CONTROL_ANSWER_KEEP: Duration = Duration::from_secs(600);
/// How long an open CLI scrape job or organize plan keeps the app alive.
pub const CONTROL_JOB_KEEP: Duration = Duration::from_secs(600);
/// CLI-R12: maximum rows retained per writing command answer.
pub const CONTROL_ANSWER_MAX_ROWS: usize = 20_000;
/// CLI-R12: maximum kept answers per account before oldest finished entries are evicted.
pub const CONTROL_ANSWER_MAX_ENTRIES: usize = 1_024;
/// CLI-R5: an app that was never shown ends after this time without work.
pub const HEADLESS_IDLE_END: Duration = Duration::from_secs(60);
/// CLI-R2: timeout for broadcasting `WM_SETTINGCHANGE` after editing user `Path`.
pub(crate) const USER_PATH_BROADCAST_TIMEOUT_MS: u32 = 500;
/// How long one control-pipe frame read waits.
pub const CONTROL_FRAME_READ_TIMEOUT: Duration = Duration::from_secs(5);
/// How long a `busy` reply may take to write before the extra client is dropped.
pub const CONTROL_BUSY_WRITE_TIMEOUT: Duration = Duration::from_secs(1);
/// How long close waits for pipe instances to drop before aborting handlers.
pub const CONTROL_CLOSE_GRACE: Duration = Duration::from_secs(2);
/// CLI-R6: cold-start wait for session restoration before answering `not_logged_in`.
pub const CONTROL_SESSION_WAIT: Duration = Duration::from_secs(15);
/// L14: wait for the first AI subtitle component check (reads up to 7 GB).
pub const CONTROL_SUBTITLE_PARTS_WAIT: Duration = Duration::from_secs(60);
/// Pipe and dispatch budget of `status` with a running app (`cli_perf_status_round_trip`).
#[cfg(all(test, windows))]
pub const CONTROL_STATUS_ROUND_TRIP_BUDGET: Duration = Duration::from_millis(20);
/// Retry creating the next control-pipe instance after a transient open failure.
pub const CONTROL_INSTANCE_RETRY_POLICY: RetryPolicy = RetryPolicy {
    max_attempts: u32::MAX,
    initial_delay_ms: 50,
    max_delay_ms: 1_000,
    multiplier_x10: 20,
    jitter: false,
    honor_retry_after: false,
};

// Diagnostics

/// Rotation threshold of `mypikpak.log` in bytes.
pub const DIAG_MAX_LOG_BYTES: u64 = 5 * 1024 * 1024;
/// Number of rotated log backups kept on disk.
pub const DIAG_MAX_BACKUP_FILES: usize = 4;
/// Rotation threshold of `uploads.log` in bytes (LUP-B06: 2 MB).
pub const UPLOAD_LOG_MAX_BYTES: u64 = 2 * 1024 * 1024;
/// Number of rotated `uploads.log` backups kept on disk (LUP-B06: 2 old ones).
pub const UPLOAD_LOG_MAX_BACKUP_FILES: usize = 2;
/// Cadence of periodic upload summaries while uploads run (LUP-B01: 60 s).
pub(crate) const UPLOAD_SUMMARY_INTERVAL: Duration = Duration::from_secs(60);
/// Per-message byte cap before a log line is truncated.
pub use mypikpak_domain::limits::DIAG_MAX_MESSAGE_BYTES;
/// A UI mark within this window of the click belongs to the current open.
#[cfg(debug_assertions)]
pub const TIMELINE_CLICK_FRESH_WINDOW: Duration = Duration::from_secs(2);
/// Upper bound applied to the UI event lead reported with a timeline mark.
#[cfg(debug_assertions)]
pub const TIMELINE_UI_LEAD_CAP: Duration = Duration::from_secs(60);
/// Period of the diagnostic ring pump.
pub(crate) const DIAG_PUMP_PERIOD_MS: u64 = 2_000;

/// Clamps a reported UI lead (in seconds) into the allowed timeline range.
#[cfg(debug_assertions)]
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
/// End-of-stream distance that still counts as the normal last five seconds.
pub const MPV_EOF_FAILURE_MARGIN_MS: u64 = 5_000;
/// How long `Player::close` waits for the event thread to exit.
pub const MPV_CLOSE_JOIN_TIMEOUT: Duration = Duration::from_secs(5);
/// How long a switch waits for the candidate player to become ready.
pub const MPV_SWITCH_READY_TIMEOUT: Duration = Duration::from_secs(20);
/// How long a switch waits for the seek-to-position handoff.
pub const MPV_SWITCH_SEEK_TIMEOUT: Duration =
    Duration::from_millis(mypikpak_domain::limits::HTTP_REQUEST_TIMEOUT_MS);
/// Position drift (ms) below which a switch skips its follow-up seek.
pub const MPV_SWITCH_SEEK_SKIP_DRIFT_MS: u64 = 500;
/// How close playback must reach a seek target before it stops replacing the failure position.
pub const MPV_SEEK_TARGET_REACHED_MS: u64 = 10_000;
/// Two positions further apart than this are a jump, not playback.
pub const MPV_PLAY_STEP_MAX_MS: u64 = 2_000;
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
/// Minimum interval between upload drag-over UI signals.
pub(crate) const UPLOAD_DRAG_THROTTLE: Duration = Duration::from_millis(100);
/// LUP F19: at most this many folder counts run at the same time.
pub(crate) const UPLOAD_FOLDER_COUNTS_MAX: usize = 4;

// Wallpaper

/// Largest wallpaper file accepted from the picker.
pub const MAX_WALLPAPER_BYTES: u64 = 20 * 1024 * 1024;

// Viewer

/// Viewer reveal fallback when the page never reports ready.
pub const VIEWER_READY_FALLBACK: Duration = Duration::from_millis(1_500);
/// Default landscape viewer window size (logical px).
pub const LANDSCAPE_SIZE: (f64, f64) = (1320.0, 860.0);
/// Smallest viewer window edge (logical px).
pub const MIN_VIEWER_DIM: f64 = 480.0;
/// Maximum concurrently open viewer windows.
pub const VIEWER_MAX_WINDOWS: usize = 16;

// Windows

/// Grace period for a window close request before it is forced.
pub const CLOSE_REQUEST_GRACE: Duration = Duration::from_millis(2_000);

// Library

/// Delay before an NFO rewrite after an entity edit.
pub const NFO_REWRITE_DELAY: Duration = Duration::from_millis(2_000);
/// Media/thumbnail handle cache entries.
pub const HANDLES_MAX_ENTRIES: usize = 500;

// Play history

/// Maximum play-history entries deleted in one request.
pub const HISTORY_DELETE_MAX_ENTRIES: usize = 5_000;

// Clipboard popup

/// Width in logical pixels of the compact clipboard-link popup card.
pub(crate) const CLIP_POPUP_WIDTH_PX: f64 = 440.0;
/// Height in logical pixels of the compact clipboard-link popup card.
pub(crate) const CLIP_POPUP_HEIGHT_PX: f64 = 520.0;
/// Vertical offset in logical pixels between stacked clipboard popup cards.
pub(crate) const CLIP_POPUP_STACK_OFFSET: f64 = 20.0;

// Development

/// Synthetic authorization delay in the development fake login browser.
#[cfg(any(debug_assertions, feature = "dev-fake"))]
pub(crate) const DEVELOPMENT_AUTH_DELAY_MS: u64 = 2_000;

// Media handles

/// Maximum media-handle entries kept in the process-wide registry.
pub const MEDIA_HANDLE_MAX_ITEMS: usize = 512;
/// Maximum bytes retained across all media-handle entries.
pub const MEDIA_HANDLE_MAX_BYTES: usize = 256 * 1024 * 1024;
/// Maximum work-cover handles per workspace window.
pub const WORK_COVER_MAX_HANDLES: usize = 4;
/// Maximum bytes for work-cover handles per workspace window.
pub const WORK_COVER_MAX_BYTES: usize = 64 * 1024 * 1024;

// Notifications

/// Upper bound of remembered terminal task events used for deduplication.
pub const NOTIFICATION_MAX_SEEN_TERMINAL_EVENTS: usize = 4_096;
/// Quiet time before a notification summary may be sent.
pub const NOTIFICATION_QUIET: std::time::Duration = std::time::Duration::from_secs(2);

// Link preview

/// Maximum cached link-preview results; the oldest entry is evicted first.
pub(crate) const LINK_PREVIEW_CACHE_CAP: usize = 64;
/// Shared deadline for the link-preview and resource-status legs.
pub(crate) const LINK_PREVIEW_TIMEOUT: Duration = Duration::from_millis(5_000);

// Magnets

/// Memory-only cap for external magnets queued before the UI is ready.
pub const MAGNET_MAX_PENDING_EXTERNAL: usize = 8;

// Settings

/// Timeout for the settings directory-usable probe.
pub(crate) const SETTINGS_DIRECTORY_USABLE_TIMEOUT: Duration = Duration::from_millis(3_000);

// AI subtitles (SAI)

/// Shortest gap between two messages of `subtitle_ai_subscribe`.
pub(crate) const SAI_STATE_GAP_MS: u64 = 250;

/// Bytes of each output stream of an engine that are kept, the last ones.
pub(crate) const SAI_ENGINE_OUTPUT_KEEP_BYTES: usize = 256 * 1024;
/// Read buffer of an output pipe of an engine.
pub(crate) const SAI_PIPE_BUFFER_BYTES: usize = 8 * 1024;
/// Read and write buffer for hashing and unpacking.
pub(crate) const SAI_FILE_BUFFER_BYTES: usize = 1024 * 1024;
/// Tries per address of a part; a broken transfer goes on where it was.
pub(crate) const SAI_FETCH_RETRY: RetryPolicy = RetryPolicy {
    max_attempts: 4,
    initial_delay_ms: 1_000,
    max_delay_ms: 10_000,
    multiplier_x10: 20,
    jitter: true,
    honor_retry_after: true,
};
/// Redirects followed for one request.
pub(crate) const SAI_FETCH_REDIRECT_MAX: u32 = 5;
/// SAI-R4: at most four progress values per second.
pub(crate) const SAI_FETCH_PROGRESS_INTERVAL: Duration = Duration::from_millis(250);
pub(crate) const SAI_FETCH_CONNECT_TIMEOUT_MS: u64 = 20_000;
pub(crate) const SAI_FETCH_HEAD_TIMEOUT: Duration = Duration::from_secs(60);
pub(crate) const SAI_FETCH_IDLE_TIMEOUT: Duration = Duration::from_secs(30);
/// Largest total size of an unpacked engine.
pub(crate) const SAI_UNPACK_MAX_BYTES: u64 = 4 * 1024 * 1024 * 1024;
/// Room an engine needs, as a multiple of its zip file: the zip and its content.
pub(crate) const SAI_ENGINE_SPACE_FACTOR: u64 = 4;
/// Bytes of a picked model that are read to recognise it.
pub(crate) const SAI_MODEL_HEADER_BYTES: u64 = 64 * 1024;

// Startup

/// Fallback delay that presents the restored window when no paint signal arrives.
pub const STARTUP_MAIN_PRESENT_FALLBACK: Duration = Duration::from_millis(1_500);
/// Delay after startup before mpv prewarm runs.
pub(crate) const STARTUP_PREWARM_DELAY: Duration = Duration::from_millis(3_000);

// Thumbnails

/// Maximum thumbnail-handle entries kept in the registry.
pub const THUMB_HANDLE_MAX_ITEMS: usize = 4_096;

// Transfers

/// Transfer download rate limit in bytes per second (0 = unlimited).
pub(crate) const TRANSFER_DOWNLOAD_RATE_BYTES_PER_SEC: u64 = 0;

// Stream proxy

/// Chunk size in bytes of the loopback media proxy.
pub(crate) const STREAM_CHUNK_SIZE: u64 = 2 * 1024 * 1024;
/// Number of chunks prefetched ahead of the playback position.
pub(crate) const STREAM_PREFETCH_AHEAD: u64 = 5;
/// Maximum concurrent background prefetch requests per stream.
pub(crate) const STREAM_MAX_CONCURRENT_PREFETCH: usize = 5;
/// Maximum concurrent on-demand chunk requests per stream.
pub(crate) const STREAM_MAX_CONCURRENT_DEMAND: usize = 2;
/// Maximum ready chunks cached per stream.
pub(crate) const STREAM_MAX_CACHED_CHUNKS: usize = 20;
/// Maximum concurrent registered loopback streams.
pub(crate) const STREAM_MAX_STREAMS: usize = 6;
/// Maximum concurrent loopback connections across streams.
pub(crate) const STREAM_MAX_CONCURRENT_CONNECTIONS: usize = 32;
/// Maximum HTTP request-header bytes accepted by the loopback proxy.
pub(crate) const STREAM_MAX_HEADER_BYTES: usize = 16 * 1024;
/// Accept-poll delay for an immediately ready listener.
pub(crate) const STREAM_ACCEPT_IMMEDIATE_DELAY_MS: u64 = 0;
/// Accept-poll back-off after an accept error.
pub(crate) const STREAM_ACCEPT_ERROR_DELAY_MS: u64 = 50;
/// FB-12: three attempts with 200 ms then 500 ms backoff before a chunk
/// failure aborts the stream.
pub(crate) const STREAM_CHUNK_RETRY_POLICY: RetryPolicy = RetryPolicy {
    max_attempts: 3,
    initial_delay_ms: 200,
    max_delay_ms: 500,
    multiplier_x10: 25,
    jitter: false,
    honor_retry_after: false,
};

/// Bounded retries when mpv temporarily holds a subtitle file open.
pub(crate) const MPV_SUBTITLE_RENAME_RETRY_POLICY: RetryPolicy = RetryPolicy {
    max_attempts: 3,
    initial_delay_ms: 50,
    max_delay_ms: 200,
    multiplier_x10: 20,
    jitter: false,
    honor_retry_after: false,
};

/// A live list of one cloud folder for a library write or an undo ends here.
pub const LIBRARY_LIVE_LIST_MAX_PAGES: usize = 100;

// Site window (SBR-R8)
/// Wait between reads of a newly navigated JavLibrary document.
pub const SITE_WINDOW_LOAD_POLL_MS: u64 = 100;
/// Wait between retries while an old browser profile directory is released.
pub const SITE_WINDOW_FORGET_POLL_MS: u64 = 200;
/// Poll cadence for settling a page, waiting for the user and closing an idle window.
pub const SITE_WINDOW_POLL_MS: u64 = 500;
/// Upper bound for a window to report Destroyed and for a profile directory to be released.
pub const SITE_WINDOW_CLOSE_MS: u64 = 5_000;
/// Upper bound for one navigation to expose its new document.
pub const SITE_WINDOW_LOAD_MS: u64 = 10_000;
/// Upper bound for a check of JavLibrary to pass by itself; it was seen to take 10 s.
pub const SITE_WINDOW_SETTLE_MS: u64 = 30_000;
/// Idle lifetime of the hidden JavLibrary window after its last use.
pub const SITE_WINDOW_IDLE_MS: u64 = 300_000;
/// How long the user may take on a check or age question after pressing the button.
pub const SITE_WINDOW_OPEN_MS: u64 = 600_000;
/// How long an unanswered check keeps automatic work away from the site.
pub const SITE_WINDOW_BLOCKED_MS: u64 = 1_800_000;
/// How long a site that did not answer is not asked again.
pub const SITE_WINDOW_UNREACHABLE_MS: u64 = 300_000;

/// Maximum time for one sound extraction.
pub const SAI_SOUND_DECODE_TIMEOUT: Duration = Duration::from_secs(900);
/// Maximum time between decoder cancellation checks.
pub const SAI_SOUND_EVENT_WAIT: Duration = Duration::from_millis(100);
/// Bytes a decoded sound piece may be longer than its length says.
pub(crate) const SAI_SOUND_SPARE_BYTES: u64 = 4 * 1024 * 1024;
/// Stop using a sound link before its expiry.
pub const SAI_SOUND_LINK_MARGIN: Duration = Duration::from_secs(60);
/// Base time limit for one `whisper-cli` or VAD run, before scaling with sound length.
pub const SAI_WHISPER_BASE_TIMEOUT: Duration = Duration::from_secs(60);
/// Multiplier applied to the sound length when computing the `whisper-cli` timeout.
pub const SAI_WHISPER_TIMEOUT_FACTOR: u32 = 4;
/// Upper bound on one `whisper-cli` or VAD run timeout.
pub const SAI_WHISPER_MAX_TIMEOUT: Duration = Duration::from_secs(3_600);
/// Windows `CreateProcessW` refuses command lines longer than 32,767 UTF-16
/// units; second-pass `whisper-cli` batches stay below this limit (SAI-R10).
pub const SAI_WHISPER_MAX_CMD_UTF16: usize = 30_000;
/// Voice detector probability threshold (SAI-R10 a).
pub const SAI_VAD_THRESHOLD: f32 = 0.35;
/// Maximum number of voice places sampled to detect a round's language.
pub const SAI_LANGUAGE_PLACES: usize = 5;
/// Length of each voice place sampled to detect a round's language.
pub const SAI_LANGUAGE_PLACE_MS: u64 = 30_000;
/// RIFF/WAVE header size for 16 kHz mono 16-bit PCM pieces.
pub(crate) const SAI_WAV_HEADER_BYTES: usize = 44;
/// Buffer size for copying PCM slices into cut WAV pieces.
pub(crate) const SAI_WAV_COPY_BUF_BYTES: usize = 16 * 1024;
/// Bytes per sample for 16 kHz mono 16-bit PCM audio.
pub(crate) const SAI_WAV_BYTES_PER_SAMPLE: u64 = 2;
/// Bytes per millisecond for 16 kHz mono 16-bit PCM audio.
pub(crate) const SAI_WAV_BYTES_PER_MS: u64 = 32;
/// Maximum time to wait for `llama-server` to print its port and pass `/health` (SAI-R9).
pub const SAI_LLAMA_START_TIMEOUT: Duration = Duration::from_secs(120);
/// Polling policy for `llama-server` port discovery and `/health` readiness (BE-R2, SAI-R9).
pub(crate) const SAI_LLAMA_HEALTH_RETRY: RetryPolicy = RetryPolicy {
    max_attempts: 600,
    initial_delay_ms: 100,
    max_delay_ms: 250,
    multiplier_x10: 12,
    jitter: false,
    honor_retry_after: false,
};
/// Connect timeout (ms) for loopback calls to `llama-server`.
pub const SAI_LLAMA_CONNECT_TIMEOUT_MS: u64 = 5_000;
/// Request timeout (ms) for one `/v1/chat/completions` block translation.
pub const SAI_LLAMA_REQUEST_TIMEOUT_MS: u64 = 180_000;
/// Context window size passed as `-c` to `llama-server`.
pub const SAI_LLAMA_CONTEXT_TOKENS: u32 = 4_096;
/// Sampling parameters for Hy-MT3 (engines.md §4).
pub const SAI_LLAMA_TEMPERATURE: f64 = 0.7;
pub const SAI_LLAMA_TOP_P: f64 = 0.6;
pub const SAI_LLAMA_TOP_K: u32 = 20;
pub const SAI_LLAMA_REPEAT_PENALTY: f64 = 1.05;
/// Token limit formula for one translated block (grows with lines and chars).
pub const SAI_LLAMA_MAX_TOKENS_BASE: u32 = 64;
pub const SAI_LLAMA_MAX_TOKENS_PER_LINE: u32 = 32;
pub const SAI_LLAMA_MAX_TOKENS_PER_CHAR: u32 = 3;
pub const SAI_LLAMA_MAX_TOKENS_MIN: u32 = 128;
pub const SAI_LLAMA_MAX_TOKENS_CAP: u32 = 2_048;
/// Video memory budget for the translation model (S0: 5.7 GB, SAI-R9).
pub const SAI_VRAM_TRANSLATE_BYTES: u64 = 5_700_000_000;
/// Video memory budget for the speech model (S0: 2.0 GB, SAI-R9).
pub const SAI_VRAM_LISTEN_BYTES: u64 = 2_000_000_000;
/// Video memory margin kept free for the player (SAI-R9).
pub const SAI_VRAM_PLAYER_MARGIN_BYTES: u64 = 1_000_000_000;
/// Free video memory required to keep both engines loaded together (SAI-R9).
pub const SAI_VRAM_BOTH_ENGINES_BYTES: u64 =
    SAI_VRAM_TRANSLATE_BYTES + SAI_VRAM_LISTEN_BYTES + SAI_VRAM_PLAYER_MARGIN_BYTES;
/// Minimum interval between background video-memory reads while queried (SAI-R9).
pub const SAI_VRAM_REFRESH_INTERVAL: Duration = Duration::from_secs(30);
