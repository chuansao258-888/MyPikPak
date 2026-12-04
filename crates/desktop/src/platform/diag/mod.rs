//! Diagnostics: stable operation counters/reports plus the debug-only
//! playback timelines (M8-R98 cold open, VWR-B13 switch).

mod report;
mod timeline;

pub use report::{count, record, record_detail, report};
pub use timeline::{
    PlaybackSwitchDiag, PlaybackTimelineOnce, playback_switch_bind, playback_switch_instance_id,
    playback_switch_native_mark, playback_switch_return, playback_switch_start,
    playback_timeline_mark, playback_timeline_mark_once, playback_timeline_open_start,
};
#[cfg(debug_assertions)]
pub use timeline::{playback_timeline_attach, playback_timeline_lines, playback_timeline_reset};
