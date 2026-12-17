//! Named limits and durations for the desktop crate (BE-R10).

use std::time::Duration;

const VIEWER_READY_FALLBACK_VALUE: u64 = 1_500;
const LANDSCAPE_DIMS_VALUE: (f64, f64) = (1320.0, 860.0);
const SMALLEST_VIEWER_DIM_VALUE: f64 = 480.0;
const VIEWER_OPEN_CEILING_VALUE: usize = 16;
const NFO_REWRITE_WAIT_VALUE: u64 = 2_000;
const HANDLES_TAKE_VALUE: usize = 500;
const HISTORY_DELETE_TAKE_VALUE: usize = 5_000;
const CLOSE_REQUEST_GRACE_VALUE: u64 = 2_000;

pub const VIEWER_READY_FALLBACK: Duration = Duration::from_millis(VIEWER_READY_FALLBACK_VALUE);
pub const LANDSCAPE_SIZE: (f64, f64) = LANDSCAPE_DIMS_VALUE;
pub const MIN_VIEWER_DIM: f64 = SMALLEST_VIEWER_DIM_VALUE;
pub const VIEWER_MAX_WINDOWS: usize = VIEWER_OPEN_CEILING_VALUE;
pub const NFO_REWRITE_DELAY: Duration = Duration::from_millis(NFO_REWRITE_WAIT_VALUE);
pub const HANDLES_MAX_ENTRIES: usize = HANDLES_TAKE_VALUE;
pub const HISTORY_DELETE_MAX_ENTRIES: usize = HISTORY_DELETE_TAKE_VALUE;
pub const CLOSE_REQUEST_GRACE: Duration = Duration::from_millis(CLOSE_REQUEST_GRACE_VALUE);
