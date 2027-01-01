//! Named limits, durations and retry parameters for the core crate (BE-R10).
//! Single source for every literal limit that core modules used inline; modules
//! re-export or import these constants to keep their existing names and paths.

use mypikpak_domain::retry::RetryPolicy;

// clipboard
pub const DISPLAY_NAME_MAX_CHARS: usize = 80;
pub const FOCUS_READ_INTERVAL_MS: i64 = 2_000;
pub const MAX_CLIPBOARD_CHARS: usize = 4096;
pub const MAX_CLIPBOARD_LINKS: usize = 20;
pub const MAX_POPUP_LINKS: usize = 5;
pub const PASSCODE_MAX: usize = 10;
pub const PASSCODE_MIN: usize = 4;
pub const POPUP_DEDUP_WINDOW_MS: i64 = 43_200_000;

// cloud
/// CLD-LINK-R3: unified cloud link length cap across precheck, clipboard and submit.
pub const CLOUD_LINK_MAX_CHARS: usize = 16_384;
pub const MAX_ARCHIVE_PATH_CHARS: usize = 1024;
pub const MAX_ARCHIVE_PATHS: usize = 4096;
/// UI-64: every snapshot carries the finished tasks, so the list stays short.
pub const MAX_CLOUD_FINISHED: usize = 256;
pub const MAX_CLOUD_LINES: usize = 64;
pub const MAX_CLOUD_TERMINAL_BASELINE: usize = 4096;
pub const MAX_LIST_PAGES: usize = 8;
pub const MAX_PRECHECK_LINES: usize = 128;
pub const MAX_TAR_ENTRIES: usize = 1000;
pub const POLL_INTERVAL_MS: u64 = 15_000;
pub const PREVIEW_MAX_FILE_COUNT: u64 = 1_000_000;
pub const PREVIEW_MAX_SAFE_INTEGER: u64 = 9_007_199_254_740_992;
pub const PREVIEW_NAME_MAX_CHARS: usize = 160;
pub const TAR_STATUS_CONCURRENCY: usize = 4;
/// LC-36: official 10 MiB torrent file limit and bounded bencode nesting depth.
pub const TORRENT_MAX_BYTES: usize = 10 * 1024 * 1024;
pub const TORRENT_MAX_DEPTH: usize = 64;

// collections
pub const MAX_RECURSIVE_COVER_DEPTH: usize = 4;
pub const MAX_SUBFOLDERS_PER_NODE: usize = 12;
pub const SUMMARY_CHILD_LIMIT: usize = 200;

// drive
pub const DISPLAY_MODE_CAP: usize = 2_000;
pub const RECONCILE_WALK_MAX: usize = 10_000;
pub const WRITE_BATCH_MAX: usize = 128;
pub const WRITE_LEDGER_CAPACITY: usize = 512;

// duplicates
pub const VERIFY_BATCH_SIZE: usize = 8;
pub const DUPLICATE_KEEP_RULES_MAX: usize = 20;
pub const DUPLICATE_PENDING_CANCELS_MAX: usize = 64;

// library
/// L10: a patch burst is coalesced before one parents sync runs.
pub const PARENTS_SYNC_DEBOUNCE_MS: u64 = 2_000;
pub const LIBRARY_ROOT_BATCH_MAX: usize = 100;
pub const LIBRARY_TAG_WORKS_MAX: usize = 500;
pub const SUBTITLE_MAX_ATTEMPTS: u32 = 3;
/// LIB-B34/B37/B38/B39 organize limits.
pub const LIBRARY_ORGANIZE_MAX_PICKED: usize = 100;
pub const LIBRARY_ORGANIZE_MAX_DEPTH: usize = 3;
pub const LIBRARY_ORGANIZE_MAX_FAILURES: u32 = 5;
pub const LIBRARY_ORGANIZE_PAGE_SIZE: u32 = 100;
pub const LIBRARY_ORGANIZE_PAGE_MAX: u32 = 200;
pub const LIBRARY_ORGANIZE_NAME_FIT_SCORE: f32 = 0.35;
pub const LIBRARY_ORGANIZE_NAME_BETTER_MARGIN: f32 = 0.2;
/// LIB-B45: the default waits of 1st, 2nd and later refusals in a row (ms).
pub const LIBRARY_ORGANIZE_RATE_LIMIT_WAIT_MS: [u64; 3] = [60_000, 120_000, 300_000];
/// LIB-B45: the fifth refusal in a row stops the run.
pub const LIBRARY_ORGANIZE_RATE_LIMIT_MAX_REFUSALS: u32 = 5;
/// LIB-B44: most ids of one batch move request.
pub const LIBRARY_ORGANIZE_MOVE_BATCH: usize = 100;
/// LIB-B44: a group with more loose entries lists the parent instead of heads.
pub const LIBRARY_ORGANIZE_LIST_THRESHOLD: usize = 20;
/// LIB-B68/B70: most folders that one preview, run or undo reads into the index.
pub const LIBRARY_ORGANIZE_READ_MAX: usize = 40;
/// LIB-B68: folders that a preview reads at the same time.
pub const LIBRARY_ORGANIZE_READ_PARALLEL: usize = 3;
/// LIB-B53: maximum issues and undo-left items returned in organize status.
pub const LIBRARY_ORGANIZE_STATUS_ITEMS_MAX: usize = 200;

// playback
pub const AUTO_SUBTITLE_CACHE_BYTES: usize = 8 * 1024 * 1024;
pub const CLEAR_TOKEN_LIMIT: usize = 64;
pub const FILM_PAGE_CAP: usize = 200;
pub const FILM_QUEUE_LIMIT: usize = 5_000;
/// History server list cap and event deletion batch (TOP-PR-3).
pub const HISTORY_DELETE_EVENT_BATCH: usize = 100;
pub const HISTORY_MAX_LIST_PAGES: usize = 1_000;
pub const HISTORY_RESUME_TIMEOUT_MS: u64 = 1_500;
pub const IMAGE_BYTE_CACHE_MAX_BYTES: usize = 128 * 1024 * 1024;
pub const IMAGE_BYTE_CACHE_MAX_ENTRIES: usize = 64;
pub const IMAGE_MAX_BYTES: usize = 64 * 1024 * 1024;
pub const MAX_PENDING_EVENTS: usize = 64;
pub const REPORT_INTERVAL_MS: u64 = 5_000;
pub const SERVER_SUBTITLE_MATCH_LIMIT: usize = 32;
pub const SUBTITLE_GRANT_LIMIT: usize = 16;
pub const SUBTITLE_MAX_BYTES: usize = 4 * 1024 * 1024;
pub const TEXT_MAX_BYTES: usize = 2 * 1024 * 1024;
pub const THUMB_MAX_BYTES: usize = 1024 * 1024;
pub const TICK_THROTTLE_MS: i64 = 250;
pub const WORK_COVER_ORIGINAL_MAX_BYTES: usize = 32 * 1024 * 1024;

// AI subtitles (SAI)
/// Length of the first, the second and every later round.
pub const SAI_FIRST_ROUND_MS: u64 = 60_000;
pub const SAI_SECOND_ROUND_MS: u64 = 180_000;
pub const SAI_LATER_ROUND_MS: u64 = 600_000;
/// A rest of the film shorter than this is no round of its own.
pub const SAI_ROUND_MIN_MS: u64 = 1_000;
/// A round ends in a silence of at least this length: whisper.cpp leaves the
/// marks out of all lines when the sound begins in the middle of a word.
pub const SAI_ROUND_END_SILENCE_MS: u64 = 300;
/// Language votes must reach this sum, and twice every other language's sum,
/// before later rounds stop searching for the spoken language.
pub const SAI_LANGUAGE_SURE_SUM: f32 = 3.0;
/// Milliseconds of finished film worth one prior vote when a run resumes.
pub const SAI_LANGUAGE_MS_PER_VOTE: f32 = 600_000.0;
/// Prior vote given to a language hinted by the film name.
pub const SAI_LANGUAGE_HINT_VOTE: f32 = 1.5;
/// Lines per minute at which a round's language votes count at full weight.
pub const SAI_LANGUAGE_LINES_PER_MINUTE: f32 = 5.0;
/// SAI-R5: a seek further than this outside the finished part moves the start.
pub const SAI_SEEK_MOVES_START_MS: u64 = 60_000;
/// Lines of one block for the translator, and the lines before it as background.
/// The first block after a start or a seek is short, so that a line shows soon.
pub const SAI_FIRST_BLOCK_LINES: usize = 4;
pub const SAI_BLOCK_LINES: usize = 12;
pub const SAI_BACKGROUND_LINES: usize = 4;
/// SAI-R10 b: a good line lasts at most this long or has at least this many signs
/// per second. The second pass hears pieces of at most `SAI_SECOND_PASS_PIECE_MS`
/// and keeps lines above this confidence.
pub const SAI_GOOD_LINE_MAX_MS: u64 = 8_000;
pub const SAI_GOOD_LINE_SIGNS_PER_SECOND: f32 = 1.5;
pub const SAI_SECOND_PASS_PIECE_MS: u64 = 10_000;
pub const SAI_SECOND_PASS_MIN_CONFIDENCE: f32 = -0.8;
/// Measured 2026-12-29: a voice shorter than MIN is left alone; places closer
/// than JOIN_GAP become one piece of at most JOIN_MAX; nobody speaks more than
/// MAX_SIGNS per second, the length of the line counted with SLACK.
pub const SAI_SECOND_PASS_MIN_MS: u64 = 500;
pub const SAI_SECOND_PASS_JOIN_GAP_MS: u64 = 400;
pub const SAI_SECOND_PASS_JOIN_MAX_MS: u64 = 9_000;
pub const SAI_SECOND_PASS_MAX_SIGNS_PER_SECOND: f32 = 14.0;
pub const SAI_SECOND_PASS_SLACK_MS: u64 = 300;
/// SAI-R10 c: so many equal lines in a row, or one word so many times in one
/// line, are a loop of the engine.
pub const SAI_LOOP_LINES: usize = 3;
pub const SAI_LOOP_WORDS: usize = 8;
/// SAI-R10 f: a longer line is cut; without a mark each side keeps MIN signs.
pub const SAI_CUT_LINE_MS: u64 = 7_000;
pub const SAI_CUT_LINE_SIGNS: usize = 42;
pub const SAI_CUT_SIDE_MIN_SIGNS: usize = 4;
/// SAI-R10 d: a line stands `max(LINE_MIN, LINE_BASE + signs * LINE_PER_SIGN)`.
pub const SAI_LINE_MIN_MS: u64 = 2_000;
pub const SAI_LINE_BASE_MS: u64 = 1_500;
pub const SAI_LINE_PER_SIGN_MS: u64 = 220;
/// At most one reload of the shown subtitle in this time.
pub const SAI_RELOAD_INTERVAL_MS: u64 = 2_000;
/// Minimum interval between position notifications sent to the playback observer.
pub const SAI_OBSERVER_POSITION_INTERVAL_MS: i64 = 1_000;
/// SAI-R9: the engines end after this idle time; no start on battery below this.
pub const SAI_ENGINE_IDLE_MS: u64 = 60_000;
pub const SAI_MIN_BATTERY_PERCENT: u8 = 30;
/// Runs that wait at once, and ended runs whose state is kept in memory.
pub const SAI_QUEUE_MAX: usize = 200;
/// SAI-R6: `<stem>.<lang>.srt`, then `.2` up to this number.
pub const SAI_FILE_NAMES_MAX: usize = 99;
/// The lines of a run are deleted this long after their last use.
pub const SAI_RUN_KEEP_MS: i64 = 30 * 86_400 * 1_000;
/// A language code is one tag of the file name; VWR-B19 pairs up to 12 signs.
pub const SAI_LANGUAGE_CODE_MAX_CHARS: usize = 12;
/// SAI-R6: max upload tries for one run (`<run id>`, `<run id>.2`, … up to this).
pub const SAI_UPLOAD_MAX_TRIES: u32 = 20;

// search
pub const DEFAULT_FOLDER_STATS_MAX_ROWS: u64 = 2_000_000;
pub const DEFAULT_FOLDER_STATS_TIMEOUT_MS: u64 = 3_000;
pub const DRIVE_CHANGE_CHANNEL_CAPACITY: usize = 16;
pub const FOLDER_RECONCILE_MAX_ATTEMPTS: u32 = 3;
pub const FOLDER_RECONCILE_SETTLE_MS: u32 = 250;
pub const FULL_REBUILD_AFTER_MS: i64 = 3 * 24 * 60 * 60 * 1000;
pub const INDEX_DIRECTORY_LIMIT: u64 = 1_000;
pub const INDEX_ENTRY_LIMIT: u64 = 5_000_000;
pub const L3_MAX_RETRIES: u8 = 10;
pub const L3_RETRY_DELAY_MS: u32 = 2_000;
pub const L3_SIDE_EFFECT_COALESCE_MS: i64 = 2_000;
pub const L3_THROTTLE_MS: i64 = 1_000;
pub const LEGACY_EPOCH_THRESHOLD_MS: i64 = 1_000_000_000_000;
pub const L2_MAX_ENTRIES_PER_ACCOUNT: usize = 10_000;
pub const LOCAL_FACET_FIRST_PAGE: usize = 100;
pub const LOCAL_FOLDER_FIRST_PAGE: usize = 200;
pub const LOCAL_FOLDER_NEXT_PAGE: usize = 400;
pub const MAX_BACKGROUND_ATTEMPTS: u8 = 2;
pub const MAX_PREVIEW_TILES: usize = 3;
pub const MAX_RECENT_CHAIN_IDS: usize = 20_000;
pub const MAX_RECENT_CHAINS: usize = 8;
pub const RECENT_SERVER_CHAIN_MAX: usize = 20_000;
pub const RECENT_WINDOW_MS: i64 = 30 * 86_400 * 1_000;
pub const RECONCILE_COOLDOWN_MS: i64 = 30_000;
pub const SCOPE_CAPACITY: usize = 256;
pub const SEARCH_HISTORY_LIMIT: usize = 20;
pub const SEARCH_PAGE_SIZE: u64 = 50;
pub const UPLOAD_REFRESH_COALESCE_MS: u32 = 300;
pub const UPLOAD_REFRESH_KEYS_MAX: usize = 256;

// session
pub const SESSION_RESTORE_BASE_BACKOFF_MS: u64 = 1_000;
pub const SESSION_RESTORE_MAX_BACKOFF_MS: u64 = 30_000;

// settings
pub const DEFAULT_MAX_CONCURRENT_DOWNLOADS: i64 = 5;
pub const DEFAULT_MAX_CONCURRENT_UPLOADS: i64 = 5;
pub const MAX_CONCURRENT_DOWNLOADS: i64 = 5;
pub const MAX_CONCURRENT_UPLOADS: i64 = 10;
pub const DEFAULT_MAX_CONCURRENT_TRANSFERS: i64 = DEFAULT_MAX_CONCURRENT_DOWNLOADS;
pub const MAX_RATE_LIMIT_KIB: i64 = 1_048_576;
pub const MAX_VALUE_JSON_BYTES: usize = 16_384;

// share
pub const MAX_LEDGER: usize = 512;
pub const MAX_TICKETS: usize = 128;
pub const OBSERVATION_MAX_PAGES: usize = 4097;
pub const SHARE_BATCH_MAX: usize = 128;
pub const SHARE_SAVE_MAX: usize = 2_000;

// shared
pub const MAX_CHAINS: usize = 16;
pub const MAX_CURSORS: usize = 4096;
pub const MAX_UPSTREAM_BYTES: usize = 4096;
pub const PAGE_SNAPSHOT_MAX_BYTES: usize = 512 * 1024;

// tasks
/// Grace period a cancelled task gets to stop cooperatively before the
/// registry falls back to aborting it.
pub const CANCEL_GRACE_WAIT_MS: u64 = 250;
/// Global deadline for shutting down or cancelling a scope: exit never waits
/// longer than this for misbehaving tasks or OS threads.
pub const SHUTDOWN_DEADLINE_MS: u64 = 2_000;
/// Poll interval for waiting on a stoppable OS thread after `stop()`.
pub const OS_STOP_POLL_INTERVAL_MS: u64 = 10;

// thumbnails
pub const DEFAULT_THUMBNAIL_DISK_CAP_BYTES: u64 = 512 * 1024 * 1024;
pub const DEFAULT_THUMBNAIL_MEM_CAP_BYTES: usize = 64 * 1024 * 1024;
pub const DEFAULT_THUMBNAIL_MEM_CAP_ITEMS: usize = 2_048;
pub const DIRECT_CLASSIFY_BUDGET_MS: u64 = 30;
pub const THUMBNAIL_CONCURRENCY: usize = 32;
pub const THUMBNAIL_ORIGINAL_FALLBACK_MAX_BYTES: usize = 4 * 1024 * 1024;

// timing
pub const DIRECT_BREAKER_PAUSE_MS: u64 = 300_000;
pub const DIRECT_BREAKER_WINDOW_MS: u64 = 30_000;
pub const FOREGROUND_YIELD_MS: u64 = 250;
pub const OPEN_GATE_PERMITS: usize = 1;
pub const PLAYBACK_DESCRIPTOR_TTL_MS: u64 = 60_000;
/// PLN-1: upper bound for requesting a fresh link on a network-failure reconnect.
pub const PLAYBACK_RECONNECT_LINK_TIMEOUT_MS: u64 = 8_000;
/// LC-76 e: playback counts as recovered after this much beyond the place of the failure.
pub const PLAYBACK_RECOVERED_AFTER_MS: u64 = 5_000;
pub const PREPARE_WAIT_MAX_MS: u64 = 10_000;
pub const SCOPE_GATE_PERMITS: usize = 1;
pub const SCRAPE_THROTTLE_BACKOFF_BASE_SECS: u64 = 3;
pub const SCRAPE_THROTTLE_MAX_RETRIES: u32 = 4;
pub const LIBRARY_SCRAPE_MAX_FOLDERS: usize = 500;
pub const LIBRARY_SCRAPE_JOB_MAX_FOLDERS: usize = 10_000;
pub const LIBRARY_SCRAPE_OPEN_WORKS: usize = 4;
pub const LIBRARY_SCRAPE_MEMORY_WORKS: usize = 1_000;
/// Ruling 1: open scrape previews and organize plans stay alive for 10 min unused.
pub const LIBRARY_IDLE_KEEP_MS: i64 = 600_000;
/// LC-40: manual code length cap (characters).
pub const LIBRARY_MANUAL_CODE_MAX_CHARS: usize = 40;
/// LIB-B69: a direct video counts for the work's number at 10 % of the largest.
pub const LIBRARY_VIDEO_SHARE_PERCENT: i64 = 10;
pub const SCRAPE_THROTTLE_SPACING_MS: u64 = 1_500;
pub const SCRAPE_JAVDB_THROTTLE_SPACING_MS: u64 = 5_000;
pub const SCRAPE_JAVLIBRARY_THROTTLE_SPACING_MS: u64 = 5_000;
/// LC-98 R2: at most this many unphotographed performers are asked per write.
pub const SCRAPE_ACTOR_PHOTO_NAMES_PER_WORK: usize = 3;
/// LC-98 R2: all name lookups of one write share this budget.
pub const SCRAPE_ACTOR_PHOTO_BUDGET_MS: u64 = 10_000;
/// LC-98 R1: the longest trimmed performer name sent to DMM.
pub const SCRAPE_ACTOR_PHOTO_SEARCH_MAX_CHARS: usize = 40;
/// FB-05: hard wall-clock cap for scraping one library item.
#[allow(dead_code)]
pub const SCRAPE_ITEM_BUDGET_MS: u64 = 15_000;
/// Number of the look-up a row of a scrape job starts with (LIB-B31).
pub const SCRAPE_FIRST_ATTEMPT: u32 = 1;
/// FB-05: per-item wall-clock cap for cover probe fallbacks.
#[allow(dead_code)]
pub const SCRAPE_COVER_PROBE_BUDGET_MS: u64 = 6_000;
/// FB-05: maximum unlearned DMM prefix fallback probes per item.
#[allow(dead_code)]
pub const SCRAPE_DMM_FALLBACK_PROBES: usize = 4;
/// FB-05: throttle spacing for DMM static CDN image probes (`pics.dmm.co.jp`).
#[allow(dead_code)]
pub const SCRAPE_CDN_THROTTLE_SPACING_MS: u64 = 250;
/// FB-05: throttle spacing for the DMM GraphQL API lane.
#[allow(dead_code)]
pub const SCRAPE_API_THROTTLE_SPACING_MS: u64 = 1_000;
pub const SUBTITLE_RETRY_INITIAL_DELAY_MS: u64 = 500;
pub const SUBTITLE_RETRY_MAX_DELAY_MS: u64 = 1_000;
pub const SUBTITLE_RETRY_POLICY: RetryPolicy = RetryPolicy {
    max_attempts: SUBTITLE_MAX_ATTEMPTS,
    initial_delay_ms: SUBTITLE_RETRY_INITIAL_DELAY_MS,
    max_delay_ms: SUBTITLE_RETRY_MAX_DELAY_MS,
    multiplier_x10: 20,
    jitter: false,
    honor_retry_after: false,
};
pub const SUBTITLE_SERVER_DWELL_MS: u64 = 800;
pub const UPLOAD_OUTCOME_WAIT_MS: u64 = 300_000;
pub const VOLUME_WRITE_DELAY_MS: u64 = 300;

// transfers
pub const CHECKPOINT_BYTES: u64 = 16 * 1024 * 1024;
pub const CHECKPOINT_INTERVAL_MS: u64 = 5_000;
pub const MAX_ACTIVE_DOWNLOADS: usize = DEFAULT_MAX_CONCURRENT_DOWNLOADS as usize;
pub const MAX_BURST_BYTES: u64 = 8 * 1024 * 1024;
pub const MAX_CANDIDATE_ATTEMPTS: u32 = 100;
pub const MAX_CHUNK_BYTES: u64 = 64 * 1024;
pub const MAX_FOLDER_FILES: usize = 5_000;
pub const MAX_GLOBAL_DOWNLOAD_CONNECTIONS: usize = 12;
pub const MAX_GLOBAL_UPLOAD_CONNECTIONS: usize = 12;
pub const MAX_GLOBAL_UPLOAD_IN_FLIGHT_BYTES: usize = 96 * 1024 * 1024;
pub const MAX_SEGMENT_RETRIES: u32 = 3;
pub const MAX_SESSION_RESTARTS: u32 = 2;
pub const MAX_SOURCE_BYTES: u64 = 1 << 40;
pub const MAX_UPLOAD_PART_PARALLELISM: usize = 5;
pub const MIN_BURST_BYTES: u64 = 64 * 1024;
pub const OSS_PART_MAX_BYTES: u64 = 5 * 1024 * 1024 * 1024;
pub const PART_RETRY_BASE_MS: u64 = 1_000;
pub const PART_RETRY_CAP_MS: u64 = 16_000;
pub const PROGRESS_TICK_MS: u64 = 250;
pub const SEGMENT_THRESHOLD_BYTES: u64 = 64 * 1024 * 1024;
pub const UPLOAD_AUTO_RECONCILE_DELAY_MS: u64 = 10_000;
/// LC-35: starts of the app after which an upload cleanup that never got an
/// answer of the server is given up.
pub const UPLOAD_CLEANUP_MAX_STARTS: u32 = 5;
pub const UPLOAD_AUTO_RETRY_DELAY_MS: [u64; 3] = [5_000, 15_000, 45_000];
pub const UPLOAD_PART_MAX_RETRIES: u32 = 5;
pub const UPLOAD_RETRY_BACKOFF_MS: [u64; 4] = [1_000, 2_000, 4_000, 8_000];
/// LUP-B05: bounded ring capacity for redacted upload admission lines.
pub const UPLOAD_ADMISSION_DIAG_CAP: usize = 64;
// LUP L1 folder jobs
/// LUP-B11: at most 300 job files are tasks at once; under 150 the feeder
/// reads the next portion of 150.
pub const UPLOAD_JOB_TASK_CAP: usize = 300;
pub const UPLOAD_JOB_FEED_LOW: usize = 150;
pub const UPLOAD_JOB_PORTION: usize = 150;
/// LUP-B15: a job stops after 100 final failures in a row or 1 000 in all.
pub const UPLOAD_JOB_FAILURE_STREAK: u32 = 100;
pub const UPLOAD_JOB_FAILURE_TOTAL: u64 = 1_000;
/// LUP-B17: the filling folder is listed at most every 10 s while open.
pub const UPLOAD_JOB_LIST_MIN_INTERVAL_MS: u64 = 10_000;
/// LUP-B33: folders events coalesce to one update per 500 ms.
pub const UPLOAD_FOLDERS_FLUSH_MS: u64 = 500;
/// Wire §9: time left comes from the last 5 min, not before 1 min has passed.
pub const UPLOAD_FOLDERS_SPEED_WINDOW_MS: u64 = 300_000;
pub const UPLOAD_FOLDERS_ETA_MIN_MS: u64 = 60_000;
/// A job with open files counts as sending this long after its last one.
pub const UPLOAD_FOLDERS_SENDING_HOLD_MS: u64 = 60_000;
pub const UPLOAD_FOLDER_FAILURES_PAGE: u32 = 100;
// LUP L2 one pace for all uploads
/// LUP-B22: a refusal without `Retry-After` closes the gate for 30 s, doubled
/// at each refusal in a row up to 10 min.
pub const UPLOAD_PACE_CLOSED_MS: u64 = 30_000;
pub const UPLOAD_PACE_CLOSED_MAX_MS: u64 = 600_000;
/// LUP-B22: the longest `Retry-After` the gate believes.
pub const UPLOAD_PACE_RETRY_AFTER_MAX_MS: u64 = 3_600_000;
/// LUP-B22: the distance between two creates after the first refusal, its
/// upper end, and the distance under which there is none any more.
pub const UPLOAD_PACE_DISTANCE_MS: u64 = 1_000;
pub const UPLOAD_PACE_DISTANCE_MAX_MS: u64 = 30_000;
pub const UPLOAD_PACE_DISTANCE_MIN_MS: u64 = 250;
/// LUP-B22: good files after which the distance shrinks by a quarter.
pub const UPLOAD_PACE_SHRINK_FILES: u32 = 200;
/// LUP-B21: one part in ten of a quota stays free; a quota never holds the
/// next create back longer than 10 min.
pub const UPLOAD_PACE_QUOTA_FREE_PART: u64 = 10;
pub const UPLOAD_PACE_QUOTA_DISTANCE_MAX_MS: u64 = 600_000;
/// LUP-B24: failures of the network in a row that close the gate, and the
/// time to the next test.
pub const UPLOAD_PACE_NETWORK_FAILURES: usize = 3;
pub const UPLOAD_PACE_NETWORK_TEST_MS: u64 = 30_000;
/// LUP-B29: a server error on this many different files with none stored in
/// between is taken as a refusal.
pub const UPLOAD_PACE_BROKEN_FILES: usize = 3;
/// LUP-B29: a job whose own list fails this often, each time after files of
/// others went through, stops alone.
pub const UPLOAD_JOB_LIST_FAILURES_MAX: u32 = 3;
/// LUP-B25: one file as a test of the daily number every 60 min.
pub const UPLOAD_PACE_DAILY_TEST_MS: u64 = 3_600_000;
/// LUP-B28: longest single sleep of a pace wait before re-checking the wall clock.
pub const UPLOAD_PACE_SLEEP_STEP_MS: u64 = 30_000;
pub const WRITE_BUFFER_BYTES: usize = 2 * 1024 * 1024;

// trash
pub const DISCOVERY_MAX_ITEMS: usize = 100_000;
pub const DISCOVERY_MAX_PAGES: usize = 64;
pub const MAX_TOKENS: usize = 128;
pub const TRASH_BATCH_MAX: usize = 128;

pub const LIBRARY_ORGANIZE_FOLDER_ID_PREFIX: usize = 8;
