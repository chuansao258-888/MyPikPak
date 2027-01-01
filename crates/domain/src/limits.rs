//! Shared named limits for values duplicated across crates (BE-R10). Each
//! constant lists the current sites that migrate in Phase 1b.

/// Default API page size (`100`).
/// Sites: `crates/provider-pikpak/src/ops/drive_read.rs:43`,
/// `crates/provider-pikpak/src/ops/folder_path.rs:15`,
/// `crates/provider-pikpak/src/ops/trash.rs:20`,
/// `crates/provider-pikpak/src/ops/cloud.rs:37`,
/// `crates/provider-pikpak/src/ops/share.rs:28`.
pub const API_PAGE_DEFAULT_ITEMS: u32 = 100;

/// Full-scan API page size (`500`).
/// Sites: `crates/provider-pikpak/src/ops/drive_read.rs:44-45`,
/// `crates/provider-pikpak/src/ops/archive/scan.rs:18`,
/// `crates/core/src/search/mod.rs:37,48`,
/// `crates/core/src/search/local/facet.rs:20`,
/// `crates/core/src/search/siblings.rs:7`,
/// `crates/core/src/collections/works/service.rs:15`,
/// `crates/storage-sqlite/src/store/library/discover.rs:53`,
/// `crates/storage-sqlite/src/store/search/siblings.rs:18`.
pub const API_PAGE_SCAN_ITEMS: u32 = 500;

/// Rows per SQL `IN (...)` chunk (`400`).
/// Sites: `crates/storage-sqlite/src/store/search/siblings.rs:15`,
/// `crates/storage-sqlite/src/store/search/browse/entries.rs:11`.
pub const SQL_IN_CHUNK_ROWS: usize = 400;

/// Maximum thumbnail/preview image size (`2 MiB`).
/// Sites: `crates/provider-pikpak/src/ops/drive_thumbs.rs:31`,
/// `crates/provider-pikpak/src/transport/content_http.rs:55`,
/// `crates/core/src/cloud/preview.rs:16`,
/// `crates/desktop/src/wiring/thumbnail_handles.rs:19`,
/// `crates/scrape/src/whatslink.rs:19`.
pub const THUMBNAIL_MAX_BYTES: u64 = 2 * 1024 * 1024;

/// Maximum display/file name length in UTF-16 code units (`200`).
/// Sites: `crates/core/src/transfers/state.rs:39` (`MAX_NAME_CHARS`),
/// `crates/core/src/cloud/state.rs:53,59`.
pub const NAME_MAX_UTF16: usize = 200;

/// Shared HTTP request timeout (`15 s`).
/// Sites: `crates/scrape/src/http.rs:13`,
/// `crates/core/src/library/scrape/throttle.rs:36`,
/// `crates/core/src/playback/open.rs:29`,
/// `crates/desktop/src/wiring/stream_proxy.rs:37`,
/// `crates/desktop/src/platform/mpv/swap.rs:244`.
pub const HTTP_REQUEST_TIMEOUT_MS: u64 = 15_000;

/// Longer request/backoff timeout (`30 s`).
/// Sites: `crates/desktop/src/platform/server_subtitle.rs:26`,
/// `crates/desktop/src/wiring/stream_proxy.rs:38`,
/// `crates/core/src/session/service.rs:210`.
pub const SLOW_OPERATION_TIMEOUT_MS: u64 = 30_000;

/// Maximum folder/archive walk depth (`32`).
/// Sites: `crates/provider-pikpak/src/ops/archive/scan.rs:22`,
/// `crates/provider-pikpak/src/ops/drive_read.rs:46`,
/// `crates/core/src/transfers/state.rs:30`.
pub const FOLDER_MAX_DEPTH: usize = 32;

/// Maximum subtitle file size (`2 MiB`).
/// Sites: `crates/scrape/src/subtitle/subtitlecat.rs:7`,
/// `crates/scrape/src/subtitle/xunlei.rs:9`.
pub const SUBTITLE_MAX_BYTES: usize = 2 * 1024 * 1024;

/// Maximum whatslink preview JSON body (`64 KiB`).
/// Sites: `crates/scrape/src/whatslink.rs:18`.
pub const WHATSLINK_JSON_MAX_BYTES: usize = 64 * 1024;

/// Per-request timeout for whatslink lookups (`6 s`).
/// Sites: `crates/scrape/src/whatslink.rs:17`.
pub const WHATSLINK_TIMEOUT_MS: u64 = 6_000;

/// Maximum submitted search keyword length (`128` chars).
pub const SEARCH_KEYWORD_MAX_CHARS: usize = 128;

/// Collection membership id chunk for `IN (...)` reads (`500`).
pub const COLLECTION_ENTRY_MEMBERSHIPS_CHUNK_ROWS: usize = 500;

/// Per-account folder display-mode cap (`2 000`) and trim target (`1 000`).
pub const FOLDER_DISPLAY_MODE_CAP_ROWS: i64 = 2_000;
pub const FOLDER_DISPLAY_MODE_KEEP_ROWS: i64 = 1_000;

/// Facet page snapshot row cap (`100`).
pub const FACET_PAGE_SNAPSHOT_MAX_ROWS: usize = 100;

/// Library discovery batch rows, subtree depth and ancestor-chain rounds.
pub const LIBRARY_DISCOVERY_BATCH_ROWS: usize = 500;
pub const LIBRARY_DISCOVERY_MAX_DEPTH: i64 = 8;
pub const LIBRARY_DISCOVERY_MAX_CHAIN_ROUNDS: usize = 10;

/// SQLite writer/read-pool configuration.
pub const STORE_BUSY_TIMEOUT_MS: u64 = 5_000;
pub const STORE_READ_POOL_SIZE: usize = 3;
/// QR-D1: a store job held at least this long records one diagnostic line.
pub const STORE_WRITER_HOLD_LOG_MS: u64 = 50;
/// QR-D1: a store job held at least this long is logged at WARN instead of DEBUG.
pub const STORE_WRITER_HOLD_WARN_MS: u64 = 250;
/// QR-D1: at most one line per call site in this interval.
pub const STORE_WRITER_LOG_RATE_MS: u64 = 10_000;
/// QR-D1: buffered lines kept for the desktop drain.
pub const STORE_WRITER_WATCH_CAP: usize = 64;
pub const STORE_WAL_SIZE_LIMIT_BYTES: i64 = 64 * 1024 * 1024;
pub const STORE_IDLE_CHECKPOINT_DELAY_MS: u64 = 30_000;
pub const STORE_IDLE_CHECKPOINT_MIN_MS: u64 = 1;
/// Yield between background purge chunks (`1 ms`).
pub const STORE_PURGE_CHUNK_YIELD_MS: u64 = 1;
/// Gate helper timeout for a held write transaction (`60 s`).
pub const STORE_GATE_WRITE_TIMEOUT_SECS: u64 = 60;

/// Search index purge chunk rows, location walk depth cap and FTS candidate cap.
pub const SEARCH_PURGE_CHUNK_ROWS: i64 = 1_000;
pub const SEARCH_LOCATION_WALK_DEPTH_CAP: usize = 64;
pub const SEARCH_FTS_CANDIDATE_LIMIT: usize = 5_000;
/// Strided rowid sample size for the cache-bytes estimate (SC-A2).
pub const SEARCH_CACHE_BYTES_SAMPLE_ROWS: i64 = 1024;
/// Upper bound for one sibling-name lookup batch (`500` ids).
pub const SEARCH_SIBLING_NAMES_MAX_IDS: usize = 500;
/// Upper bound for one `search_names_taken` lookup batch (`500` items).
pub const SEARCH_NAMES_TAKEN_MAX_ITEMS: usize = 500;
/// At most this many numbered candidates are tried before giving no suggestion.
pub const SUGGESTED_NAME_MAX_CANDIDATES: usize = 100;

/// Thumbnail-link store chunk sizes and URL length cap.
pub const THUMBNAIL_LINK_LOAD_ID_CHUNK_ROWS: usize = 200;
pub const THUMBNAIL_LINK_PURGE_CHUNK_ROWS: usize = 1_000;
pub const THUMBNAIL_LINK_PUT_CHUNK_ROWS: usize = 500;
pub const THUMBNAIL_LINK_MAX_URL_LEN: usize = 4_096;

/// Scrape JPEG decode bounds (cover/reference/mark and actor photo gates).
pub const SCRAPE_IMAGE_MAX_SIDE: u32 = 8192;
pub const SCRAPE_IMAGE_MAX_ALLOC_BYTES: u64 = 96 * 1024 * 1024;
/// COV-2 c: a cover on the site of a maker is at least this high.
pub const SCRAPE_MAKER_COVER_MIN_HEIGHT: u32 = 300;
/// SRC-M1: how much of the time of one look-up (15 s, waits for a lane not
/// counted) each station of a censored work leaves to what follows it: DMM to the
/// maker, JavLibrary and JavDB, the maker to JavLibrary and JavDB, and JavDB,
/// when it only fills the empty fields of a hit, to the cover. So DMM ends at
/// 7 s, the maker at 10 s, a filling JavLibrary or JavDB at 11 s; a JavDB that
/// is asked for the work itself has the rest.
pub const SCRAPE_DMM_LEAVES_MS: u64 = 8_000;
pub const SCRAPE_MAKER_LEAVES_MS: u64 = 5_000;
/// R6-5: the maker's own share of the look-up, so 5 s at most and never past 10 s.
pub const SCRAPE_MAKER_SHARE_MS: u64 = 5_000;
/// JavLibrary ends at 12 s and leaves the rest to JavDB.
pub const SCRAPE_JAVLIBRARY_LEAVES_MS: u64 = 3_000;
pub const SCRAPE_FILL_LEAVES_MS: u64 = 4_000;
/// SRC-M1 h, R6-10: the share of the maker in the 6 s of a cover; 2.5 s are JavDB's.
pub const SCRAPE_MAKER_COVER_SHARE_MS: u64 = 3_500;
/// R6-5: what the maker's cover step leaves of the 15 s to JavDB's picture, so it
/// ends at 12.5 s even when its share is not over.
pub const SCRAPE_JAVDB_PICTURE_LEAVES_MS: u64 = 2_500;
pub const SCRAPE_MARK_MAX_SIDE: u32 = 4096;
pub const SCRAPE_MARK_MAX_ALLOC_BYTES: u64 = 64 * 1024 * 1024;
pub const ACTOR_PHOTO_DECODE_MAX_ALLOC_BYTES: u64 = 64 * 1024 * 1024;

/// SCR-R3: most DMM details asked for ids the search did not name.
pub const SCRAPE_DMM_KNOWN_ID_DETAILS: usize = 2;

/// APH actor photos: freshness, input/output caps, batching and pacing.
pub const JAVDB_LOGIN_STREAK_LIMIT: u32 = 3;
pub const ACTOR_PHOTO_JAVDB_WORKS_PER_HOUR: usize = 2;
pub const JAVDB_DOOR_MS: u64 = 60 * 60 * 1_000;
pub const ACTOR_PHOTO_NONE_FRESH_MS: i64 = 30 * 86_400 * 1_000;
pub const ACTOR_PHOTO_MAX_BYTES: usize = 48 * 1024;
pub const ACTOR_PHOTO_MAX_BODY_BYTES: usize = 256 * 1024;
pub const ACTOR_PHOTO_MIN_SIDE: u32 = 60;
pub const ACTOR_PHOTO_MAX_SIDE: u32 = 1_000;
pub const ACTOR_PHOTO_RESIZE_SIDE: u32 = 300;
pub const ACTOR_PHOTO_BATCH_ACTORS: usize = 500;
pub const ACTOR_PHOTO_URL_BATCH: usize = 100;
pub const ACTOR_PHOTO_WORKS_PER_ACTOR: usize = 3;
pub const ACTOR_PHOTO_MAX_FAILURES: u8 = 3;
/// At most 4 progress events per second.
pub const ACTOR_PHOTO_EVENT_INTERVAL_MS: u64 = 250;
// LUP L1: large uploads, one bound for the disk scan and the admission
/// LUP-B10: a drop whose folders hold more than this many files together
/// becomes one job per top folder; the classification count stops at +1.
pub const UPLOAD_JOB_CLASSIFY_FILES: usize = 500;
pub const UPLOAD_JOB_MAX_FOLDERS: usize = 2_000;
pub const UPLOAD_JOB_MAX_FILES: usize = 500_000;
/// Plan §6: more than 50 000 entries in ONE directory is refused.
pub const UPLOAD_JOB_MAX_DIR_ENTRIES: usize = 50_000;

/// Per-message byte cap before a diagnostic log line is truncated.
pub const DIAG_MAX_MESSAGE_BYTES: usize = 512;

/// CLI: the largest frame on the pipe, the rows of one event, the items of one
/// writing command and the rows of a list without `--limit`.
pub const CONTROL_FRAME_MAX_BYTES: usize = 1024 * 1024;
pub const CONTROL_EVENT_MAX_ROWS: usize = 500;
pub const CONTROL_WRITE_MAX_ITEMS: usize = 1_000;
pub const CONTROL_LIST_DEFAULT_ROWS: u32 = 100;
/// CLI-R10: sizes are parsed and shown in binary steps of 1024 bytes.
pub const CONTROL_SIZE_STEP: u64 = 1_024;
/// CLI: minimum interval between streamed transfer updates while waiting.
pub const CONTROL_WAIT_EVENT_INTERVAL_MS: u64 = 250;
/// CLI: how long the client tries the pipe after it has started the app.
pub const CONTROL_CONNECT_TIMEOUT_MS: u64 = 15_000;
/// CLI library lookup page bounds.
pub const LIBRARY_ENTITY_PAGE_MAX: u32 = 500;
pub const LIBRARY_WORKS_PAGE_MAX: u32 = 96;
/// CLI-R17 `find`: keep a bounded heap below this result limit, else sort all.
pub const SEARCH_FIND_HEAP_CAP_THRESHOLD: usize = 10_000;
/// CLI-R17 `find <folder>`: walk subfolders via `idx_search_entries_folder` and
/// read direct children via `idx_search_entries_parent` while the tree stays
/// below this folder count; larger subtrees fall back to one pass.
pub const SEARCH_FIND_FOLDER_WALK_MAX: usize = 2_000;

/// Per-account in-memory external share handle cap (LC-116).
pub const SHARED_HANDLE_CAP: usize = 16;
