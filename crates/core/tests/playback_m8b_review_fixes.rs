#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
mod playback_common;

use std::sync::{Arc, atomic::Ordering};

use mypikpak_domain::{
    error::DomainError,
    playback::{
        ExternalPlayer, MediaVariant, PlaybackAction, PlaybackEvent, PlaybackEventKind,
        PlaybackFailure, PlaybackPhase, VariantLabel,
    },
};
use playback_common::{Harness, Latch, restart_state, tick, with_timeout};

fn two_variants() -> Vec<MediaVariant> {
    vec![
        MediaVariant {
            variant_id: "original".into(),
            label: VariantLabel::Original,
            selectable: true,
        },
        MediaVariant {
            variant_id: "720p".into(),
            label: VariantLabel::P720,
            selectable: true,
        },
    ]
}

#[tokio::test]
async fn picker_does_not_block_commands_events_or_close() {
    let h = Harness::with_m8b_aux().await;
    let opened = h.open("viewer-1", "v1").await.unwrap();
    // M8-R96 A: the first restart arrives before the subscription.
    h.send_event(restart_state(
        &opened.key,
        PlaybackPhase::Playing,
        opened.state.duration_ms,
    ))
    .await;
    let mut rx = h.subscribe(&opened.key).await.unwrap();
    let gate = Latch::new();
    h.ports.m8b.gate_next_picker(Arc::clone(&gate));

    let svc = Arc::clone(&h.service);
    let key = opened.key.clone();
    let sid = h.session_id.clone();
    let pick_task = tokio::spawn(async move { svc.pick_subtitle(&key, &sid).await });
    with_timeout("picker entered", gate.entered()).await;

    // Seek, pause, and ticks all proceed while picker is open.
    let sought = with_timeout("seek", h.service.seek(&opened.key, &h.session_id, 5_000))
        .await
        .unwrap();
    assert_eq!(sought.state.position_ms, 5_000);
    let paused = h.control(&opened.key, PlaybackAction::Pause).await.unwrap();
    assert_eq!(paused.state.phase, PlaybackPhase::Paused);
    h.send_event(tick(&opened.key, 6_000)).await;
    let ev = with_timeout("tick delivered", rx.recv()).await.unwrap();
    assert_eq!(ev.position_ms, Some(6_000));

    // Closing the window completes while picker is still open.
    with_timeout("close_window", h.service.close_window("viewer-1")).await;
    assert!(!h.service.has_window("viewer-1"));

    gate.finish();
    let err = with_timeout("pick result", pick_task)
        .await
        .unwrap()
        .unwrap_err();
    assert_eq!(err, DomainError::StaleSession);
    assert_eq!(h.ports.m8b.load_subtitle_calls.load(Ordering::Relaxed), 0);
}

#[tokio::test]
async fn second_picker_is_invalid_input() {
    let h = Harness::with_m8b_aux().await;
    let opened = h.open("viewer-1", "v1").await.unwrap();
    let gate = Latch::new();
    h.ports.m8b.gate_next_picker(Arc::clone(&gate));

    let svc = Arc::clone(&h.service);
    let key = opened.key.clone();
    let sid = h.session_id.clone();
    let first = tokio::spawn(async move { svc.pick_subtitle(&key, &sid).await });
    with_timeout("picker entered", gate.entered()).await;

    let second_err = with_timeout(
        "second picker",
        h.service.pick_subtitle(&opened.key, &h.session_id),
    )
    .await
    .unwrap_err();
    assert_eq!(second_err, DomainError::InvalidInput);

    gate.finish();
    assert!(
        with_timeout("first picker", first)
            .await
            .unwrap()
            .unwrap()
            .is_some()
    );
}

#[tokio::test]
async fn picker_cancel_is_none() {
    let h = Harness::with_m8b_aux().await;
    let opened = h.open("viewer-1", "v1").await.unwrap();
    h.ports.m8b.set_picked_subtitle(Ok(None));
    let res = with_timeout(
        "cancel picker",
        h.service.pick_subtitle(&opened.key, &h.session_id),
    )
    .await
    .unwrap();
    assert!(res.is_none());
    assert_eq!(h.ports.m8b.load_subtitle_calls.load(Ordering::Relaxed), 0);
}

#[tokio::test]
async fn picker_result_after_account_change_is_session_changed() {
    let h = Harness::with_m8b_aux().await;
    let opened = h.open("viewer-1", "v1").await.unwrap();
    let gate = Latch::new();
    h.ports.m8b.gate_next_picker(Arc::clone(&gate));

    let svc = Arc::clone(&h.service);
    let key = opened.key.clone();
    let sid = h.session_id.clone();
    let pick_task = tokio::spawn(async move { svc.pick_subtitle(&key, &sid).await });
    with_timeout("picker entered", gate.entered()).await;

    let _new_sid = h.relogin("account-b").await;
    gate.finish();
    let err = with_timeout("pick result", pick_task)
        .await
        .unwrap()
        .unwrap_err();
    assert_eq!(err, DomainError::SessionChanged);
    assert_eq!(h.ports.m8b.load_subtitle_calls.load(Ordering::Relaxed), 0);
}

#[tokio::test]
async fn events_are_delivered_while_a_command_waits() {
    for mode in ["seek", "switch_grant", "switch_controller", "refresh"] {
        let h = Harness::new().await;
        h.ports.m8b.set_variants(two_variants());
        let opened = h.open("viewer-1", "v1").await.unwrap();
        // M8-R96 A: the first restart lands before the subscription, so the
        // commands below run and `rx` only sees the events under test.
        h.send_event(restart_state(
            &opened.key,
            PlaybackPhase::Playing,
            opened.state.duration_ms,
        ))
        .await;
        let mut rx = h.subscribe(&opened.key).await.unwrap();
        let gate = Latch::new();
        match mode {
            "seek" => h.ports.m8b.gate_next_seek(Arc::clone(&gate)),
            "switch_grant" => h.ports.gate_next_refresh(Arc::clone(&gate)),
            "switch_controller" => h.ports.m8b.gate_next_switch(Arc::clone(&gate)),
            _ => {
                h.ports.fail_refresh.store(true, Ordering::Release);
                h.send_event(PlaybackEvent {
                    session: opened.key.clone(),
                    kind: PlaybackEventKind::Failed,
                    state: None,
                    position_ms: None,
                    tracks: None,
                    film: None,
                })
                .await;
                while rx.try_recv().is_ok() {}
                h.ports.fail_refresh.store(false, Ordering::Release);
                h.ports.gate_next_refresh(Arc::clone(&gate));
            }
        }

        let svc = Arc::clone(&h.service);
        let key = opened.key.clone();
        let sid = h.session_id.clone();
        let cmd = tokio::spawn(async move {
            match mode {
                "seek" => svc.seek(&key, &sid, 12_000).await.map(|_| ()),
                "switch_grant" | "switch_controller" => {
                    svc.switch_variant(&key, &sid, "720p").await.map(|_| ())
                }
                _ => svc.refresh_stream(&key, &sid).await.map(|_| ()),
            }
        });
        with_timeout("command entered", gate.entered()).await;

        // Tick must be delivered immediately without waiting for the parked command.
        h.send_event(tick(&opened.key, 9_999)).await;
        let mut saw_tick = false;
        while let Ok(ev) = rx.try_recv() {
            if ev.kind == PlaybackEventKind::PositionTick && ev.position_ms == Some(9_999) {
                saw_tick = true;
            }
        }
        assert!(saw_tick, "tick delivered while {mode} was waiting");

        gate.finish();
        with_timeout("command finished", cmd)
            .await
            .unwrap()
            .unwrap();
    }
}

#[tokio::test]
async fn reconnect_still_serialized_with_commands() {
    let h = Harness::new().await;
    let opened = h.open("viewer-1", "v1").await.unwrap();
    // M8-R96 A: the seek under test needs the session past its first restart.
    h.send_event(restart_state(
        &opened.key,
        PlaybackPhase::Playing,
        opened.state.duration_ms,
    ))
    .await;
    let gate = Latch::new();
    h.ports.m8b.gate_next_seek(Arc::clone(&gate));

    let svc = Arc::clone(&h.service);
    let key = opened.key.clone();
    let sid = h.session_id.clone();
    let seek_task = tokio::spawn(async move { svc.seek(&key, &sid, 4_000).await });
    with_timeout("seek entered", gate.entered()).await;

    let svc2 = Arc::clone(&h.service);
    let key2 = opened.key.clone();
    let reconnect_task = tokio::spawn(async move {
        svc2.on_media_event(PlaybackEvent {
            session: key2,
            kind: PlaybackEventKind::Failed,
            state: None,
            position_ms: None,
            tracks: None,
            film: None,
        })
        .await;
    });
    tokio::task::yield_now().await;
    // Refresh has NOT run yet because reconnect is serialized behind command_lock.
    assert_eq!(h.ports.refresh.load(Ordering::Relaxed), 1);

    gate.finish();
    with_timeout("seek", seek_task).await.unwrap().unwrap();
    with_timeout("reconnect", reconnect_task).await.unwrap();
    assert_eq!(h.ports.refresh.load(Ordering::Relaxed), 2);
}

#[tokio::test]
async fn closed_session_drops_events_without_lock() {
    let h = Harness::new().await;
    let opened = h.open("viewer-1", "v1").await.unwrap();
    h.close(&opened.key).await.unwrap();
    h.send_event(PlaybackEvent {
        session: opened.key.clone(),
        kind: PlaybackEventKind::Failed,
        state: None,
        position_ms: None,
        tracks: None,
        film: None,
    })
    .await;
    h.send_event(tick(&opened.key, 1_000)).await;
    assert_eq!(h.service.stale_event_count(), 2);
    assert_eq!(h.ports.refresh.load(Ordering::Relaxed), 1);
}

#[tokio::test]
async fn external_list_requires_the_session_key() {
    let h = Harness::with_m8b_aux().await;
    h.ports.m8b.set_external_players(vec![ExternalPlayer {
        app_id: "mpv".into(),
        display_name: "mpv".into(),
    }]);
    let opened = h.open("viewer-1", "v1").await.unwrap();
    let mut wrong_gen = opened.key.clone();
    wrong_gen.generation = 99;
    assert_eq!(
        with_timeout(
            "wrong gen list",
            h.service.list_external_players(&wrong_gen, &h.session_id),
        )
        .await
        .unwrap_err(),
        DomainError::StaleSession
    );
    let ok = with_timeout(
        "valid list",
        h.service.list_external_players(&opened.key, &h.session_id),
    )
    .await
    .unwrap();
    assert_eq!(ok.len(), 1);
}

#[tokio::test]
async fn switch_phase_changes_are_delivered() {
    for fail in [false, true] {
        let h = Harness::new().await;
        h.ports.m8b.set_variants(two_variants());
        let opened = h.open("viewer-1", "v1").await.unwrap();
        // M8-R96 A: switch requires the first restart to have arrived.
        h.send_event(restart_state(
            &opened.key,
            PlaybackPhase::Playing,
            opened.state.duration_ms,
        ))
        .await;
        let mut rx = h.subscribe(&opened.key).await.unwrap();
        if fail {
            h.ports
                .m8b
                .fail_switch_variant
                .store(true, Ordering::Release);
        }
        let _ = with_timeout(
            "switch",
            h.service.switch_variant(&opened.key, &h.session_id, "720p"),
        )
        .await
        .unwrap();

        let buffering = with_timeout("buffering", rx.recv()).await.unwrap();
        let restored = with_timeout("restored", rx.recv()).await.unwrap();
        assert_eq!(buffering.state.unwrap().phase, PlaybackPhase::Buffering);
        assert_eq!(restored.state.unwrap().phase, PlaybackPhase::Playing);
    }
    let _ = PlaybackFailure::LinkExpired;
}

#[tokio::test]
async fn picker_receives_the_calling_window() {
    let h = Harness::with_m8b_aux().await;
    let a = h.open("viewer-a", "v1").await.unwrap();
    let b = h.open("viewer-b", "v2").await.unwrap();
    let gate = Latch::new();
    h.ports.m8b.gate_next_picker(Arc::clone(&gate));

    let svc = Arc::clone(&h.service);
    let key_a = a.key.clone();
    let sid_a = h.session_id.clone();
    let task_a = tokio::spawn(async move { svc.pick_subtitle(&key_a, &sid_a).await });
    with_timeout("picker a entered", gate.entered()).await;

    let res_b = with_timeout("pick b", h.service.pick_subtitle(&b.key, &h.session_id))
        .await
        .unwrap();
    assert!(res_b.is_some());
    gate.finish();
    let res_a = with_timeout("pick a", task_a).await.unwrap().unwrap();
    assert!(res_a.is_some());

    assert_eq!(
        *h.ports.m8b.picked_windows.lock().unwrap(),
        vec!["viewer-a".to_owned(), "viewer-b".to_owned()]
    );
}

#[tokio::test]
async fn rejected_call_never_reaches_the_picker() {
    let h = Harness::with_m8b_aux().await;
    let opened = h.open("viewer-1", "v1").await.unwrap();
    let img = h.open("viewer-img", "p1").await.unwrap();

    let mut wrong_gen = opened.key.clone();
    wrong_gen.generation = 99;
    assert_eq!(
        with_timeout(
            "wrong gen",
            h.service.pick_subtitle(&wrong_gen, &h.session_id),
        )
        .await
        .unwrap_err(),
        DomainError::StaleSession
    );
    assert_eq!(
        with_timeout(
            "wrong session",
            h.service.pick_subtitle(&opened.key, "wrong-sid"),
        )
        .await
        .unwrap_err(),
        DomainError::SessionChanged
    );
    assert_eq!(
        with_timeout(
            "image session",
            h.service.pick_subtitle(&img.key, &h.session_id),
        )
        .await
        .unwrap_err(),
        DomainError::InvalidInput
    );
    assert_eq!(h.ports.m8b.pick_subtitle_calls.load(Ordering::Relaxed), 0);
}
