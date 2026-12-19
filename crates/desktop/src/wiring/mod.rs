pub mod account;
mod assemblies;
mod assembly;
mod auth_browser;
mod captcha_challenge;
pub mod clip_popup;
mod close_guard;
#[cfg(any(debug_assertions, feature = "dev-fake"))]
mod development;
mod identity_source;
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
pub mod startup;
mod state;
mod stream_proxy;
mod streams;
mod subtitle_link;
mod thumb_assembly;
mod thumbnail_fallback;
mod thumbnail_handles;

pub(crate) use proxy::read_boot_preferences;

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
        // THL-A: link-lifetime stats are debug-level and carry seconds only.
        let level = if line.starts_with("link_ttl_s") {
            DiagLogLevel::Debug
        } else {
            DiagLogLevel::Warn
        };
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

/// DIAG-2: pumps the diagnostic rings into the log every 2 s: the provider
/// row-skip ring always, the thumb and API rings while debug logging is on,
/// so a slow API leg is visible without a failed request. Runs on the app's
/// own async runtime; one task, started from `wiring::setup`.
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
            drain_provider_diag();
            mypikpak_core::tasks::PollTick::Active
        },
    );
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

/// The desktop-wide registry bound to Tauri's runtime handle, so spawning is
/// safe from setup, window events, protocol handlers and plain OS threads.
/// It also owns the single source of truth for the active account scope.
pub(crate) fn registry() -> &'static mypikpak_core::tasks::TaskRegistry {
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
    ContentPreviewImages, PreviewFuture, PreviewImageSource, ThumbnailHandleRegistry,
    extract_thumb_handle, sniff_thumbnail_mime, thumb_handle_url,
};

#[cfg(test)]
mod diag_tests {
    use super::*;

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
