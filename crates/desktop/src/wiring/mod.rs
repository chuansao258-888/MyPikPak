pub mod account;
mod assemblies;
mod assembly;
mod auth_browser;
pub(crate) mod captcha_challenge;
pub mod clip_popup;
mod close_guard;
pub mod control;
#[cfg(any(debug_assertions, feature = "dev-fake"))]
mod development;
pub mod headless;
mod identity_source;
mod indexed_image;
mod library;
pub(crate) mod library_sync;
mod media_handles;
pub mod notifications;
mod pikpak;
mod pikpak_real;
pub mod playback;
mod playback_disabled;
pub mod power;
pub(crate) mod preview;
mod proxy;
mod resolve_timeline;
mod restore_gate;
mod search;
pub mod settings;
mod setup;
mod site_browser;
pub mod startup;
mod state;
pub mod stream_proxy;
mod streams;
pub mod subtitle_ai;
mod subtitle_link;
mod thumb_assembly;
mod thumbnail_fallback;
mod thumbnail_handles;
mod upload_diag;
mod wallpaper_source;

pub(crate) use proxy::read_boot_preferences;

/// CLI-R2 (F7): uninstall entry point for `--remove-cli-path`, kept in wiring
/// so `lib.rs` does not reach into `platform` directly.
pub(crate) fn remove_cli_path() -> Result<(), mypikpak_domain::error::DomainError> {
    crate::platform::cli_switch::remove_all()
}

use std::sync::{Mutex, OnceLock};

static STARTUP_ORIGIN: OnceLock<std::time::Instant> = OnceLock::new();
static STARTUP_STAGES_LOGGED: Mutex<Vec<&'static str>> = Mutex::new(Vec::new());

/// Starts the QR-D2 startup stage clock at the top of process setup.
pub(crate) fn mark_startup_origin() {
    let _ = STARTUP_ORIGIN.set(monotonic_now());
}

/// QR-D2: one `app.startup_stage` line per stage with ms since process setup.
pub(crate) fn log_startup_stage(stage: &'static str) {
    {
        let mut logged = STARTUP_STAGES_LOGGED
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if logged.contains(&stage) {
            return;
        }
        logged.push(stage);
    }
    let elapsed_ms = u64::try_from(
        STARTUP_ORIGIN
            .get_or_init(monotonic_now)
            .elapsed()
            .as_millis(),
    )
    .unwrap_or(u64::MAX);
    startup_stage_event(stage, elapsed_ms, |level, target, event| {
        log_event(level, target, event);
    });
}

fn startup_stage_event(
    stage: &'static str,
    elapsed_ms: u64,
    emit: impl FnOnce(DiagLogLevel, &'static str, &DiagEvent<'_>),
) {
    emit(
        DiagLogLevel::Info,
        "app",
        &DiagEvent {
            op: "app.startup_stage",
            code: "ok",
            elapsed_ms: Some(elapsed_ms),
            fields: &[("stage", stage)],
        },
    );
}

/// BRW-B19b: search lines go to the rolling log. LC-7: `op=<op> code=<code>`
/// reports a failure nobody waits for; it keeps its own op and code and is a
/// warning, so it shows in a release log. Every other line is debug detail.
pub(crate) fn log_search_line(line: &str) {
    search_line_event(line, |level, target, event| {
        log_event(level, target, event);
    });
}

// reuse-ignore: testable half of log_search_line; timeline::emit parses playback lines in debug builds only
fn search_line_event(line: &str, emit: impl FnOnce(DiagLogLevel, &'static str, &DiagEvent<'_>)) {
    if let Some((op, code)) = line
        .strip_prefix("op=")
        .and_then(|rest| rest.split_once(" code="))
    {
        return emit(
            DiagLogLevel::Warn,
            "search",
            &DiagEvent {
                op,
                code,
                elapsed_ms: None,
                fields: &[],
            },
        );
    }
    emit(
        DiagLogLevel::Debug,
        "search",
        &DiagEvent {
            op: "search.diag",
            code: "ok",
            elapsed_ms: None,
            fields: &[("line", line)],
        },
    );
}

/// QR-D3: WARN only for a real thumbnail failure; everything else is DEBUG.
pub(crate) fn thumb_line_level(line: &str) -> DiagLogLevel {
    for token in line.split_whitespace() {
        if let Some(outcome) = token.strip_prefix("outcome=")
            && let Some(error) = outcome.strip_prefix("err:")
            && error != "SourceUnreadable"
        {
            return DiagLogLevel::Warn;
        }
    }
    DiagLogLevel::Debug
}

/// QR-D1: drains the storage writer-watch ring into the rolling log.
// reuse-ignore: drains the storage ring like drain_api_diag; timeline::emit parses playback lines in debug builds only
pub(crate) fn drain_writer_watch() {
    for line in mypikpak_storage_sqlite::drain_writer_watch() {
        let level = if line.starts_with("level=warn") {
            DiagLogLevel::Warn
        } else {
            DiagLogLevel::Debug
        };
        log_event(
            level,
            "store",
            &DiagEvent {
                op: "store.slow_job",
                code: "slow",
                elapsed_ms: None,
                fields: &[("line", line.as_str())],
            },
        );
    }
}

/// Wall-clock epoch milliseconds from the desktop Clock port (BE-R7).
pub(crate) fn wall_clock_now_ms() -> i64 {
    use mypikpak_core::transfers::ports::Clock;
    i64::try_from(crate::platform::clock::MonotonicClock::new().unix_ms()).unwrap_or(0)
}

/// Monotonic timestamp through the platform clock entry (BE-R7); commands and
/// IPC reach the clock through `wiring` only.
pub(crate) fn monotonic_now() -> std::time::Instant {
    crate::platform::clock::monotonic_now()
}

/// Delivers a one-shot browser/challenge outcome at most once: the first
/// settle wins and reaches the waiter only while it is still registered.
pub(crate) fn settle_once<T>(
    sender: &std::sync::Mutex<Option<tokio::sync::oneshot::Sender<T>>>,
    settled: &std::sync::atomic::AtomicBool,
    outcome: T,
) {
    if settled.swap(true, std::sync::atomic::Ordering::SeqCst) {
        return;
    }
    if let Some(tx) = mypikpak_core::sync::lock(sender).take() {
        let _ = tx.send(outcome);
    }
}

pub(crate) use crate::platform::diag::{DiagEvent, log_event};
pub use crate::platform::diag::{
    LogLevel as DiagLogLevel, playback_switch_return, playback_switch_start,
    playback_timeline_mark, playback_timeline_open_start,
};

/// Layer bridge (code-layout): `ipc`/`commands`/`lib` reach the rolling file
/// logger through `wiring` only. Legacy free-text callers are routed through
/// the BE-R6 `log_event` entry point as a single `msg` field.
#[cfg(test)]
pub(crate) fn diag_log(level: DiagLogLevel, target: &str, message: &str) {
    crate::platform::diag::log_event(
        level,
        target,
        &crate::platform::diag::DiagEvent {
            op: "legacy",
            code: "-",
            elapsed_ms: None,
            fields: &[("msg", message)],
        },
    );
}

/// diag/thumb-fetch: drains the redacted content-plane reasons (host + range +
/// reqwest kind) the provider collapses into a bare error, so a stuck tile is
/// distinguishable from a genuinely missing image. The provider import lives
/// here because `lib`/`commands` may not reach provider crates directly.
pub(crate) fn drain_thumb_diag() {
    for line in mypikpak_provider_pikpak::thumb_diag::drain() {
        let level = thumb_line_level(&line);
        crate::platform::diag::log_event(
            level,
            "thumb",
            &crate::platform::diag::DiagEvent {
                op: "thumb.ring",
                code: "line",
                elapsed_ms: None,
                fields: &[("line", line.as_str())],
            },
        );
    }
}

pub(crate) fn diag_is_debug_enabled() -> bool {
    crate::platform::diag::is_debug_enabled()
}

/// DIAG-2: drains the provider's API-leg ring (per-read timings, captcha
/// single-flight waits) into the rolling log under the `api` target.
pub(crate) fn drain_api_diag() {
    for line in mypikpak_provider_pikpak::api_diag::drain() {
        crate::platform::diag::log_event(
            DiagLogLevel::Debug,
            "api",
            &crate::platform::diag::DiagEvent {
                op: "api.ring",
                code: "line",
                elapsed_ms: None,
                fields: &[("line", line.as_str())],
            },
        );
    }
}

/// F3 / T02: always-on drain of the provider row-skip ring at warn level,
/// keeping the legacy `mypikpak-diag ` prefix on each line (not debug-gated).
// reuse-ignore: platform/diag/timeline.rs emit is debug-build-only playback timeline parsing at Debug level; this is the always-on warn-level provider ring drain (T02)
pub(crate) fn drain_provider_diag() {
    for line in mypikpak_provider_pikpak::diag::drain() {
        let line = format!("mypikpak-diag {line}");
        crate::platform::diag::log_event(
            DiagLogLevel::Warn,
            "provider",
            &crate::platform::diag::DiagEvent {
                op: "provider.ring",
                code: "line",
                elapsed_ms: None,
                fields: &[("line", line.as_str())],
            },
        );
    }
}

/// DIAG-2 / LUP-B01..B07: pumps the diagnostic rings into the log every 2 s:
/// the provider row-skip ring and upload diagnostics always, the thumb and API
/// rings while debug logging is on. Runs on the app's own async runtime; one
/// task, started from `wiring::setup`.
pub(crate) fn start_diag_pump() {
    registry().spawn_poller(
        "wiring.diag_pump",
        mypikpak_core::tasks::TaskScope::Global,
        mypikpak_core::tasks::PollSpec::new(crate::limits::DIAG_PUMP_PERIOD_MS)
            .with_next_delay(|_| Some(crate::limits::DIAG_PUMP_PERIOD_MS)),
        |_| async {
            if diag_is_debug_enabled() {
                drain_thumb_diag();
                drain_api_diag();
            }
            drain_writer_watch();
            drain_provider_diag();
            upload_diag::pump();
            mypikpak_core::tasks::PollTick::Active
        },
    );
}

/// Test seam for invoking one upload diagnostic pump pass directly.
#[doc(hidden)]
pub fn pump_upload_diag() {
    upload_diag::pump();
}

/// LUP-B01 / LUP-B06: pumps upload diagnostics once on application exit so the
/// last window and `code=final` are written before teardown finishes.
pub(crate) fn flush_upload_diag_on_exit() {
    upload_diag::pump_on_exit();
}

pub(crate) fn diag_set_debug_enabled(enabled: bool) -> bool {
    crate::platform::diag::set_debug_enabled(enabled)
}

pub(crate) fn diag_logs_dir_label() -> String {
    crate::platform::diag::logs_dir()
        .map(|dir| dir.to_string_lossy().into_owned())
        .unwrap_or_default()
}

pub(crate) fn diag_open_logs_dir() -> Result<(), mypikpak_domain::error::DomainError> {
    crate::platform::diag::open_logs_dir()
}

pub(crate) fn diag_export_bundle() -> Result<String, mypikpak_domain::error::DomainError> {
    crate::platform::diag::export_bundle()
}

/// Layer bridge (code-layout): `ipc`/`commands` may not touch `platform`, so
/// the QR SVG renderer reaches the login event DTO through `wiring` only.
pub(crate) fn qr_svg(value: &str) -> Result<String, ()> {
    crate::platform::qr::svg(value).map_err(|_| ())
}
static DESKTOP_TASKS: std::sync::OnceLock<mypikpak_core::tasks::TaskRegistry> =
    std::sync::OnceLock::new();

#[cfg(test)]
thread_local! {
    static OWN_TASKS: std::cell::Cell<Option<&'static mypikpak_core::tasks::TaskRegistry>> =
        const { std::cell::Cell::new(None) };
}

/// For a test that shuts everything down: gives its thread a registry of its own, so the
/// tasks of the tests beside it (a session being restored, a transfer engine) go on.
#[cfg(test)]
pub(crate) fn use_own_registry_for_test() {
    let runtime = tauri::async_runtime::handle();
    let own = mypikpak_core::tasks::TaskRegistry::with_runtime(runtime.inner());
    OWN_TASKS.set(Some(Box::leak(Box::new(own))));
}

/// The desktop-wide registry bound to Tauri's runtime handle, so spawning is
/// safe from setup, window events, protocol handlers and plain OS threads.
/// It also owns the single source of truth for the active account scope.
pub(crate) fn registry() -> &'static mypikpak_core::tasks::TaskRegistry {
    #[cfg(test)]
    if let Some(own) = OWN_TASKS.get() {
        return own;
    }
    DESKTOP_TASKS.get_or_init(|| {
        mypikpak_core::tasks::TaskRegistry::with_runtime(tauri::async_runtime::handle().inner())
    })
}
pub use assemblies::{DesktopUploads, SearchAssembly, TransferAssembly, UploadPicker};
pub use media_handles::{
    MEDIA_HANDLE_MAX_BYTES, MEDIA_HANDLE_MAX_ITEMS, MediaHandleRegistry, extract_media_handle,
    is_valid_media_handle, media_handle_url,
};
pub(crate) use mypikpak_core::tasks::TaskScope;

/// Desktop Tauri context entry: `tauri::generate_context!` expands to a
/// panic-catching wrapper that prints with `eprintln!` (vendor macro code).
#[allow(
    clippy::disallowed_macros,
    reason = "third-party tauri::generate_context! expansion logs its panic; BE-R4 desktop assembly entry"
)]
pub(crate) fn tauri_context() -> tauri::Context<tauri::Wry> {
    tauri::generate_context!()
}
pub use notifications::NotificationBridge;
pub use pikpak::{PikPakPorts, build_pikpak_state, build_pikpak_state_with_catalog};
#[doc(hidden)]
pub use pikpak_real::{RealPorts, assemble_ports};
pub use playback::{PlaybackAssembly, WorkspaceFeedbackHub, run_event_pump};
pub use settings::{
    SettingsAssembly, UnavailablePreferenceStore, is_valid_wallpaper_token, wallpaper_preview_url,
};
pub(crate) use setup::shutdown_on_exit;
pub use setup::{
    APP_IDENTIFIER, DATABASE_FILE, DEV_APP_IDENTIFIER, HostServices, RELEASE_APP_IDENTIFIER,
    bootstrap_database_path, data_dir, production_host_services, production_state,
    prune_wallpapers, setup,
};
pub use startup::{MAIN_PRESENT_FALLBACK, SelectOutcome, StartupPresentation, present_main_window};
pub use state::{AppState, ClipboardMagnetHit, MAX_PENDING_EXTERNAL_MAGNETS};
pub use streams::{StreamKind, WindowStreams};
pub use thumbnail_handles::{
    CandidatePictureHandle, ContentPreviewImages, PreviewFuture, PreviewImageSource,
    ThumbnailHandleRegistry, extract_thumb_handle, sniff_thumbnail_mime, thumb_handle_url,
};

#[cfg(test)]
mod diag_tests {
    use super::*;

    #[test]
    fn qr_d2_stage_line_has_only_stage_and_ms() {
        let mut rendered = None;
        startup_stage_event("state_assembled", 42, |level, target, event| {
            rendered = Some((level, target, event.render()));
        });
        let (level, target, line) = rendered.expect("stage event emitted");
        assert_eq!(level, DiagLogLevel::Info);
        assert_eq!(target, "app");
        assert_eq!(
            line,
            "op=app.startup_stage code=ok elapsed_ms=42 stage=state_assembled"
        );
        let keys: Vec<&str> = line
            .split_whitespace()
            .filter_map(|token| token.split_once('=').map(|(key, _)| key))
            .collect();
        assert_eq!(keys, vec!["op", "code", "elapsed_ms", "stage"]);
        assert!(!line.contains("account"), "{line}");
        assert!(!line.contains("session_id"), "{line}");
        assert!(!line.contains("path"), "{line}");
    }

    /// LC-7: a release logs warnings only, so a failure under `search.diag` at
    /// debug level would be as good as dropped.
    #[test]
    fn a_failed_search_operation_is_logged_as_a_warning_with_op_and_code() {
        for (line, expected) in [
            (
                "op=search.l3.force code=network_failed",
                (
                    DiagLogLevel::Warn,
                    "search",
                    "op=search.l3.force code=network_failed".to_owned(),
                ),
            ),
            (
                "upload_refresh outcome=no_scope",
                (
                    DiagLogLevel::Debug,
                    "search",
                    "op=search.diag code=ok line=upload_refresh outcome=no_scope".to_owned(),
                ),
            ),
        ] {
            let mut rendered = None;
            search_line_event(line, |level, target, event| {
                rendered = Some((level, target, event.render()));
            });
            assert_eq!(rendered, Some(expected), "{line}");
        }
    }

    #[test]
    fn qr_d3_level_table() {
        let table = [
            (
                "thumb fetch wait_prepare_ms=0 permit_wait_ms=0 remote_ms=5 outcome=ok",
                DiagLogLevel::Debug,
            ),
            (
                "thumb fetch wait_prepare_ms=0 permit_wait_ms=0 remote_ms=5 outcome=err:SourceUnreadable",
                DiagLogLevel::Debug,
            ),
            (
                "thumb fetch wait_prepare_ms=0 permit_wait_ms=0 remote_ms=5 outcome=err:NetworkFailed",
                DiagLogLevel::Warn,
            ),
            (
                "thumb fetch wait_prepare_ms=0 permit_wait_ms=0 remote_ms=5 outcome=err:AuthDenied",
                DiagLogLevel::Warn,
            ),
            ("direct_dead status=404 skipped=2", DiagLogLevel::Debug),
            (
                "direct_dead status=timeout skipped=0 kept=1",
                DiagLogLevel::Debug,
            ),
            (
                "harvest persist=true memory=2 rows=10 media=4 empty_media=0 has_expire=2",
                DiagLogLevel::Debug,
            ),
            (
                "batchget caller=prepare ids=2 chunk=1/1 store_loaded=1 still_missing=2 memory_absent=1 memory_expired=1",
                DiagLogLevel::Debug,
            ),
            ("link_ttl_s min=10 p50=20 n=2", DiagLogLevel::Debug),
            (
                "content http host=cdn range=0-1 status=403",
                DiagLogLevel::Debug,
            ),
        ];
        for (line, expected) in table {
            assert_eq!(super::thumb_line_level(line), expected, "{line}");
        }
    }

    #[test]
    fn provider_row_skip_diag_drained_by_wiring() {
        let data_dir = tempfile::tempdir().unwrap();
        crate::platform::diag::init_file_logger(data_dir.path());
        crate::platform::diag::set_debug_enabled(false);
        assert!(!diag_is_debug_enabled(), "test needs debug logging off");

        let expected = "op=drive.list.children code=rows_skipped count=1 reason=id";
        mypikpak_provider_pikpak::diag::record(expected.to_owned());
        drain_provider_diag();
        assert!(
            mypikpak_provider_pikpak::diag::drain().is_empty(),
            "wiring must drain the provider diag ring"
        );

        let log = std::fs::read_to_string(data_dir.path().join("logs").join("mypikpak.log"))
            .expect("log file written");
        assert!(
            log.lines().any(|line| {
                // R6 (bef-diag): structured `op=provider.ring code=line line=…`; T02 parity is
                // warn level + provider target + `mypikpak-diag ` prefix + the ring line itself.
                line.contains("[WARN] [provider] ")
                    && line.ends_with(&format!("mypikpak-diag {expected}"))
            }),
            "provider diag line missing from the log: {log}"
        );
    }
}
