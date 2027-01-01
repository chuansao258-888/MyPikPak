#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::disallowed_methods,
    clippy::disallowed_macros
)]
mod playback_common;

use mypikpak_core::playback::PlaybackObserver;
use mypikpak_domain::playback::{
    MediaEntryRef, MediaVariant, PlaybackAction, PlaybackEvent, PlaybackEventKind, PlaybackFailure,
    PlaybackPhase, PlaybackState, SessionKey, VariantLabel,
};
use playback_common::{Harness, restart_state, tick};
use std::sync::{Arc, Mutex};

#[derive(Default)]
struct Observer(Mutex<Vec<(String, SessionKey, String)>>);
impl PlaybackObserver for Observer {
    fn opened(&self, key: &SessionKey, entry: &MediaEntryRef) {
        self.record("open", key, entry);
    }
    fn generation_changed(&self, key: &SessionKey, entry: &MediaEntryRef) {
        self.record("generation", key, entry);
    }
    fn position(&self, key: &SessionKey, entry: &MediaEntryRef, position: u64) {
        self.record(&format!("position:{position}"), key, entry);
    }
    fn buffering(&self, key: &SessionKey, entry: &MediaEntryRef, active: bool) {
        self.record(&format!("buffering:{active}"), key, entry);
    }
    fn closed(&self, key: &SessionKey, entry: &MediaEntryRef) {
        self.record("close", key, entry);
    }
}
impl Observer {
    fn record(&self, name: &str, key: &SessionKey, entry: &MediaEntryRef) {
        self.0
            .lock()
            .unwrap()
            .push((name.into(), key.clone(), entry.entry_id.0.clone()));
    }
    fn names(&self) -> Vec<String> {
        self.0.lock().unwrap().iter().map(|e| e.0.clone()).collect()
    }
}

#[tokio::test]
async fn sai_r5_the_observer_hears_open_step_and_close_once() {
    let observer = Arc::new(Observer::default());
    let h = Harness::with_observer(observer.clone()).await;
    let first = h.open("viewer", "v1").await.unwrap();
    let next = h
        .control(&first.key, PlaybackAction::StepNext)
        .await
        .unwrap();
    h.close(&next.key).await.unwrap();
    assert!(h.close(&next.key).await.is_err());
    let events = observer.0.lock().unwrap();
    assert_eq!(
        events
            .iter()
            .map(|e| (e.0.as_str(), e.2.as_str()))
            .collect::<Vec<_>>(),
        vec![
            ("open", "v1"),
            ("close", "v1"),
            ("open", "v2"),
            ("close", "v2")
        ]
    );
}

#[tokio::test]
async fn sai_r5_a_reconnect_and_a_quality_change_tell_the_new_generation() {
    let observer = Arc::new(Observer::default());
    let h = Harness::with_observer(observer.clone()).await;
    h.ports.m8b.set_variants(vec![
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
    ]);
    let opened = h.open("viewer", "v1").await.unwrap();
    h.send_event(PlaybackEvent {
        session: opened.key.clone(),
        kind: PlaybackEventKind::Failed,
        state: Some(PlaybackState {
            phase: PlaybackPhase::Failed(PlaybackFailure::LinkExpired),
            ..Default::default()
        }),
        position_ms: None,
        tracks: None,
        film: None,
    })
    .await;
    let current = h.service.bootstrap("viewer").unwrap().opened;
    h.send_event(restart_state(
        &current.key,
        PlaybackPhase::Playing,
        current.state.duration_ms,
    ))
    .await;
    let switched = h
        .service
        .switch_variant(&current.key, &h.session_id, "720p")
        .await
        .unwrap();
    assert!(!switched.fell_back);
    let events = observer.0.lock().unwrap();
    let generations: Vec<_> = events
        .iter()
        .filter(|e| e.0 == "generation")
        .map(|e| e.1.clone())
        .collect();
    assert_eq!(generations, vec![current.key.clone(), switched.opened.key]);
    assert!(current.key.generation > opened.key.generation);
}

#[tokio::test]
async fn sai_r5_the_position_is_told_at_most_once_a_second() {
    let observer = Arc::new(Observer::default());
    let h = Harness::with_observer(observer.clone()).await;
    let opened = h.open("viewer", "v1").await.unwrap();
    h.send_event(tick(&opened.key, 1)).await;
    h.clock.advance(999);
    h.send_event(tick(&opened.key, 2)).await;
    h.clock.advance(1);
    h.send_event(tick(&opened.key, 3)).await;
    assert_eq!(observer.names(), vec!["open", "position:1", "position:3"]);
}

#[tokio::test]
async fn sai_r9_buffering_is_told_on_a_change_only() {
    let observer = Arc::new(Observer::default());
    let h = Harness::with_observer(observer.clone()).await;
    let opened = h.open("viewer", "v1").await.unwrap();
    let buffering = PlaybackEvent {
        session: opened.key.clone(),
        kind: PlaybackEventKind::Buffering,
        state: None,
        position_ms: None,
        tracks: None,
        film: None,
    };
    h.send_event(buffering.clone()).await;
    h.send_event(buffering).await;
    h.send_event(restart_state(&opened.key, PlaybackPhase::Playing, 60000))
        .await;
    h.send_event(restart_state(&opened.key, PlaybackPhase::Playing, 60000))
        .await;
    assert_eq!(
        observer.names(),
        vec!["open", "buffering:true", "buffering:false"]
    );
}
