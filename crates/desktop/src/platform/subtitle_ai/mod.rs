//! The adapters behind `mypikpak_core::playback::subtitle_ai::ports`: sound,
//! speech, translation, and the parts on disk. SAI-R8: the one function that may
//! log for the AI subtitles is `log_step` in this file; it takes fixed texts and
//! numbers only (`sai_r8_logs_only_through_the_named_function`).

/// SAI-R8: logs a fixed-word step outcome for AI subtitles.
pub(crate) fn log_step(op: &'static str, code: &'static str) {
    crate::platform::diag::log_event(
        crate::platform::diag::LogLevel::Warn,
        "subtitle_ai",
        &crate::platform::diag::DiagEvent {
            op,
            code,
            elapsed_ms: None,
            fields: &[],
        },
    );
}
