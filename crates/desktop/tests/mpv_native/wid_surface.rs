//! VWR-B03 (M8-D02): the `wid` libmpv receives is the viewer window's top-level
//! HWND as supplied by the `ViewerWindows` port — never 0, never a child surface.
//! Runtime counterpart of the `loader_and_static` source scan.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use mypikpak_core::playback::{MediaSessionController, MediaStart};
use mypikpak_desktop::ipc::error::IpcError;
use mypikpak_desktop::platform::mpv::player::Player;
use mypikpak_desktop::platform::mpv::{GrantResolver, MpvController, SecretText, fixed_options};
use mypikpak_desktop::windows::viewer::ViewerWindows;
use mypikpak_domain::error::DomainError;
use mypikpak_domain::playback::{PlaybackId, PlaybackRate, SessionKey, StreamGrant, WindowLabel};
use tokio::sync::mpsc;

use super::fake_ffi::FakeMpvApi;
use super::waiting::lock_ok;

const VIEWER_LABEL: &str = "viewer-7";
/// Stand-in for a top-level window handle from the viewer windows port.
const TOP_LEVEL_HWND: u64 = 0x0000_0000_0012_3456;

#[derive(Default)]
struct HwndPort {
    windows: Mutex<HashMap<String, u64>>,
    requested: Mutex<Vec<String>>,
}

impl HwndPort {
    fn open_viewer_window(&self, label: &str) {
        self.windows
            .lock()
            .unwrap()
            .insert(label.to_owned(), TOP_LEVEL_HWND);
    }

    fn forget(&self, label: &str) {
        ViewerWindows::close(self, label);
    }

    fn requested(&self) -> Vec<String> {
        lock_ok(&self.requested).clone()
    }
}

impl ViewerWindows for HwndPort {
    fn create(
        &self,
        label: &str,
        _title: &str,
        _transparent: bool,
        _attempt: u64,
        _poster_handle: Option<&str>,
    ) -> Result<(), IpcError> {
        self.open_viewer_window(label);
        Ok(())
    }

    fn exists(&self, label: &str) -> bool {
        self.windows.lock().unwrap().contains_key(label)
    }

    fn hwnd(&self, label: &str) -> Option<u64> {
        lock_ok(&self.requested).push(label.to_owned());
        self.windows.lock().unwrap().get(label).copied()
    }

    fn close(&self, label: &str) {
        self.windows.lock().unwrap().remove(label);
    }

    fn resize(&self, _label: &str, _media_width: u32, _media_height: u32) -> Option<(f64, f64)> {
        None
    }

    fn set_fullscreen(&self, _label: &str, _fullscreen: bool) -> Result<bool, IpcError> {
        Ok(false)
    }

    fn focus_workspace(&self) {}
}

struct UrlResolver;

impl GrantResolver for UrlResolver {
    fn resolve(&self, _account: &str, grant: &StreamGrant) -> Result<SecretText, DomainError> {
        Ok(SecretText::new(format!(
            "https://stream.invalid/{}",
            grant.expose()
        )))
    }
}

fn viewer_key() -> SessionKey {
    SessionKey {
        playback_id: PlaybackId("pb-wid".into()),
        window_label: WindowLabel(VIEWER_LABEL.to_owned()),
        generation: 1,
    }
}

fn media_start() -> MediaStart {
    MediaStart {
        account: "acc-1".into(),
        grant: StreamGrant::new("grant-1".into()),
        variant_id: "original".into(),
        position_ms: 0,
        rate: PlaybackRate::R1_0,
        volume: 80,
        muted: false,
        paused: false,
        audio_track: None,
        subtitle: None,
    }
}

fn controller_with_port(
    api: Arc<FakeMpvApi>,
    port: &Arc<HwndPort>,
) -> (
    MpvController,
    mpsc::UnboundedReceiver<mypikpak_domain::playback::PlaybackEvent>,
) {
    // Same construction as the production wiring: the wid lookup is the
    // viewer windows port's `hwnd`, nothing else can supply a surface.
    let vw = port.clone();
    let wid_lookup = Arc::new(move |label: &str| vw.hwnd(label));
    let (tx, rx) = mpsc::unbounded_channel();
    (
        MpvController::new(api, Arc::new(UrlResolver), wid_lookup, false, tx),
        rx,
    )
}

fn recorded_wids(api: &Arc<FakeMpvApi>) -> Vec<Option<i64>> {
    let handles = lock_ok(&api.handles).clone();
    handles.iter().map(|handle| lock_ok(handle).wid).collect()
}

fn string_options(api: &Arc<FakeMpvApi>, idx: usize) -> Vec<String> {
    lock_ok(&api.handle(idx))
        .options_set
        .iter()
        .map(|(name, _)| name.clone())
        .collect()
}

#[test]
fn start_binds_mpv_to_the_port_top_level_hwnd() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    rt.block_on(async {
        let api = Arc::new(FakeMpvApi::default());
        let port = Arc::new(HwndPort::default());
        port.open_viewer_window(VIEWER_LABEL);
        let (ctrl, _rx) = controller_with_port(api.clone(), &port);
        let key = viewer_key();

        ctrl.start(&key, media_start()).await.unwrap();

        assert_eq!(
            recorded_wids(&api),
            vec![Some(TOP_LEVEL_HWND as i64)],
            "every created player must be bound to the port's top-level HWND"
        );
        assert!(lock_ok(&api.handle(0)).initialized);
        assert_eq!(
            port.requested(),
            vec![VIEWER_LABEL.to_owned()],
            "the surface is looked up by the viewer window label"
        );
        // `wid` travels as the INT64 property only (the fake records it there),
        // never as a stringified or per-surface option.
        assert!(
            !string_options(&api, 0).iter().any(|name| name == "wid"),
            "wid must not be set as a string property"
        );

        ctrl.release_once(&key).await.unwrap();
        assert_eq!(port.requested().len(), 1);
    });
}

#[test]
fn player_is_created_only_after_the_port_reports_a_window_and_with_that_hwnd() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    rt.block_on(async {
        let api = Arc::new(FakeMpvApi::default());
        let port = Arc::new(HwndPort::default());
        let (ctrl, _rx) = controller_with_port(api.clone(), &port);
        let key = viewer_key();

        // `playback_open` starts the session before the viewer window exists:
        // no player, so no `wid` can reach libmpv yet.
        ctrl.start(&key, media_start()).await.unwrap();
        assert_eq!(lock_ok(&api.handles).len(), 0, "no window, no player");
        assert_eq!(ctrl.session_count(), 1);

        // The window lands, the command hands the port's HWND to the controller.
        ViewerWindows::create(&*port, VIEWER_LABEL, "海边日记.mp4", true, 1, None).unwrap();
        let wid = port.hwnd(VIEWER_LABEL).expect("viewer window handle");
        ctrl.attach_window(VIEWER_LABEL, wid).await.unwrap();

        assert_eq!(recorded_wids(&api), vec![Some(TOP_LEVEL_HWND as i64)]);
        assert!(
            port.requested().iter().all(|label| label == VIEWER_LABEL),
            "only the viewer window label is ever resolved: {:?}",
            port.requested()
        );

        ctrl.release_once(&key).await.unwrap();
    });
}

#[test]
fn missing_or_zero_window_handle_never_reaches_libmpv() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    rt.block_on(async {
        let api = Arc::new(FakeMpvApi::default());
        let port = Arc::new(HwndPort::default());
        port.open_viewer_window(VIEWER_LABEL);
        let (ctrl, _rx) = controller_with_port(api.clone(), &port);
        let key = viewer_key();
        ctrl.start(&key, media_start()).await.unwrap();
        assert_eq!(recorded_wids(&api), vec![Some(TOP_LEVEL_HWND as i64)]);

        // Variant switch after the viewer window is gone: the switch is refused
        // instead of falling back to 0 or another surface.
        port.forget(VIEWER_LABEL);
        assert_eq!(
            ctrl.switch_variant(&key, media_start()).await,
            Err(DomainError::InvalidInput)
        );
        assert_eq!(
            lock_ok(&api.handles).len(),
            1,
            "no second player without a top-level window handle"
        );

        ctrl.release_once(&key).await.unwrap();
    });

    // `Player::new` is the last gate: a 0 `wid` is rejected before any handle
    // is created (a standalone mpv window is the failure M8-D02 gates against).
    let api = Arc::new(FakeMpvApi::default());
    let err = Player::new(api.clone(), &fixed_options(false), 0, Arc::new(|_| {})).unwrap_err();
    assert!(
        format!("{err:?}").contains("wid=0"),
        "wid=0 must be rejected: {err:?}"
    );
    assert!(lock_ok(&api.handles).is_empty());
}
