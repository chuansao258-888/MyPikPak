//! Named limits and durations for the desktop crate (BE-R10 entry point).

use std::time::Duration;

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
