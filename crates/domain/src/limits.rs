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
