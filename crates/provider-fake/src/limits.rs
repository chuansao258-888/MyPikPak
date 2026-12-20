//! Named limits and durations for the fake provider (BE-R10).
//! Single source for every literal limit that provider-fake modules used
//! inline; modules re-export these constants to keep their existing names and
//! paths. Values are frozen fixture semantics — never tune them in place.

// auth
pub const DEVICE_POLL_INTERVAL_SECS: u64 = 2;

// cloud
pub const CLOUD_PAGE_WIDTH: usize = 3;
pub const ARCHIVE_PAGE_WIDTH: usize = 4;

// playback
pub const DEMO_DURATION_MS: u64 = 60_000;
pub const RESUME_POSITION_MS: u64 = 15_000;

// search
pub const PAGE_WIDTH: usize = 6;
pub const PARTIAL_LIMIT_CHILDREN: usize = 200_500;
pub const SLOW_BUILD_PAGE_DELAY_MS: u32 = 250;

// share
pub const SHARE_PAGE_SIZE: usize = 4;

// transfers
pub const LINK_TTL_MS: u64 = 60_000;
pub const SLOW_CHUNK_DELAY_MS: u64 = 200;
pub const FOLDER_PAGE_WIDTH: usize = 4;
pub const UPLOAD_PART_BYTES: usize = 64 * 1024;
