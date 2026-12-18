#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
//! M8-R98b-3 step 1: measure the cold-vs-warm costs of a media open with
//! real libmpv, to decide what is worth pre-warming.
//!
//! Prints one `M8-R98b-3 measure:` line with:
//! - `load_ms`: `MpvLib::load` (sha256 + LoadLibraryExW) in this fresh process,
//! - `open1/open2/open3`: two (and three) sequential production opens in ONE
//!   process — `start_ms` = `MpvController::start` (mpv_create + options +
//!   mpv_initialize + loadfile inside `spawn_blocking`), `restart_ms` = same
//!   call start → first `PLAYBACK_RESTART` (via the R98-A reveal hook),
//! - `dummy_init_ms` / `dummy_close_ms`: a media-less player create+destroy —
//!   exactly what the pre-warm would run.
//!
//! A fresh process per run gives the cold numbers; `open2/open3` give the
//! in-process warm ones. Run with `MYPIKPAK_R98B_PREWARM=1` to put the dummy
//! player init BEFORE the opens, i.e. the proposed pre-warm, and compare the
//! `open1` numbers across the two modes.
//!
//! Gated like the existing native measurements on a verified DLL + local
//! media; skipped with a printed reason otherwise. PK-010: the mpv window is
//! created off-screen and never shown; the off-screen guard aborts on any
//! visible window.
//!
//! Run:
//!   $env:MYPIKPAK_SMOKE_DLL = "C:\path\libmpv-2.dll"
//!   $env:MYPIKPAK_FAKE_MEDIA_FILE = "C:\path\sample.mp4"
//!   cargo test -p mypikpak-desktop --test r98b_prewarm_measure
//!   $env:MYPIKPAK_R98B_PREWARM = "1"  (second run)

#![cfg(windows)]

use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Once};
use std::time::{Duration, Instant};

use mypikpak_core::playback::{MediaSessionController, MediaStart};
use mypikpak_desktop::platform::mpv::events::MpvDecodedEvent;
use mypikpak_desktop::platform::mpv::ffi::MpvApi;
use mypikpak_desktop::platform::mpv::player::Player;
use mypikpak_desktop::platform::mpv::{
    DLL_FILENAME, GrantResolver, MpvController, MpvLib, REGISTERED_DLL_SHA256, SecretText,
    fixed_options,
};
use mypikpak_domain::error::DomainError;
use mypikpak_domain::playback::{PlaybackId, PlaybackRate, SessionKey, StreamGrant, WindowLabel};
use tokio::sync::mpsc;
use windows_sys::Win32::UI::WindowsAndMessaging as wm;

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
    fn create_offscreen(w: i32, h: i32) -> Self {
        use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;

        static REG: Once = Once::new();
        let cls: Vec<u16> = "R98bPrewarmMeasure\0".encode_utf16().collect();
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
        let title: Vec<u16> = "R98bPrewarmMeasure\0".encode_utf16().collect();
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

/// create + initialize (+ loadfile in the controller path) + destroy, timed.
fn dummy_player(lib: Arc<MpvLib>, wid: u64) -> (u64, u64) {
    let forward: Arc<dyn Fn(MpvDecodedEvent) + Send + Sync> = Arc::new(|_| {});
    let started = Instant::now();
    let player = Player::new(lib, &fixed_options(true), wid, forward).expect("dummy player");
    let init_ms = started.elapsed().as_millis() as u64;
    let started = Instant::now();
    player.close().expect("dummy close");
    (init_ms, started.elapsed().as_millis() as u64)
}

struct OpenCost {
    start_ms: u64,
    restart_ms: Option<u64>,
}

async fn one_open(
    ctrl: &MpvController,
    revealed: &AtomicBool,
    seq: u64,
    media: &Path,
    hwnd_value: u64,
) -> OpenCost {
    let key = SessionKey {
        playback_id: PlaybackId(format!("p-{seq}")),
        window_label: WindowLabel(LABEL.into()),
        generation: seq,
    };
    let start = MediaStart {
        account: "acc-1".into(),
        grant: StreamGrant::new(format!("tok-{seq}")),
        variant_id: "original".into(),
        position_ms: 0,
        rate: PlaybackRate::R1_0,
        volume: 0,
        muted: true,
        paused: false,
        audio_track: None,
        subtitle: None,
    };
    revealed.store(false, Ordering::SeqCst);
    let opened = Instant::now();
    ctrl.start(&key, start)
        .await
        .expect("start with local file");
    let start_ms = opened.elapsed().as_millis() as u64;
    let restart_deadline = opened + Duration::from_secs(20);
    while Instant::now() < restart_deadline && !revealed.load(Ordering::SeqCst) {
        // Pump the hidden window's messages the way the real webview would.
        let hwnd = hwnd_value as *mut c_void;
        // SAFETY: this test's own top-level window.
        unsafe {
            let mut msg = std::mem::zeroed::<wm::MSG>();
            while wm::PeekMessageW(&mut msg, hwnd, 0, 0, wm::PM_REMOVE) != 0 {
                wm::TranslateMessage(&msg);
                wm::DispatchMessageW(&msg);
            }
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let restart_ms = revealed
        .load(Ordering::SeqCst)
        .then(|| opened.elapsed().as_millis() as u64);
    let _ = media;
    let _ = ctrl.release_once(&key).await;
    OpenCost {
        start_ms,
        restart_ms,
    }
}

#[test]
fn measure_cold_vs_warm_player_costs() {
    let (Some(dll), Some(media)) = (verified_dll(), local_media()) else {
        eprintln!(
            "SKIPPED r98b_prewarm_measure: set MYPIKPAK_SMOKE_DLL (verified libmpv-2.dll) and \
             MYPIKPAK_FAKE_MEDIA_FILE (local mp4) to run this measurement"
        );
        return;
    };
    let prewarm_first = std::env::var_os("MYPIKPAK_R98B_PREWARM").is_some();

    let _guard = win::OffscreenGuard::start();
    let load_at = Instant::now();
    let lib = MpvLib::load(&dll, REGISTERED_DLL_SHA256).expect("load verified libmpv");
    let load_ms = load_at.elapsed().as_millis() as u64;

    let win = HiddenWindow::create_offscreen(640, 360);
    let hwnd_value = win.wid();

    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let (dummy_init_ms, dummy_close_ms) = if prewarm_first {
        let lib2 = Arc::clone(&lib);
        let wid2 = hwnd_value;
        // The dummy player is pure sync FFI; run it on a blocking thread.
        rt.block_on(async move {
            tokio::task::spawn_blocking(move || dummy_player(lib2, wid2))
                .await
                .unwrap_or((0, 0))
        })
    } else {
        (0, 0)
    };

    let (o1, o2, o3, dummy_after) = rt.block_on(async {
        let (tx, _rx) = mpsc::unbounded_channel();
        let api: Arc<dyn MpvApi> = lib.clone();
        let ctrl = Arc::new(MpvController::new_for_smoke_test(
            api,
            Arc::new(FileResolver(media.clone())),
            Arc::new(move |_| Some(hwnd_value)),
            true,
            true,
            tx,
        ));
        let revealed = Arc::new(AtomicBool::new(false));
        let r2 = Arc::clone(&revealed);
        ctrl.set_reveal_hook(Arc::new(move |label, got_first_frame| {
            if label == LABEL && got_first_frame {
                r2.store(true, Ordering::SeqCst);
            }
        }));
        let o1 = one_open(&ctrl, &revealed, 1, &media, hwnd_value).await;
        let o2 = one_open(&ctrl, &revealed, 2, &media, hwnd_value).await;
        let o3 = one_open(&ctrl, &revealed, 3, &media, hwnd_value).await;
        let lib2 = Arc::clone(&lib);
        let after = tokio::task::spawn_blocking(move || dummy_player(lib2, hwnd_value))
            .await
            .unwrap_or((0, 0));
        (o1, o2, o3, after)
    });

    eprintln!(
        "M8-R98b-3 measure: prewarm_first={} load_ms={} \
         open1(start={}, restart={:?}) open2(start={}, restart={:?}) open3(start={}, restart={:?}) \
         dummy_init_first={}ms dummy_close={}ms dummy_init_after_media={}ms close={}ms (media={})",
        prewarm_first,
        load_ms,
        o1.start_ms,
        o1.restart_ms,
        o2.start_ms,
        o2.restart_ms,
        o3.start_ms,
        o3.restart_ms,
        dummy_init_ms,
        dummy_close_ms,
        dummy_after.0,
        dummy_after.1,
        media.display(),
    );
    assert!(o1.restart_ms.is_some(), "no first frame for the cold open");
    assert!(!win.is_visible(), "the window must never have been shown");
}
