#![cfg_attr(
    test,
    allow(
        clippy::disallowed_methods,
        clippy::disallowed_macros,
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic
    )
)]
#![doc = "MyPikPak desktop host: Tauri commands, IPC, platform adapters and wiring."]
#![cfg_attr(
    not(test),
    deny(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::unreachable,
        clippy::todo,
        clippy::unimplemented
    )
)]
#![doc = "Desktop crate root: non-test code is panic-free by deny gate; tests opt out under cfg(test)."]
pub mod bootstrap;
pub mod commands;
pub mod ipc;
pub(crate) mod limits;
pub mod platform;
pub mod windows;
pub mod wiring;
pub use wiring::power as wiring_power;

use tauri::{Emitter, Manager};

/// Cross-origin header carried by every wallpaper-protocol response (200, 404 and
/// the early 400), so the UI's wallpaper-luminance sampler can read the pixels.
const WALLPAPER_CORS_ALLOW_ORIGIN: &str = "Access-Control-Allow-Origin";
const WALLPAPER_CORS_ALLOW_ORIGIN_VALUE: &str = "*";

pub fn extract_wallpaper_token(uri: &tauri::http::Uri) -> Option<&str> {
    if uri.query().is_some() {
        return None;
    }
    let path = uri.path();
    if path.contains("..") || path.contains('\\') {
        return None;
    }
    let scheme = uri.scheme_str()?;
    let host = uri.host()?;
    let allowed_origin = (scheme == "http" && host == "mypikpak-wallpaper.localhost")
        || (scheme == "mypikpak-wallpaper" && host == "localhost");
    if !allowed_origin {
        return None;
    }
    let trimmed = path.strip_prefix('/')?;
    if trimmed.contains('/') {
        return None;
    }
    wiring::is_valid_wallpaper_token(trimmed).then_some(trimmed)
}

pub fn wallpaper_http_response(
    state: &wiring::AppState,
    uri: &tauri::http::Uri,
) -> tauri::http::Response<Vec<u8>> {
    let Some(token) = extract_wallpaper_token(uri) else {
        return tauri::http::Response::builder()
            .status(400)
            .header("Cache-Control", "no-store")
            .header(
                WALLPAPER_CORS_ALLOW_ORIGIN,
                WALLPAPER_CORS_ALLOW_ORIGIN_VALUE,
            )
            .body(Vec::new())
            .unwrap_or_else(|_| tauri::http::Response::new(Vec::new()));
    };
    build_wallpaper_response(state.read_wallpaper_token(token))
}

pub async fn wallpaper_http_response_async(
    state: &wiring::AppState,
    uri: &tauri::http::Uri,
) -> tauri::http::Response<Vec<u8>> {
    let Some(token) = extract_wallpaper_token(uri) else {
        return tauri::http::Response::builder()
            .status(400)
            .header("Cache-Control", "no-store")
            .header(
                WALLPAPER_CORS_ALLOW_ORIGIN,
                WALLPAPER_CORS_ALLOW_ORIGIN_VALUE,
            )
            .body(Vec::new())
            .unwrap_or_else(|_| tauri::http::Response::new(Vec::new()));
    };
    build_wallpaper_response(state.read_wallpaper_token_async(token).await)
}

fn build_wallpaper_response(
    loaded: Result<Option<(Vec<u8>, &'static str)>, mypikpak_domain::error::DomainError>,
) -> tauri::http::Response<Vec<u8>> {
    // The app origin (http://tauri.localhost on Windows) differs from the wallpaper
    // origin (http://mypikpak-wallpaper.localhost/<token>), so the response is
    // cross-origin. Without `Access-Control-Allow-Origin` the image is opaque, drawing
    // it to a canvas taints it and `getImageData` throws, which breaks the
    // wallpaper-luminance sampler in the UI. `*` is deliberate: the protocol serves
    // only user-picked wallpaper images addressed by an opaque token, no credentials
    // or cookies are involved, and the webview CSP (`default-src 'self'`) means only
    // this app can load in the webview.
    let builder = tauri::http::Response::builder()
        .header("Cache-Control", "no-store")
        .header(
            WALLPAPER_CORS_ALLOW_ORIGIN,
            WALLPAPER_CORS_ALLOW_ORIGIN_VALUE,
        );
    match loaded {
        Ok(Some((bytes, mime))) => builder
            .status(200)
            .header("Content-Type", mime)
            .body(bytes)
            .unwrap_or_else(|_| tauri::http::Response::new(Vec::new())),
        _ => builder
            .status(404)
            .body(Vec::new())
            .unwrap_or_else(|_| tauri::http::Response::new(Vec::new())),
    }
}

pub fn media_http_response(
    state: &wiring::AppState,
    requester_window: &str,
    uri: &tauri::http::Uri,
) -> tauri::http::Response<Vec<u8>> {
    let builder = tauri::http::Response::builder().header("Cache-Control", "no-store");
    let Some(handle) = wiring::extract_media_handle(uri) else {
        return builder
            .status(400)
            .body(Vec::new())
            .unwrap_or_else(|_| tauri::http::Response::new(Vec::new()));
    };
    match state.media_handles.get_for_window(handle, requester_window) {
        Some((bytes, mime)) => {
            let body = bytes.as_ref().to_vec();
            builder
                .status(200)
                .header("Content-Type", mime)
                .body(body)
                .unwrap_or_else(|_| tauri::http::Response::new(Vec::new()))
        }
        None => builder
            .status(404)
            .body(Vec::new())
            .unwrap_or_else(|_| tauri::http::Response::new(Vec::new())),
    }
}

pub async fn thumb_http_response_async(
    state: &wiring::AppState,
    requester_window: &str,
    uri: &tauri::http::Uri,
) -> tauri::http::Response<Vec<u8>> {
    let builder = tauri::http::Response::builder().header("Cache-Control", "no-store");
    let Some(handle) = wiring::extract_thumb_handle(uri) else {
        wiring::log_event(
            wiring::DiagLogLevel::Warn,
            "thumb",
            &wiring::DiagEvent {
                op: "legacy",
                code: "-",
                elapsed_ms: None,
                fields: &[(
                    "msg",
                    &format!("status=400 reason=invalid_handle window={requester_window}"),
                )],
            },
        );
        return builder
            .status(400)
            .body(Vec::new())
            .unwrap_or_else(|_| tauri::http::Response::new(Vec::new()));
    };
    let Some(target) = state
        .thumbnail_handles
        .get_for_window(handle, requester_window)
    else {
        let prefix: String = handle.chars().take(8).collect();
        wiring::log_event(
            wiring::DiagLogLevel::Warn,
            "thumb",
            &wiring::DiagEvent {
                op: "legacy",
                code: "-",
                elapsed_ms: None,
                fields: &[(
                    "msg",
                    &format!(
                        "status=404 reason=handle_missing handle={prefix} window={requester_window}"
                    ),
                )],
            },
        );
        return builder
            .status(404)
            .body(Vec::new())
            .unwrap_or_else(|_| tauri::http::Response::new(Vec::new()));
    };
    // APH-R1: an actor photo handle answers the stored JPEG for the versioned
    // (entity id, photoAt) key; a missing or newer row answers 404.
    if let Some(photo) = target.actor_photo {
        let image = match state.library.clone() {
            Some(library) => {
                let session = target.session_id.clone();
                crate::ipc::command::run_blocking(move || {
                    library.actor_photo_bytes(&session, photo.entity_id, photo.photo_at)
                })
                .await
                .ok()
                .flatten()
            }
            None => None,
        };
        return stored_picture_response("actor_photo", image, 86_400);
    }
    // LC84-R6: candidate covers are fetched inside core; this protocol only
    // receives their bytes and never sees the upstream address.
    if let Some(candidate) = target.candidate.as_ref() {
        let image = match (state.library.as_ref(), state.scrape.as_ref()) {
            (Some(library), Some(runtime)) => library
                .candidate_picture(
                    &target.session_id,
                    &candidate.job_id,
                    &candidate.folder_id,
                    &candidate.candidate_id,
                    runtime.queue.clone(),
                )
                .await
                .ok(),
            _ => None,
        };
        return stored_picture_response("candidate", image, 3_600);
    }
    // CLIP-3b: a task preview handle answers from the provider link the
    // CLD-01 reply carried; everything else keeps the drive-entry path.
    if let Some(link) = target.remote_url.as_ref() {
        let fetched = match state.read_preview_image(link) {
            Some(future) => future.await,
            None => Err(mypikpak_domain::error::DomainError::UnsupportedCapability),
        };
        return match fetched {
            Ok(bytes) if !bytes.is_empty() => {
                let mime = wiring::sniff_thumbnail_mime(&bytes);
                wiring::log_event(
                    wiring::DiagLogLevel::Debug,
                    "thumb",
                    &wiring::DiagEvent {
                        op: "legacy",
                        code: "-",
                        elapsed_ms: None,
                        fields: &[(
                            "msg",
                            &format!("status=200 kind=preview bytes={} mime={mime}", bytes.len()),
                        )],
                    },
                );
                tauri::http::Response::builder()
                    .status(200)
                    .header("Cache-Control", "private, max-age=86400, immutable")
                    .header("Content-Type", mime)
                    .body(bytes)
                    .unwrap_or_else(|_| tauri::http::Response::new(Vec::new()))
            }
            Ok(_) => {
                wiring::log_event(
                    wiring::DiagLogLevel::Warn,
                    "thumb",
                    &wiring::DiagEvent {
                        op: "legacy",
                        code: "-",
                        elapsed_ms: None,
                        fields: &[("msg", "status=404 kind=preview reason=empty_bytes")],
                    },
                );
                builder
                    .status(404)
                    .body(Vec::new())
                    .unwrap_or_else(|_| tauri::http::Response::new(Vec::new()))
            }
            Err(error) => {
                wiring::log_event(
                    wiring::DiagLogLevel::Warn,
                    "thumb",
                    &wiring::DiagEvent {
                        op: "legacy",
                        code: "-",
                        elapsed_ms: None,
                        fields: &[("msg", &format!("status=404 kind=preview err={error:?}"))],
                    },
                );
                builder
                    .status(404)
                    .body(Vec::new())
                    .unwrap_or_else(|_| tauri::http::Response::new(Vec::new()))
            }
        };
    }
    match state
        .thumbnails
        .fetch_thumbnail_for_session(
            &target.session_id,
            &target.entry_id,
            target.modified_at.as_deref(),
            Some(&target.cancel_token),
            target.size,
        )
        .await
    {
        // R59-F C2: a handle's URL is stable while it is registered and its
        // entry normalisation makes it immutable per (entry, modified time),
        // so WebView2 may reuse the cached/decoded image across visits.
        Ok(bytes) => {
            let mime = wiring::sniff_thumbnail_mime(&bytes);
            wiring::log_event(
                wiring::DiagLogLevel::Debug,
                "thumb",
                &wiring::DiagEvent {
                    op: "legacy",
                    code: "-",
                    elapsed_ms: None,
                    fields: &[(
                        "msg",
                        &format!(
                            "status=200 entry={} bytes={} mime={mime}",
                            target.entry_id.0,
                            bytes.len()
                        ),
                    )],
                },
            );
            tauri::http::Response::builder()
                .status(200)
                .header("Cache-Control", "private, max-age=86400, immutable")
                .header("Content-Type", mime)
                .body(bytes)
                .unwrap_or_else(|_| tauri::http::Response::new(Vec::new()))
        }
        Err(error) => {
            wiring::log_event(
                wiring::DiagLogLevel::Warn,
                "thumb",
                &wiring::DiagEvent {
                    op: "legacy",
                    code: "-",
                    elapsed_ms: None,
                    fields: &[(
                        "msg",
                        &format!("status=404 entry={} err={error:?}", target.entry_id.0),
                    )],
                },
            );
            // diag/thumb-fetch: surface the redacted content-plane reason the
            // provider collapsed into a bare error (host + range + reqwest kind).
            wiring::drain_thumb_diag();
            builder
                .status(404)
                .body(Vec::new())
                .unwrap_or_else(|_| tauri::http::Response::new(Vec::new()))
        }
    }
}

fn stored_picture_response(
    kind: &str,
    image: Option<Vec<u8>>,
    max_age: u64,
) -> tauri::http::Response<Vec<u8>> {
    match image {
        Some(bytes) if !bytes.is_empty() => {
            wiring::log_event(
                wiring::DiagLogLevel::Debug,
                "thumb",
                &wiring::DiagEvent {
                    op: "legacy",
                    code: "-",
                    elapsed_ms: None,
                    fields: &[(
                        "msg",
                        &format!(
                            "status=200 kind={kind} bytes={} mime=image/jpeg",
                            bytes.len()
                        ),
                    )],
                },
            );
            tauri::http::Response::builder()
                .status(200)
                .header(
                    "Cache-Control",
                    format!("private, max-age={max_age}, immutable"),
                )
                .header("Content-Type", "image/jpeg")
                .body(bytes)
                .unwrap_or_else(|_| tauri::http::Response::new(Vec::new()))
        }
        _ => {
            wiring::log_event(
                wiring::DiagLogLevel::Debug,
                "thumb",
                &wiring::DiagEvent {
                    op: "legacy",
                    code: "-",
                    elapsed_ms: None,
                    fields: &[("msg", &format!("status=404 kind={kind}"))],
                },
            );
            tauri::http::Response::builder()
                .header("Cache-Control", "no-store")
                .status(404)
                .body(Vec::new())
                .unwrap_or_else(|_| tauri::http::Response::new(Vec::new()))
        }
    }
}

// reuse-ignore: single-instance window callback; AppState::open_external_magnets is the popup section
/// MAG-1b/LNK-1: a second launch — typically a browser `magnet:` click — hands
/// its arguments to the running instance. A queued link opens the popup in a
/// spawned task; links left over (no session, no capability, no host, a window
/// that failed to build) fall back to activating the main window and notifying
/// the workspace, as before. F4: `try_state` keeps a pre-manage callback safe.
pub fn on_second_instance<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    args: impl IntoIterator<Item = String>,
) {
    if let Some(idle) = app.try_state::<wiring::headless::IdleRuntime>() {
        idle.second_launch();
    }
    let args: Vec<String> = args.into_iter().collect();
    if !second_launch_opens(&args) {
        return;
    }
    let handle = app.clone();
    wiring::registry().spawn(
        "setup.second_instance",
        wiring::TaskScope::Global,
        async move {
            if handle.try_state::<wiring::headless::WindowGate>().is_none() {
                return;
            }
            if wiring::headless::wait_for_windows(&handle).await.is_err() {
                return;
            }
            let Some(state) = handle.try_state::<wiring::AppState>() else {
                return;
            };
            let queued = state.queue_external_magnets(args);
            if queued == 0 || state.open_external_magnets().await {
                windows::workspace::activate(&handle);
                if queued != 0 {
                    let _ = handle.emit_to("workspace", "external_magnet_received", ());
                }
            }
        },
    );
}

fn second_launch_opens(args: &[String]) -> bool {
    args.iter().any(|arg| arg.starts_with("magnet:"))
        || bootstrap::LaunchMode::from_args(args.iter().cloned())
            != bootstrap::LaunchMode::Background
}

#[cfg(test)]
mod cli_r4_tests {
    #[test]
    fn cli_r4_an_end_with_a_code_is_never_refused() {
        assert!(!super::refuse_exit(Some(0), false));
        assert!(!super::refuse_exit(Some(1), false));
        assert!(super::refuse_exit(None, false));
        assert!(!super::refuse_exit(None, true));
    }

    #[test]
    fn cli_r4_a_second_launch_in_background_opens_nothing() {
        assert!(!super::second_launch_opens(&["--background".into()]));
        assert!(super::second_launch_opens(&[]));
        assert!(super::second_launch_opens(&[
            "--background".into(),
            "magnet:?xt=test".into()
        ]));
    }
}

fn refuse_exit(code: Option<i32>, shown: bool) -> bool {
    code.is_none() && !shown
}

pub fn run() {
    if let Some(code) =
        bootstrap::run_remove_cli_path_arg(std::env::args(), wiring::remove_cli_path)
    {
        std::process::exit(code);
    }
    let mode = bootstrap::LaunchMode::from_args(std::env::args());
    wiring::mark_startup_origin();
    let boot_preferences =
        wiring::read_boot_preferences(wiring::bootstrap_database_path().as_deref());
    let boot_proxy = boot_preferences.proxy.clone();
    bootstrap::apply_webview2_args(boot_preferences.render_flags, &boot_proxy);
    let commands = ipc::export::builder();
    let built = tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, argv, _cwd| {
            on_second_instance(app, argv.into_iter().skip(1));
        }))
        .plugin(tauri_plugin_notification::init())
        .register_asynchronous_uri_scheme_protocol(
            "mypikpak-wallpaper",
            |ctx, request, responder| {
                let app = ctx.app_handle().clone();
                let uri = request.uri().clone();
                wiring::registry().spawn(
                    "protocol.wallpaper",
                    wiring::TaskScope::Global,
                    async move {
                        let state = app.state::<wiring::AppState>();
                        responder.respond(wallpaper_http_response_async(&state, &uri).await);
                    },
                );
            },
        )
        .register_asynchronous_uri_scheme_protocol("mypikpak-media", |ctx, request, responder| {
            let app = ctx.app_handle().clone();
            let requester_window = ctx.webview_label().to_owned();
            let uri = request.uri().clone();
            wiring::registry().spawn("protocol.media", wiring::TaskScope::Global, async move {
                let state = app.state::<wiring::AppState>();
                responder.respond(media_http_response(&state, &requester_window, &uri));
            });
        })
        .register_asynchronous_uri_scheme_protocol("mypikpak-thumb", |ctx, request, responder| {
            let app = ctx.app_handle().clone();
            let requester_window = ctx.webview_label().to_owned();
            let uri = request.uri().clone();
            let scope = app
                .try_state::<wiring::AppState>()
                .and_then(|state| {
                    let handle = wiring::extract_thumb_handle(&uri)?;
                    let target = state
                        .thumbnail_handles
                        .get_for_window(handle, &requester_window)?;
                    Some(state.tasks.account_scope(&target.account))
                })
                .unwrap_or(wiring::TaskScope::Global);
            wiring::registry().spawn("protocol.thumb", scope, async move {
                let state = app.state::<wiring::AppState>();
                responder.respond(thumb_http_response_async(&state, &requester_window, &uri).await);
            });
        })
        .invoke_handler(commands.invoke_handler())
        .setup(move |app| {
            {
                use tauri_plugin_notification::NotificationExt;
                let handle = app.handle().clone();
                let _ = app.notification().on_action(move |_| {
                    wiring::NotificationBridge::focus_workspace(&handle);
                });
            }
            wiring::headless::install(app.handle(), mode != bootstrap::LaunchMode::Background);
            wiring::setup(app, boot_proxy.clone(), mode)?;
            wiring::headless::start(app.handle(), mode != bootstrap::LaunchMode::Background);
            Ok(())
        })
        .on_window_event(|window, event| match event {
            tauri::WindowEvent::CloseRequested { api, .. } => {
                windows::viewer::on_window_close_requested(window, api);
                windows::workspace::on_close_requested(window, api);
            }
            tauri::WindowEvent::Destroyed => {
                if window.label() == "workspace"
                    && let Some(state) = window.try_state::<wiring::AppState>()
                {
                    state.cancel_stale_preview(None);
                }
                // CLD-POP: the popup's stored payload dies with its window.
                if crate::ipc::access::is_clip_popup_label(window.label())
                    && let Some(state) = window.try_state::<wiring::AppState>()
                {
                    state.forget_clip_popup(window.label());
                }
                windows::viewer::on_window_destroyed(window.app_handle(), window.label());
                // DESK-R2a: a closed main window quits the app instead of
                // leaving a hidden login window (and the process) behind.
                if windows::workspace::exits_app_on_destroy(window.label()) {
                    window.app_handle().exit(0);
                }
            }
            // PERF-F09: cloud task polling follows the workspace window —
            // blur/minimize pauses the loop, focus resumes with one fetch.
            // TRF-DD01: native file drops drive the upload overlay on the
            // workspace window only.
            tauri::WindowEvent::DragDrop(event) if window.label() == "workspace" => {
                windows::workspace::on_drag_drop(window, event);
            }
            tauri::WindowEvent::Focused(focused) if window.label() == "workspace" => {
                let active = *focused
                    && window.is_visible().unwrap_or(true)
                    && !window.is_minimized().unwrap_or(false);
                window
                    .app_handle()
                    .state::<wiring::AppState>()
                    .notifications
                    .set_focused(active);
                let cloud = window
                    .app_handle()
                    .state::<wiring::AppState>()
                    .cloud
                    .clone();
                wiring::registry().spawn(
                    "workspace.window_active",
                    wiring::TaskScope::Global,
                    async move {
                        cloud.set_window_active(active).await;
                    },
                );
                if *focused {
                    let search = window
                        .app_handle()
                        .state::<wiring::AppState>()
                        .search
                        .clone();
                    wiring::registry().spawn(
                        "workspace.search_focus",
                        wiring::TaskScope::Global,
                        async move {
                            search.on_app_focused().await;
                        },
                    );
                }
            }
            // CLD-POP-2: a popup is always-on-top until it loses focus.
            tauri::WindowEvent::Focused(focused)
                if crate::ipc::access::is_clip_popup_label(window.label()) && !*focused =>
            {
                let _ = window.set_always_on_top(false);
            }
            _ => {}
        })
        .build(wiring::tauri_context());
    let app = built.unwrap_or_else(|_| std::process::exit(1));
    app.run(|app_handle, event| match event {
        tauri::RunEvent::Exit => wiring::shutdown_on_exit(app_handle),
        tauri::RunEvent::ExitRequested { api, code, .. }
            if app_handle
                .try_state::<wiring::headless::WindowGate>()
                .is_some_and(|gate| refuse_exit(code, gate.was_shown())) =>
        {
            api.prevent_exit();
        }
        _ => {}
    });
}

#[cfg(test)]
mod lc84_r6_protocol_tests {
    use super::stored_picture_response;

    #[test]
    fn lc84_r6_candidate_protocol_uses_jpeg_cache_and_404() {
        let jpeg = vec![0xFF, 0xD8, 0xFF, 0xE0];
        let ok = stored_picture_response("candidate", Some(jpeg.clone()), 3_600);
        assert_eq!(ok.status(), 200);
        assert_eq!(
            ok.headers()["Cache-Control"],
            "private, max-age=3600, immutable"
        );
        assert_eq!(ok.headers()["Content-Type"], "image/jpeg");
        assert_eq!(ok.body(), &jpeg);

        let missing = stored_picture_response("candidate", None, 3_600);
        assert_eq!(missing.status(), 404);
        let empty = stored_picture_response("candidate", Some(Vec::new()), 3_600);
        assert_eq!(empty.status(), 404);
    }
}
