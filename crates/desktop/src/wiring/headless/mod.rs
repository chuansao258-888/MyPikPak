//! CLI-R4, CLI-R5: the app without a window.

pub use crate::limits::HEADLESS_IDLE_END;

/// CLI-R5: one source of work that keeps an app without a window alive, such as
/// open connections, transfers or an AI subtitle run. The app ends only when all
/// of them are at zero.
pub trait BusyGauge: Send + Sync {
    fn work_under_way(&self) -> usize;
}

impl BusyGauge for mypikpak_core::transfers::TransferService {
    fn work_under_way(&self) -> usize {
        usize::from(self.busy())
    }
}

impl BusyGauge for mypikpak_core::playback::subtitle_ai::SubtitleAiService {
    fn work_under_way(&self) -> usize {
        usize::from(self.busy())
    }
}

mod idle;
pub use super::captcha_challenge::human_check_needs_window;
pub use idle::IdleEnd;

use super::{
    AppState,
    startup::{self, SelectOutcome},
};
use mypikpak_core::sync::lock;
use std::sync::{Arc, Mutex};
use tauri::{Manager, Runtime};

#[derive(Default)]
pub struct WindowGate {
    inner: Mutex<WindowState>,
    changed: tokio::sync::Notify,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum WindowPhase {
    #[default]
    Closed,
    Opening,
    Open,
}

#[derive(Default)]
struct WindowState {
    phase: WindowPhase,
    session: Option<String>,
    prewarmed: bool,
    worker_session: Option<String>,
    worker_account: Option<String>,
    shown: bool,
}

impl WindowState {
    fn begin(&mut self) -> bool {
        if self.phase != WindowPhase::Closed {
            return false;
        }
        self.phase = WindowPhase::Opening;
        true
    }

    fn update_worker(&mut self, session: Option<&str>, account: Option<&str>) -> bool {
        self.worker_session = session.map(str::to_owned);
        self.worker_account = account.map(str::to_owned);
        self.phase == WindowPhase::Open || session.is_none()
    }

    fn finish(&mut self, success: bool) {
        self.shown |= success;
        self.phase = if success {
            WindowPhase::Open
        } else {
            WindowPhase::Closed
        };
    }
}

impl WindowGate {
    pub fn is_open(&self) -> bool {
        lock(&self.inner).phase == WindowPhase::Open
    }

    pub fn was_shown(&self) -> bool {
        lock(&self.inner).shown
    }

    pub fn worker_session_changed<R: Runtime>(
        &self,
        app: &tauri::AppHandle<R>,
        session: Option<&str>,
        account: Option<&str>,
    ) {
        let mut gate = lock(&self.inner);
        if gate.update_worker(session, account) {
            app.state::<AppState>()
                .reconcile_subtitle_worker(app, session, account);
        }
    }

    /// Keeps the session for a later opening. `true`: the windows are open, so
    /// the caller starts the index now, in the order of the session events.
    pub fn session_changed(&self, session: Option<&str>) -> bool {
        let mut gate = lock(&self.inner);
        gate.session = session.map(str::to_owned);
        gate.phase == WindowPhase::Open
    }

    pub fn prewarm<R: Runtime>(&self, app: &tauri::AppHandle<R>, label: &str) {
        let mut gate = lock(&self.inner);
        if gate.phase != WindowPhase::Open || gate.prewarmed || label != "workspace" {
            return;
        }
        gate.prewarmed = true;
        if let Some(mpv) = app.state::<AppState>().mpv_controller.clone() {
            super::registry().spawn(
                "setup.prewarm_timer",
                super::TaskScope::Global,
                async move {
                    mypikpak_core::retry::sleep_for(crate::limits::STARTUP_PREWARM_DELAY).await;
                    mpv.prewarm();
                },
            );
        }
    }
}

pub async fn start_index<R: Runtime>(app: &tauri::AppHandle<R>, id: String) {
    let search = app.state::<AppState>().search.clone();
    let _ = crate::ipc::command::run_blocking(move || {
        search.on_sign_in(&id);
        Ok(())
    })
    .await;
}

pub fn apply_selection<R: Runtime>(
    app: &tauri::AppHandle<R>,
    label: &'static str,
    outcome: SelectOutcome,
) {
    match outcome {
        SelectOutcome::Unchanged => {}
        SelectOutcome::ShowNow => startup::present_main_window(app, label),
        SelectOutcome::Wait { selection } => {
            let handle = app.clone();
            super::registry().spawn(
                "setup.present_fallback",
                super::TaskScope::Global,
                async move {
                    mypikpak_core::retry::sleep_for(startup::MAIN_PRESENT_FALLBACK).await;
                    if let Some(label) = handle.state::<AppState>().startup_fallback_due(selection)
                    {
                        startup::present_main_window(&handle, label);
                    }
                },
            );
        }
    }
}

/// Builds the UI once, then releases work held during a hidden start.
// reuse-ignore: the step that builds the windows, moved out of setup, which calls it.
pub fn open_windows<R: Runtime>(app: &tauri::AppHandle<R>) -> Result<(), tauri::Error> {
    let gate = app.state::<WindowGate>();
    if !lock(&gate.inner).begin() {
        return Ok(());
    }
    let state = app.state::<AppState>();
    let result = (|| -> Result<(), tauri::Error> {
        for config in app.config().app.windows.clone() {
            if app.get_webview_window(&config.label).is_none() {
                tauri::WebviewWindowBuilder::from_config(app, &config)?.build()?;
            }
        }
        super::clip_popup::install(app);
        Ok(())
    })();
    if result.is_err() {
        lock(&gate.inner).finish(false);
        gate.changed.notify_waiters();
        return result;
    }
    state.transfer.hold_restored_folders(false);
    state.notifications.set_hidden(false);
    if let Some(browser) = state.site_browser.as_ref() {
        browser.set_windows_disabled(false);
    }
    let selection = lock(&state.startup).release();
    let session = {
        let mut inner = lock(&gate.inner);
        inner.finish(true);
        state.reconcile_subtitle_worker(
            app,
            inner.worker_session.as_deref(),
            inner.worker_account.as_deref(),
        );
        inner.session.clone()
    };
    gate.changed.notify_waiters();
    if let Some(idle) = app.try_state::<IdleRuntime>() {
        lock(&idle.state).shown();
    }
    if let Some((label, outcome)) = selection {
        gate.prewarm(app, label);
        apply_selection(app, label, outcome);
    }
    if let Some(id) = session {
        let handle = app.clone();
        super::registry().spawn(
            "setup.search_sign_in",
            super::TaskScope::Global,
            async move { start_index(&handle, id).await },
        );
    }
    Ok(())
}

/// Waits for a concurrent opening before handling a second launch.
pub async fn wait_for_windows<R: Runtime>(app: &tauri::AppHandle<R>) -> Result<(), tauri::Error> {
    let gate = app.state::<WindowGate>();
    loop {
        let notified = gate.changed.notified();
        tokio::pin!(notified);
        notified.as_mut().enable();
        let phase = lock(&gate.inner).phase;
        match phase {
            WindowPhase::Open => return Ok(()),
            WindowPhase::Closed => open_windows(app)?,
            WindowPhase::Opening => notified.await,
        }
    }
}

type AcceptanceCallback = Arc<dyn Fn(bool) + Send + Sync>;

/// Lifecycle state and the control listener's acceptance switch.
pub struct IdleRuntime {
    state: Mutex<IdleEnd>,
    origin: std::time::Instant,
    acceptance: Mutex<Option<AcceptanceCallback>>,
    exiting: std::sync::atomic::AtomicBool,
}

impl IdleRuntime {
    pub fn register_gauge(&self, gauge: Arc<dyn BusyGauge>) {
        lock(&self.state).register_gauge(gauge);
    }

    /// The control lane installs a synchronous switch before accepting clients.
    pub fn set_acceptance_callback(&self, callback: AcceptanceCallback) {
        *lock(&self.acceptance) = Some(callback);
    }

    pub fn second_launch(&self) {
        lock(&self.state).second_launch(self.origin.elapsed());
    }

    pub fn exiting(&self) -> bool {
        self.exiting.load(std::sync::atomic::Ordering::Acquire)
    }
}

/// Installs the lifecycle before control starts, so it can register its gauge.
pub fn install<R: Runtime>(app: &tauri::AppHandle<R>, shown: bool) {
    let runtime = IdleRuntime {
        state: Mutex::new(IdleEnd::new(std::time::Duration::ZERO, shown)),
        origin: super::monotonic_now(),
        acceptance: Mutex::new(None),
        exiting: std::sync::atomic::AtomicBool::new(false),
    };
    app.manage(runtime);
}

/// Registers transfers and starts the hidden lifecycle.
pub fn start<R: Runtime>(app: &tauri::AppHandle<R>, shown: bool) {
    app.state::<IdleRuntime>()
        .register_gauge(app.state::<AppState>().transfer.clone());
    app.state::<IdleRuntime>()
        .register_gauge(app.state::<AppState>().subtitle_ai.service.clone());
    if shown {
        return;
    }
    let handle = app.clone();
    super::registry().spawn("headless.idle", super::TaskScope::Global, async move {
        loop {
            mypikpak_core::retry::sleep_for(HEADLESS_IDLE_END / 60).await;
            let idle = handle.state::<IdleRuntime>();
            // A shown app never ends by itself, so nobody has to look any more.
            if lock(&idle.state).is_shown() {
                break;
            }
            if !lock(&idle.state).poll(idle.origin.elapsed()) {
                continue;
            }
            let main = handle.clone();
            if handle
                .run_on_main_thread(move || finish_on_main(&main))
                .is_err()
            {
                break;
            }
        }
    });
}

fn finish_on_main<R: Runtime>(app: &tauri::AppHandle<R>) {
    let idle = app.state::<IdleRuntime>();
    let callback = lock(&idle.acceptance).clone();
    if let Some(switch) = &callback {
        switch(false);
    }
    if !lock(&idle.state).finish(idle.origin.elapsed()) {
        if let Some(switch) = &callback {
            switch(true);
        }
        return;
    }
    idle.exiting
        .store(true, std::sync::atomic::Ordering::Release);
    tauri_plugin_single_instance::destroy(app);
    app.exit(0);
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cli_r4_a_failed_opening_can_be_tried_again() {
        let mut state = WindowState::default();
        assert!(state.begin());
        assert!(!state.begin());
        state.finish(false);
        assert!(state.begin());
        state.finish(true);
        assert!(!state.begin());
    }

    #[test]
    fn cli_r4_a_hidden_app_starts_no_poller() {
        let mut state = WindowState::default();
        assert!(!state.update_worker(Some("session"), Some("account")));
        assert!(state.begin());
        assert!(!state.update_worker(Some("session"), Some("account")));
        state.finish(false);
        assert!(!state.update_worker(Some("session"), Some("account")));
        assert!(state.begin());
        state.finish(true);
        assert_eq!(state.worker_session.as_deref(), Some("session"));
        assert!(state.update_worker(Some("session"), Some("account")));
        assert!(state.update_worker(None, None));
    }

    // On Windows, with no other instance running, build the debug desktop first.
    // In PowerShell: $env:MYPIKPAK_FAKE_DATA_DIR = (New-Item -ItemType Directory
    // (Join-Path $env:TEMP ([guid]::NewGuid()))).FullName; $p = Start-Process
    // .\target\debug\mypikpak-desktop.exe -ArgumentList '--background' -PassThru;
    // $env:MYPIKPAK_IDLE_TEST_PID = $p.Id; cargo test -p mypikpak-desktop
    // cli_r5_hidden_process_exits -- --ignored --exact wiring::headless::tests::cli_r5_hidden_process_exits
    #[cfg(windows)]
    #[test]
    #[ignore = "manual: observes a separately started hidden desktop process"]
    fn cli_r5_hidden_process_exits() {
        use windows_sys::Win32::Foundation::{CloseHandle, WAIT_OBJECT_0, WAIT_TIMEOUT};
        use windows_sys::Win32::System::Threading::{
            OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject,
        };

        let pid: u32 = std::env::var("MYPIKPAK_IDLE_TEST_PID")
            .unwrap()
            .parse()
            .unwrap();
        // SAFETY: the process handle is checked and closed after both waits.
        unsafe {
            let process = OpenProcess(PROCESS_SYNCHRONIZE, 0, pid);
            assert!(!process.is_null());
            assert_eq!(WaitForSingleObject(process, 0), WAIT_TIMEOUT);
            let result = WaitForSingleObject(process, 75_000);
            CloseHandle(process);
            assert_eq!(result, WAIT_OBJECT_0);
        }
    }
}
