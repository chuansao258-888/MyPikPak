//! Diagnostics: stable operation counters/reports, rolling file logs, plus
//! the debug-only playback timelines (M8-R98 cold open, VWR-B13 switch).

mod event;
mod export;
mod file_log;
mod report;
mod timeline;

#[cfg(test)]
pub(crate) use event::capture_events;
pub(crate) use event::diag_event;
pub use event::{DiagEvent, log_event, log_upload_event};
pub use export::{
    ExportMeta, export_bundle, export_bundle_to, write_export_bundle, write_export_bundle_with,
};
pub use file_log::{
    LogLevel, init_file_logger, is_debug_enabled, log_line, logs_dir, open_logs_dir,
    resolve_debug_enabled, sanitize_log_text, set_debug_enabled,
};
pub use report::{count, record, record_detail, report};
pub use timeline::{
    PlaybackSwitchDiag, PlaybackTimelineOnce, playback_switch_bind, playback_switch_instance_id,
    playback_switch_native_mark, playback_switch_return, playback_switch_start,
    playback_timeline_mark, playback_timeline_mark_once, playback_timeline_open_start,
};
#[cfg(debug_assertions)]
pub use timeline::{playback_timeline_attach, playback_timeline_lines, playback_timeline_reset};
