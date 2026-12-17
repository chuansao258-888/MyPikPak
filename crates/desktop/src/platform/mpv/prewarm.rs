//! M8-R98b-3: the one-shot player pre-warm.
//!
//! Measured with real libmpv (`tests/r98b_prewarm_measure.rs`, local sample,
//! off-screen hidden window, ao=null):
//! - the DLL load (~7.5–8.2 s in-process, sha256 + `LoadLibraryExW`) already
//!   happens at app wiring, before any click — nothing to pre-warm there;
//! - the synchronous `mpv_create`/options/`mpv_initialize` + `loadfile`
//!   submit is 2–4 ms warm and ~3 ms cold — negligible on its own;
//! - the pre-warmable part is the GPU/VO bring-up behind the first frame:
//!   cold first open reached `PLAYBACK_RESTART` at 557/461/480 ms, the same
//!   process's second open at ~415 ms; with a media-less dummy player
//!   created and destroyed FIRST (init 2–3 ms, close ~11 ms) the first open
//!   reached 461/457/457 ms — i.e. the dummy init absorbs the driver/GPU
//!   cold start (≈50–100 ms locally, more on a fresh boot where shader
//!   caches are cold too).
//!
//! The pre-warm therefore creates one real (but never shown, off-screen)
//! top-level HWND, runs `Player::new` against it with the production fixed
//! options, lets the VO thread bring up for a moment, and closes it. No file
//! is loaded, no session exists, failures are silently ignored, and nothing
//! is ever visible (PK-010: the window is parked at the standard off-screen
//! origin and `ShowWindow` is never called).

use std::ffi::c_void;
use std::sync::Arc;

/// Runs the dummy create/destroy on the CALLING (blocking) thread.
pub fn run_dummy_player(api: Arc<dyn crate::platform::mpv::ffi::MpvApi>, proxy_option: &str) {
    #[cfg(windows)]
    run_windows(api, proxy_option);
    #[cfg(not(windows))]
    {
        let _ = api;
        let _ = proxy_option;
    }
}

#[cfg(windows)]
fn run_windows(api: Arc<dyn crate::platform::mpv::ffi::MpvApi>, proxy_option: &str) {
    use std::time::Instant;
    use windows_sys::Win32::Foundation::HINSTANCE;
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::WindowsAndMessaging as wm;

    use super::player::Player;
    use super::player::fixed_options;
    use crate::platform::limits::{
        MPV_PREWARM_PUMP_INTERVAL, MPV_PREWARM_SURFACE_SIZE as SIZE,
        MPV_PREWARM_WARM_WINDOW as WARM_WINDOW,
    };
    use crate::platform::mpv::events::MpvDecodedEvent;

    const OFFSCREEN: i32 = -32_000;

    let cls: Vec<u16> = "MyPikPakMpvPrewarm\0".encode_utf16().collect();
    // SAFETY: NULL retrieves the current module handle.
    let inst: HINSTANCE = unsafe { GetModuleHandleW(std::ptr::null()) };
    let registered = {
        unsafe extern "system" fn wnd_proc(
            hwnd: *mut c_void,
            msg: u32,
            wp: usize,
            lp: isize,
        ) -> isize {
            // SAFETY: default procedure for a plain popup surface.
            unsafe { wm::DefWindowProcW(hwnd, msg, wp, lp) }
        }
        // SAFETY: WNDCLASSEXW is a C POD struct; zeroing it yields null
        // handles/pointers for the optional fields before the explicit ones.
        let mut wc: wm::WNDCLASSEXW = unsafe { std::mem::zeroed() };
        wc.cbSize = std::mem::size_of::<wm::WNDCLASSEXW>() as u32;
        wc.style = wm::CS_OWNDC;
        wc.lpfnWndProc = Some(wnd_proc);
        wc.hInstance = inst;
        wc.lpszClassName = cls.as_ptr();
        // SAFETY: `cls` and `wc` are valid for the call.
        unsafe { wm::RegisterClassExW(&wc) != 0 }
    };
    if !registered {
        return;
    }
    let title: Vec<u16> = "MyPikPakMpvPrewarm\0".encode_utf16().collect();
    // SAFETY: registered class; the window is created off-screen and never
    // shown (no ShowWindow call anywhere).
    let hwnd = unsafe {
        wm::CreateWindowExW(
            0,
            cls.as_ptr(),
            title.as_ptr(),
            wm::WS_POPUP,
            OFFSCREEN,
            OFFSCREEN,
            SIZE,
            SIZE,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            inst,
            std::ptr::null(),
        )
    };
    if hwnd.is_null() {
        return;
    }
    let wid = hwnd as usize as u64;
    let forward: Arc<dyn Fn(MpvDecodedEvent) + Send + Sync> = Arc::new(|_| {});
    // The blocking calls (create/initialize/terminate) belong on this
    // `spawn_blocking` thread (M8-R89), never on an async worker.
    let mut options = fixed_options(false);
    options.push(("http-proxy", proxy_option));
    let player = Player::new(api, &options, wid, forward);
    if let Ok(player) = player {
        let until = Instant::now() + WARM_WINDOW;
        while Instant::now() < until {
            // Keep this thread's message queue moving while the VO thread
            // brings up against the hidden surface (the real webview loop
            // does the same while visible).
            let mut msg = unsafe { std::mem::zeroed::<wm::MSG>() };
            // SAFETY: PeekMessageW on our own thread's queue.
            unsafe {
                while wm::PeekMessageW(&mut msg, std::ptr::null_mut(), 0, 0, wm::PM_REMOVE) != 0 {
                    wm::TranslateMessage(&msg);
                    wm::DispatchMessageW(&msg);
                }
            }
            // Protocol wait: keep polling the queue while the VO thread brings up.
            std::thread::park_timeout(MPV_PREWARM_PUMP_INTERVAL);
        }
        let _ = player.close();
    }
    // SAFETY: this thread created and still owns `hwnd`; it was never shown.
    unsafe { wm::DestroyWindow(hwnd) };
}
