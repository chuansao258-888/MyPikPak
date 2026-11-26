//! Visible manual-check mode (M8-R50) and the off-screen smoke variant
//! (MPV-03). Automation must never launch `--visible` on the desktop; only
//! the user runs it. `--visible-smoke` runs the SAME app and code path in a
//! hidden off-screen window (ao=null) driven by `smoke::smoke_driver`.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::child_surface::{VisibleChildSurface, place_offscreen_and_show, window_frame};
use crate::ffi::{MpvLib, ProbeError, ProbeResult};
use crate::manual;
use crate::player::{Player, fixed_options};
use crate::report::{ParsedArgs, SurfaceKind};
use crate::state::{VisibleState, WinCache, sync_child};
use crate::surface::Guard;

/// Builds and runs the M8-R50 application. `smoke` selects the off-screen
/// self-test variant (MPV-03); automation runs smoke only, never visible.
pub fn run(args: &ParsedArgs, smoke: bool) -> ProbeResult<i32> {
    let lib = MpvLib::load(&args.libmpv, crate::ffi::REGISTERED_DLL_SHA256)?;
    let webview_dir = manual::webview_dir(&args.samples)
        .ok_or_else(|| ProbeError::Usage("bad samples dir".into()))?;
    let manual_path = args
        .manual_json
        .clone()
        .ok_or_else(|| ProbeError::Usage("manual-json missing".into()))?;
    let surface_mode = args.surface;
    let options = fixed_options(smoke); // smoke: ao=null; visible: real audio
    let sample_path = args.samples.join("h264_1080p60.mp4");
    let mode_name = match surface_mode {
        SurfaceKind::Parent => "parent（mpv 直接画进窗口）",
        SurfaceKind::Child => "child（独立子窗口垫在 WebView 之下）",
    };
    let page = manual::manual_page_html(
        sample_path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("?"),
        mode_name,
    );
    let state = Arc::new(VisibleState {
        app: Mutex::new(None),
        session: Mutex::new(None),
        manual_path,
        surface_child: Mutex::new(None),
        win: WinCache {
            w: AtomicU32::new(1280),
            h: AtomicU32::new(720),
            scale_bits: AtomicU64::new(1.0f64.to_bits()),
            fullscreen: AtomicBool::new(false),
            resizes: AtomicU32::new(0),
        },
        probe_hwnd: AtomicU64::new(0),
        ready: AtomicBool::new(false),
        state_hits: AtomicU64::new(0),
    });

    let mut context = tauri::test::mock_context::<tauri::Wry, _>(EmptyAssets);
    // The probe must not read the production window config or data (M8-R50).
    *context.config_mut() = tauri::Config {
        identifier: "com.mypikpak.mpvprobe".to_string(),
        app: tauri::utils::config::AppConfig {
            windows: vec![],
            security: tauri::utils::config::SecurityConfig {
                csp: None,
                ..Default::default()
            },
            ..Default::default()
        },
        ..Default::default()
    };
    let index_url = tauri::Url::parse("mpvprobe://probe/index.html")
        .map_err(|e| ProbeError::Usage(format!("probe index url: {e}")))?;

    // MPV-03: the same hard on-screen guard as the headless probe runs in
    // smoke mode (a window meeting a monitor -> exit 3). Visible mode is
    // intentionally on-screen, so the guard applies to smoke only.
    let guard = smoke.then(Guard::start);
    let guard_fired = guard.as_ref().map(|g| g.fired.clone());
    let smoke_out = smoke.then(|| smoke_json_path(args, surface_mode));
    // Guard diagnostics (MPV-03): sample every 50 ms which process windows
    // are visible and whether the PROBE window itself meets a monitor. The
    // shared headless Guard cannot tell foreign WebView2-internal top-levels
    // (transient Chrome_WidgetWin windows during init) apart from our
    // window, so the smoke verdict fails with exit 3 only when the probe's
    // own window touches a monitor; a guard fired purely by foreign
    // transient windows is recorded and does not fail the smoke.
    let smoke_diag: Arc<Mutex<Vec<Vec<[i32; 4]>>>> = Arc::new(Mutex::new(Vec::new()));
    let own_on_screen = Arc::new(AtomicBool::new(false));
    if smoke {
        let diag = smoke_diag.clone();
        let own = own_on_screen.clone();
        let diag_state = state.clone();
        std::thread::spawn(move || {
            loop {
                let vis: Vec<[i32; 4]> = crate::window::process_windows()
                    .iter()
                    .filter(|(_, v)| *v)
                    .map(|(r, _)| [r.left, r.top, r.right, r.bottom])
                    .collect();
                if !vis.is_empty() {
                    let mut d = diag.lock().unwrap();
                    if d.last().is_none_or(|p| *p != vis) && d.len() < 600 {
                        d.push(vis);
                    }
                }
                let hwnd = diag_state.probe_hwnd.load(Ordering::Relaxed);
                if hwnd != 0
                    && let Some(rect) = window_frame(hwnd)
                {
                    let mons = crate::window::monitor_rects();
                    if mons
                        .iter()
                        .any(|m| crate::surface::rect_intersects(&rect, m))
                    {
                        own.store(true, Ordering::SeqCst);
                    }
                }
                std::thread::sleep(Duration::from_millis(50));
            }
        });
    }

    let protocol_state = state.clone();
    let protocol_page = page.clone();
    let events_state = state.clone();
    let setup_state = state.clone();
    let setup_diag = smoke_diag.clone();
    let setup_own = own_on_screen.clone();
    let app = tauri::Builder::default()
        .register_uri_scheme_protocol("mpvprobe", move |_ctx, request| {
            let uri = request.uri().to_string();
            if uri.contains("/index.html") {
                return response(
                    protocol_page.clone().into_bytes(),
                    "text/html; charset=utf-8",
                );
            }
            let query = uri
                .split_once('?')
                .map(|(_, q)| q.to_string())
                .unwrap_or_default();
            let cmd = manual::parse_probe_query(&query);
            let body = crate::state::handle_command(&protocol_state, cmd).unwrap_or_default();
            response(body, "application/json")
        })
        .setup(move |app| {
            use tauri::{WebviewUrl, WebviewWindowBuilder};
            let mut wb =
                WebviewWindowBuilder::new(app, "probe", WebviewUrl::CustomProtocol(index_url))
                    .title("mpv 表面探针（人工检查）")
                    .inner_size(1280.0, 720.0)
                    .transparent(true)
                    .data_directory(webview_dir)
                    .visible(!smoke);
            if smoke {
                // Park outside every monitor BEFORE the window ever shows.
                let monitors = crate::window::monitor_rects();
                let (x, y) = crate::surface::offscreen_origin(&monitors, 1280, 720);
                wb = wb.position(x as f64, y as f64);
            }
            let window = wb.build()?;
            *setup_state.app.lock().unwrap() = Some(app.handle().clone());
            let size = window.inner_size()?;
            setup_state.win.w.store(size.width, Ordering::Relaxed);
            setup_state.win.h.store(size.height, Ordering::Relaxed);
            setup_state
                .win
                .scale_bits
                .store(window.scale_factor()?.to_bits(), Ordering::Relaxed);
            let hwnd = window.hwnd()?.0 as u64;
            setup_state.probe_hwnd.store(hwnd, Ordering::Relaxed);
            if smoke {
                // hidden -> off-screen -> shown without activation (MPV-03)
                place_offscreen_and_show(hwnd, 1280, 720).map_err(std::io::Error::other)?;
            }
            let wid: u64 = match surface_mode {
                // parent: mpv renders into the Tauri window itself.
                SurfaceKind::Parent => hwnd,
                // child: independent child HWND under the WebView area.
                SurfaceKind::Child => {
                    let child =
                        VisibleChildSurface::attach(hwnd, size.width as i32, size.height as i32)
                            .map_err(std::io::Error::other)?;
                    let wid = child.wid();
                    *setup_state.surface_child.lock().unwrap() = Some(child);
                    wid
                }
            };
            let (player, inbox) = Player::new(lib.clone(), &options, wid)
                .map_err(|e| std::io::Error::other(e.to_string()))?;
            player
                .command(&["loadfile", &sample_path.to_string_lossy()])
                .map_err(|e| std::io::Error::other(e.to_string()))?;
            player
                .set_property_string("pause", "yes")
                .map_err(|e| std::io::Error::other(e.to_string()))?;
            *setup_state.session.lock().unwrap() = Some((player, inbox));
            if smoke {
                let st = setup_state.clone();
                let app_handle = app.handle().clone();
                let fired = guard_fired.expect("smoke guard exists");
                let out = smoke_out.clone().expect("smoke output path");
                let diag = setup_diag.clone();
                let own = setup_own.clone();
                std::thread::spawn(move || {
                    let code = crate::smoke::smoke_driver(
                        st,
                        app_handle,
                        fired,
                        &out,
                        surface_mode,
                        diag,
                        own,
                    );
                    std::process::exit(code);
                });
                // Hard 60 s timeout (MPV-03): whichever thread is still
                // alive when it expires exits non-zero.
                std::thread::spawn(|| {
                    std::thread::sleep(Duration::from_secs(60));
                    std::process::exit(1);
                });
            }
            Ok(())
        })
        .on_window_event(move |_window, event| match event {
            tauri::WindowEvent::Resized(size) => {
                events_state.win.w.store(size.width, Ordering::Relaxed);
                events_state.win.h.store(size.height, Ordering::Relaxed);
                events_state.win.resizes.fetch_add(1, Ordering::Relaxed);
                sync_child(&events_state);
            }
            tauri::WindowEvent::ScaleFactorChanged {
                scale_factor,
                new_inner_size,
                ..
            } => {
                events_state
                    .win
                    .scale_bits
                    .store(scale_factor.to_bits(), Ordering::Relaxed);
                events_state
                    .win
                    .w
                    .store(new_inner_size.width, Ordering::Relaxed);
                events_state
                    .win
                    .h
                    .store(new_inner_size.height, Ordering::Relaxed);
                sync_child(&events_state);
            }
            _ => {}
        })
        .build(context)
        .map_err(|e| ProbeError::Win32(format!("tauri build: {e}")))?;
    let _guard = guard;
    app.run(|_app, _event| {});
    Ok(0)
}

fn response(body: Vec<u8>, ctype: &str) -> tauri::http::Response<Vec<u8>> {
    tauri::http::Response::builder()
        .header("Content-Type", ctype)
        .body(body)
        .expect("static response")
}

fn smoke_json_path(args: &ParsedArgs, mode: SurfaceKind) -> PathBuf {
    if let Some(p) = &args.probe_json {
        return p.clone();
    }
    let m = if mode == SurfaceKind::Parent {
        "parent"
    } else {
        "child"
    };
    let dir = args
        .manual_json
        .as_ref()
        .and_then(|p| p.parent())
        .map(Path::to_path_buf)
        .unwrap_or_default();
    dir.join(format!(
        "smoke-visible-{m}-{}.json",
        crate::report::chrono_like_stamp()
    ))
}

/// Empty asset provider: the page comes from the custom protocol, so the
/// probe registers no bundled assets (M8-R50 isolation).
struct EmptyAssets;

impl<R: tauri::Runtime> tauri::Assets<R> for EmptyAssets {
    fn get(&self, key: &tauri::utils::assets::AssetKey) -> Option<std::borrow::Cow<'_, [u8]>> {
        let _ = key;
        None
    }
    fn iter(&self) -> Box<tauri::utils::assets::AssetsIter<'_>> {
        Box::new(std::iter::empty())
    }
    fn csp_hashes(
        &self,
        html_path: &tauri::utils::assets::AssetKey,
    ) -> Box<dyn Iterator<Item = tauri::utils::assets::CspHash<'_>> + '_> {
        let _ = html_path;
        Box::new(std::iter::empty())
    }
}
