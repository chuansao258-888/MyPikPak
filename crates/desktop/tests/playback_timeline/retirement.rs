use mypikpak_core::playback::PlaybackDiag;
use mypikpak_desktop::platform::diag::{
    PlaybackSwitchDiag, playback_switch_return, playback_switch_start, playback_timeline_reset,
};

#[test]
fn old_released_after_ipc_return_is_reported() {
    let _serial = super::timeline_lock();
    playback_timeline_reset();
    let window = "viewer-a";
    let request = playback_switch_start(window);
    let diag = PlaybackSwitchDiag;
    diag.switch_committed(window);
    playback_switch_return(window, request);
    diag.switch_old_released(window);
    diag.switch_started(window);

    assert_eq!(
        super::switch::mark_seq(request),
        [
            "switch_ipc_start",
            "switch_committed",
            "switch_ipc_return",
            "switch_old_released"
        ]
    );
}
