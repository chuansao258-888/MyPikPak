#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
//! M8-R98 hard requirement: prove libmpv (vo=gpu-next, d3d11) still decodes
//! and reports `PLAYBACK_RESTART` while its window is NOT shown.
//!
//! The real player window is created `visible(false)` (M8-R95) and, since
//! VWR-B17, revealed when its page paints the loading cover (the first
//! `PLAYBACK_RESTART` stays a valid earlier-of signal for warm windows). If a
//! truly hidden window stalled the first frame, decoding must still proceed —
//! this
//! test measures the production configuration directly: a real `libmpv-2.dll`,
//! a local media file, a never-shown top-level window, and the production
//! `MpvController` + reveal hook.
//!
//! Gated (like the existing native smoke test) on a verified DLL and a local
//! media file; skipped with a printed reason otherwise. PK-010: the window is
//! created off-screen, never shown, and the off-screen guard aborts the
//! process if anything owned by this process ever intersects a monitor.
//!
//! Run:
//!   $env:MYPIKPAK_SMOKE_DLL = "C:\path\libmpv-2.dll"
//!   $env:MYPIKPAK_FAKE_MEDIA_FILE = "C:\path\sample.mp4"
//!   cargo test -p mypikpak-desktop --test r98_hidden_decode

#![cfg(windows)]

use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Once};
use std::time::{Duration, Instant};

use mypikpak_core::playback::{MediaSessionController, MediaStart};
use mypikpak_desktop::platform::mpv::{
    DLL_FILENAME, GrantResolver, MpvController, MpvLib, REGISTERED_DLL_SHA256, SecretText,
};
use mypikpak_domain::error::DomainError;
use mypikpak_domain::playback::{
    PlaybackEventKind, PlaybackId, PlaybackRate, SessionKey, StreamGrant, WindowLabel,
};
use tokio::sync::mpsc;
use windows_sys::Win32::UI::WindowsAndMessaging as wm;

// Reuse the off-screen guard and monitor helpers from the smoke harness.
#[allow(dead_code, unused_imports)]
#[path = "mpv_native_smoke/win.rs"]
mod win;

const LABEL: &str = "viewer-1";

fn verified_dll() -> Option<PathBuf> {
    if let Some(from_env) = std::env::var_os("MYPIKPAK_SMOKE_DLL") {
        let path = PathBuf::from(from_env);
        if path.is_file() {
            return Some(path);
        }
    }
    let exe_dir = std::env::current_exe().ok()?.parent()?.to_path_buf();
    let bundled = exe_dir.join(DLL_FILENAME);
    bundled.is_file().then_some(bundled)
}

fn local_media() -> Option<PathBuf> {
    for name in ["MYPIKPAK_FAKE_MEDIA_FILE", "MYPIKPAK_SMOKE_MEDIA"] {
        if let Some(raw) = std::env::var_os(name) {
            let path = PathBuf::from(raw);
            if path.is_file() {
                return Some(path);
            }
        }
    }
    if let Some(samples) = std::env::var_os("MYPIKPAK_SMOKE_SAMPLES") {
        let candidate = Path::new(&samples).join("h264_1080p60.mp4");
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

struct HiddenWindow {
    hwnd: *mut c_void,
}

// SAFETY: only touched from the creating test thread, which pumps its messages.
unsafe impl Send for HiddenWindow {}

impl HiddenWindow {
    /// A top-level popup placed far off every monitor and NEVER shown:
    /// `IsWindowVisible` stays false for the whole test.
    fn create_offscreen(w: i32, h: i32) -> Self {
        use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;

        static REG: Once = Once::new();
        let cls: Vec<u16> = "R98HiddenDecode\0".encode_utf16().collect();
        // SAFETY: NULL retrieves the current module handle.
        let inst = unsafe { GetModuleHandleW(std::ptr::null()) };
        REG.call_once(|| {
            unsafe extern "system" fn wnd_proc(
                hwnd: *mut c_void,
                msg: u32,
                wp: usize,
                lp: isize,
            ) -> isize {
                // SAFETY: default procedure for a plain popup surface.
                unsafe { wm::DefWindowProcW(hwnd, msg, wp, lp) }
            }
            let wc = wm::WNDCLASSEXW {
                cbSize: std::mem::size_of::<wm::WNDCLASSEXW>() as u32,
                style: wm::CS_OWNDC,
                lpfnWndProc: Some(wnd_proc),
                cbClsExtra: 0,
                cbWndExtra: 0,
                hInstance: inst,
                hIcon: std::ptr::null_mut(),
                hCursor: std::ptr::null_mut(),
                hbrBackground: std::ptr::null_mut(),
                lpszMenuName: std::ptr::null(),
                lpszClassName: cls.as_ptr(),
                hIconSm: std::ptr::null_mut(),
            };
            // SAFETY: `cls` and `wc` are valid for the call.
            unsafe { wm::RegisterClassExW(&wc) };
        });
        let (x, y) = win::offscreen_origin(&win::monitor_rects(), w, h);
        let title: Vec<u16> = "R98HiddenDecode\0".encode_utf16().collect();
        // SAFETY: registered class; no ShowWindow call follows.
        let hwnd = unsafe {
            wm::CreateWindowExW(
                0,
                cls.as_ptr(),
                title.as_ptr(),
                wm::WS_POPUP | wm::WS_CLIPCHILDREN,
                x,
                y,
                w,
                h,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                inst,
                std::ptr::null(),
            )
        };
        assert!(!hwnd.is_null(), "CreateWindowExW failed");
        // SAFETY: freshly created, still invisible window.
        assert_eq!(unsafe { wm::IsWindowVisible(hwnd) }, 0, "must stay hidden");
        Self { hwnd }
    }

    fn wid(&self) -> u64 {
        self.hwnd as usize as u64
    }

    fn is_visible(&self) -> bool {
        // SAFETY: valid hwnd for this thread.
        unsafe { wm::IsWindowVisible(self.hwnd) != 0 }
    }

    fn pump(&self) {
        let mut msg = unsafe { std::mem::zeroed::<wm::MSG>() };
        // SAFETY: PeekMessageW/Translate/Dispatch on our own hwnd.
        unsafe {
            while wm::PeekMessageW(&mut msg, self.hwnd, 0, 0, wm::PM_REMOVE) != 0 {
                wm::TranslateMessage(&msg);
                wm::DispatchMessageW(&msg);
            }
        }
    }
}

impl Drop for HiddenWindow {
    fn drop(&mut self) {
        // SAFETY: this struct owns the hwnd.
        unsafe { wm::DestroyWindow(self.hwnd) };
    }
}

struct FileResolver(PathBuf);

impl GrantResolver for FileResolver {
    fn resolve(&self, _account: &str, _grant: &StreamGrant) -> Result<SecretText, DomainError> {
        let url = format!("file:///{}", self.0.display()).replace('\\', "/");
        Ok(SecretText::new(url))
    }
}

#[test]
fn mpv_reports_the_first_restart_while_the_window_is_never_shown() {
    let (Some(dll), Some(media)) = (verified_dll(), local_media()) else {
        eprintln!(
            "SKIPPED r98_hidden_decode: set MYPIKPAK_SMOKE_DLL (verified libmpv-2.dll) and \
             MYPIKPAK_FAKE_MEDIA_FILE (local mp4) to run this measurement"
        );
        return;
    };

    let _guard = win::OffscreenGuard::start();
    let lib = MpvLib::load(&dll, REGISTERED_DLL_SHA256).expect("load verified libmpv");
    let win = HiddenWindow::create_offscreen(640, 360);
    let hwnd_value = win.wid();

    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    rt.block_on(async {
        let (tx, mut rx) = mpsc::unbounded_channel();
        let ctrl = Arc::new(MpvController::new_for_smoke_test(
            lib,
            Arc::new(FileResolver(media.clone())),
            Arc::new(move |_| Some(hwnd_value)),
            true,
            true,
            tx,
        ));
        let revealed = Arc::new(AtomicBool::new(false));
        let visible_at_reveal = Arc::new(AtomicBool::new(true));
        let reveal_ms = Arc::new(AtomicU64::new(u64::MAX));
        let opened = Instant::now();
        let (r2, v2, m2) = (
            revealed.clone(),
            visible_at_reveal.clone(),
            reveal_ms.clone(),
        );
        ctrl.set_reveal_hook(Arc::new(move |label, got_first_frame| {
            if label == LABEL && got_first_frame && !r2.swap(true, Ordering::SeqCst) {
                // SAFETY: measurement at the restart instant on the still
                // hidden window; `hwnd_value` is this test's own top level.
                let visible = unsafe { wm::IsWindowVisible(hwnd_value as *mut c_void) != 0 };
                v2.store(visible, Ordering::SeqCst);
                m2.store(opened.elapsed().as_millis() as u64, Ordering::SeqCst);
            }
        }));

        let key = SessionKey {
            playback_id: PlaybackId("p-1".into()),
            window_label: WindowLabel(LABEL.into()),
            generation: 1,
        };
        let start = MediaStart {
            account: "acc-1".into(),
            grant: StreamGrant::new("tok-1".into()),
            variant_id: "original".into(),
            position_ms: 0,
            rate: PlaybackRate::R1_0,
            volume: 0,
            muted: true,
            paused: false,
            audio_track: None,
            subtitle: None,
        };
        ctrl.start(&key, start)
            .await
            .expect("start with local file");

        // Wait (bounded) for the first restart; pump the window messages the
        // way the real webview event loop would.
        let deadline = Instant::now() + Duration::from_secs(20);
        let mut ticks = Vec::new();
        while Instant::now() < deadline {
            win.pump();
            while let Ok(ev) = rx.try_recv() {
                if ev.kind == PlaybackEventKind::PositionTick
                    && let Some(pos) = ev.position_ms
                {
                    ticks.push(pos);
                }
            }
            if revealed.load(Ordering::SeqCst) && ticks.len() >= 2 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(40)).await;
        }

        let ms = reveal_ms.load(Ordering::SeqCst);
        eprintln!(
            "M8-R98 hidden-decode proof: media={} restart@{}ms after start, \
             visible_at_reveal={}, advancing position ticks while hidden: {:?}",
            media.display(),
            ms,
            visible_at_reveal.load(Ordering::SeqCst),
            &ticks[..ticks.len().min(4)]
        );
        assert!(
            revealed.load(Ordering::SeqCst),
            "PLAYBACK_RESTART never arrived within 20 s while the window was hidden"
        );
        assert!(
            !visible_at_reveal.load(Ordering::SeqCst),
            "the window was visible when the first restart fired"
        );
        assert!(
            ticks.len() >= 2 && ticks.last() > ticks.first(),
            "position did not advance while hidden: {ticks:?}"
        );
        assert!(
            !win.is_visible(),
            "the test window must never have been shown"
        );

        let _ = ctrl.release_once(&key).await;
    });
}
