use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use mypikpak_desktop::platform::mpv::{
    DLL_FILENAME, MpvLib, REGISTERED_DLL_SHA256, fixed_options, resolve_exe_dir_dll_path,
};
use mypikpak_desktop::wiring::production_state;
use mypikpak_domain::error::DomainError;
use mypikpak_domain::playback::EntryId;

#[test]
fn dll_is_only_loaded_from_the_executable_directory() {
    let exe = Path::new(r"C:\Program Files\MyPikPak\mypikpak.exe");
    let resolved = resolve_exe_dir_dll_path(exe).expect("exe parent");
    assert_eq!(
        resolved,
        Path::new(r"C:\Program Files\MyPikPak").join(DLL_FILENAME)
    );
    assert!(resolve_exe_dir_dll_path(Path::new("relative.exe")).is_none());
    let err = MpvLib::load(Path::new("libmpv-2.dll"), REGISTERED_DLL_SHA256).unwrap_err();
    assert!(err.to_string().contains("absolute"));
}

#[test]
fn dll_hash_mismatch_is_rejected() {
    let dir = tempfile::tempdir().unwrap();
    let fake_dll = dir.path().join(DLL_FILENAME);
    fs::write(&fake_dll, b"not-a-valid-libmpv-dll").unwrap();
    let err = MpvLib::load(&fake_dll, REGISTERED_DLL_SHA256).unwrap_err();
    assert!(err.to_string().contains("sha256 mismatch"));
}

#[test]
fn missing_dll_makes_the_controller_unavailable() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    rt.block_on(async {
        let dir = tempfile::tempdir().unwrap();
        let app = tauri::test::mock_app();
        let state = production_state("missing-dll".into(), dir.path(), app.handle(), None).unwrap();
        assert!(state.mpv_controller.is_none());
        let err = state
            .playback
            .open("no-session", "viewer-1", EntryId("e1".into()))
            .await
            .unwrap_err();
        assert_eq!(err, DomainError::UnsupportedCapability);
    });
}

#[test]
fn options_are_exactly_the_registered_set() {
    let opts: BTreeMap<&str, &str> = fixed_options(false).into_iter().collect();
    assert_eq!(opts.len(), 17);
    assert_eq!(opts["config"], "no");
    assert_eq!(opts["load-scripts"], "no");
    assert_eq!(opts["ytdl"], "no");
    assert_eq!(opts["osc"], "no");
    assert_eq!(opts["input-default-bindings"], "no");
    assert_eq!(opts["input-vo-keyboard"], "no");
    assert_eq!(opts["terminal"], "no");
    assert_eq!(opts["audio-display"], "no");
    assert_eq!(opts["hwdec"], "auto-safe");
    assert_eq!(opts["vo"], "gpu-next");
    assert_eq!(opts["gpu-api"], "d3d11");
    assert_eq!(opts["keep-open"], "yes");
    assert_eq!(opts["idle"], "yes");
    assert_eq!(opts["network-timeout"], "15");
    assert_eq!(opts["audio-stream-silence"], "yes");
    assert_eq!(opts["msg-level"], "all=no");
}

#[test]
fn production_protocol_whitelist_has_no_file() {
    let opts: BTreeMap<&str, &str> = fixed_options(false).into_iter().collect();
    let wl = opts["demuxer-lavf-o"];
    // `http` is permitted alongside `https` for the loopback 127.0.0.1 multi-connection stream proxy.
    assert_eq!(wl, r#"protocol_whitelist="http,https,tls,tcp,httpproxy""#);
    assert!(!wl.contains("file"));
}

#[test]
fn dev_whitelist_only_in_debug_builds() {
    let src = fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("src/platform/mpv/player.rs"),
    )
    .unwrap();
    assert!(src.contains("#[cfg(debug_assertions)]"));
    assert!(src.contains("#[cfg(not(debug_assertions))]"));
    assert!(src.contains("\"protocol_whitelist=file\""));
    let opts: BTreeMap<&str, &str> = fixed_options(true).into_iter().collect();
    if cfg!(debug_assertions) {
        assert_eq!(opts["demuxer-lavf-o"], "protocol_whitelist=file");
    } else {
        assert_eq!(
            opts["demuxer-lavf-o"],
            r#"protocol_whitelist="http,https,tls,tcp,httpproxy""#
        );
    }
}

#[test]
fn fake_media_file_is_ignored_in_release() {
    let src =
        fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("src/wiring/development.rs"))
            .unwrap();
    let pos = src
        .find("MYPIKPAK_FAKE_MEDIA_FILE")
        .expect("env var present");
    let before = &src[..pos];
    assert!(before.contains("#[cfg(debug_assertions)]"));
    let setup_src =
        fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("src/wiring/setup.rs"))
            .unwrap();
    assert!(!setup_src.contains("MYPIKPAK_FAKE_MEDIA_FILE"));
}

#[test]
fn release_build_has_no_probe_code() {
    let src_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    fn scan(dir: &Path) {
        for entry in fs::read_dir(dir).unwrap() {
            let p = entry.unwrap().path();
            if p.is_dir() {
                scan(&p);
            } else if p.extension().is_some_and(|e| e == "rs") {
                let text = fs::read_to_string(&p).unwrap();
                assert!(!text.contains("mpv_surface"), "{}", p.display());
                assert!(!text.contains("mpvprobe"), "{}", p.display());
            }
        }
    }
    scan(&src_dir);
}

#[test]
fn player_init_succeeds_with_production_options_and_rejects_unquoted_lavf_commas() {
    use std::sync::Arc;

    use mypikpak_desktop::platform::mpv::player::{MpvError, Player};

    use super::fake_ffi::FakeMpvApi;

    let api = Arc::new(FakeMpvApi::default());
    let prod_opts = fixed_options(false);
    let player = Player::new(api.clone(), &prod_opts, 1, Arc::new(|_| {}))
        .expect("quoted demuxer-lavf-o must pass OPT_KEYVALUELIST validation");
    let _ = player.close();

    let mut bad_opts = prod_opts;
    for (k, v) in &mut bad_opts {
        if *k == "demuxer-lavf-o" {
            *v = "protocol_whitelist=https,tls,tcp,httpproxy";
        }
    }
    let err = Player::new(api, &bad_opts, 1, Arc::new(|_| {})).unwrap_err();
    assert!(matches!(err, MpvError::Init(msg) if msg.contains("demuxer-lavf-o")));
}

#[test]
fn mpv_wid_is_viewer_window_hwnd_without_child_surface() {
    let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    assert!(!manifest_dir.join("src/windows/video_surface.rs").exists());
    assert!(!manifest_dir.join("src/windows/mpv_surface.rs").exists());

    // SPLIT-3 (L-09) turned viewer.rs into the windows/viewer/ module folder:
    // scan every file of the folder, so moving code between children keeps the check.
    let mut viewer_files: Vec<_> = fs::read_dir(manifest_dir.join("src/windows/viewer"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "rs"))
        .collect();
    viewer_files.sort();
    let viewer_src: String = viewer_files
        .iter()
        .map(|path| fs::read_to_string(path).unwrap())
        .collect::<Vec<_>>()
        .join("\n");
    for forbidden in [
        "video_surface",
        "video_surfaces",
        "RegisterClassW",
        "CreateWindowExW",
        "WS_CHILD",
        "sync_surface_size",
    ] {
        assert!(
            !viewer_src.contains(forbidden),
            "viewer/service.rs must not contain {forbidden}"
        );
    }
    let hwnd_fn_start = viewer_src
        .find("fn hwnd(&self, label: &str)")
        .expect("TauriViewerWindows::hwnd");
    let hwnd_fn_body = &viewer_src[hwnd_fn_start..hwnd_fn_start + 260];
    assert!(hwnd_fn_body.contains("get_webview_window(label)"));
    assert!(hwnd_fn_body.contains(".hwnd()"));

    let lib_src = fs::read_to_string(manifest_dir.join("src/lib.rs")).unwrap();
    assert!(!lib_src.contains("sync_surface_size"));

    // The windows port is the only surface supplier: production wires the
    // controller's wid lookup to `ViewerWindows::hwnd`, and `playback_open`
    // attaches with the same port for the label it just created.
    let wiring = fs::read_to_string(manifest_dir.join("src/wiring/playback.rs")).unwrap();
    assert!(
        wiring.contains("move |label| vw.hwnd(label)"),
        "MpvController wid_lookup must come from the viewer windows port"
    );
    let open_cmd = fs::read_to_string(manifest_dir.join("src/commands/playback.rs")).unwrap();
    assert!(
        open_cmd.contains("state.viewer_windows.hwnd(&viewer_label)"),
        "attach_window must use the viewer windows port handle"
    );
    let ops = fs::read_to_string(manifest_dir.join("src/platform/mpv/ops.rs")).unwrap();
    for invented in ["wid_lookup(&\"", "wid: 0", "unwrap_or(0)"] {
        assert!(
            !ops.contains(invented),
            "ops.rs must not invent a surface: {invented}"
        );
    }
    assert!(
        ops.contains("let Some(wid) = (self.wid_lookup)(&key.window_label.0)"),
        "start must resolve the surface from the viewer window label"
    );
}
