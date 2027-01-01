#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::disallowed_methods,
    clippy::disallowed_macros
)]
mod playback_common;

use mypikpak_core::playback::{SubtitleSource, SubtitleStart};
use mypikpak_domain::playback::{
    MediaVariant, PlaybackEvent, PlaybackEventKind, PlaybackFailure, PlaybackPhase, PlaybackState,
    SubtitleFormat, TrackKind, VariantLabel,
};
use playback_common::Harness;

fn source(id: &str) -> SubtitleSource {
    SubtitleSource {
        grant_id: id.into(),
        file_name: "AI.srt".into(),
        format: SubtitleFormat::Srt,
        text: "first".into(),
    }
}

#[tokio::test]
async fn sai_r7_the_start_claims_the_choice_once() {
    let h = Harness::new().await;
    let opened = h.open("viewer", "v1").await.unwrap();
    h.service
        .start_ai_subtitle(&opened.key, &h.session_id, source("ai1"))
        .await
        .unwrap();
    h.service
        .update_ai_subtitle(&opened.key, &h.session_id, "ai1", "second".into())
        .await
        .unwrap();
    h.service
        .update_ai_subtitle(&opened.key, &h.session_id, "ai1", "third".into())
        .await
        .unwrap();
    assert_eq!(h.ports.m8b.updated_subtitles.lock().unwrap().len(), 2);
}

#[tokio::test]
async fn sai_r7_an_update_after_another_choice_changes_nothing_on_the_screen() {
    let h = Harness::new().await;
    let opened = h.open("viewer", "v1").await.unwrap();
    h.service
        .start_ai_subtitle(&opened.key, &h.session_id, source("ai"))
        .await
        .unwrap();
    h.service
        .select_track(&opened.key, &h.session_id, TrackKind::Subtitle, None)
        .await
        .unwrap();
    h.service
        .update_ai_subtitle(&opened.key, &h.session_id, "ai", "new lines".into())
        .await
        .unwrap();
    assert_eq!(
        h.service
            .bootstrap("viewer")
            .unwrap()
            .opened
            .state
            .subtitle_track,
        None
    );
}

#[tokio::test]
async fn sai_r7_an_update_reloads_only_the_chosen_track() {
    let h = Harness::new().await;
    let opened = h.open("viewer", "v1").await.unwrap();
    h.service
        .start_ai_subtitle(&opened.key, &h.session_id, source("ai"))
        .await
        .unwrap();
    h.service
        .update_ai_subtitle(&opened.key, &h.session_id, "ai", "new".into())
        .await
        .unwrap();
    assert_eq!(
        h.ports.m8b.updated_subtitles.lock().unwrap().as_slice(),
        &[(opened.key.clone(), "ai".into(), "new".into())]
    );
    h.service
        .select_track(&opened.key, &h.session_id, TrackKind::Subtitle, None)
        .await
        .unwrap();
    h.service
        .update_ai_subtitle(&opened.key, &h.session_id, "ai", "later".into())
        .await
        .unwrap();
    assert_eq!(h.ports.m8b.updated_subtitles.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn sai_r7_back_at_the_ai_subtitle_new_lines_are_loaded_again() {
    let h = Harness::new().await;
    let opened = h.open("viewer", "v1").await.unwrap();
    h.service
        .start_ai_subtitle(&opened.key, &h.session_id, source("ai"))
        .await
        .unwrap();
    h.service
        .select_track(&opened.key, &h.session_id, TrackKind::Subtitle, None)
        .await
        .unwrap();
    h.service
        .update_ai_subtitle(&opened.key, &h.session_id, "ai", "second".into())
        .await
        .unwrap();
    assert_eq!(h.ports.m8b.updated_subtitles.lock().unwrap().len(), 0);

    h.service
        .select_track(
            &opened.key,
            &h.session_id,
            TrackKind::Subtitle,
            Some("ai".into()),
        )
        .await
        .unwrap();
    {
        let loaded = h.ports.m8b.loaded_subtitles.lock().unwrap();
        assert_eq!(loaded.len(), 2);
        assert_eq!(loaded[1].1.grant_id, "ai");
        assert_eq!(loaded[1].1.text, "second");
    }

    h.service
        .update_ai_subtitle(&opened.key, &h.session_id, "ai", "third".into())
        .await
        .unwrap();
    assert_eq!(
        h.ports.m8b.updated_subtitles.lock().unwrap().as_slice(),
        &[(opened.key.clone(), "ai".into(), "third".into())]
    );
}

#[tokio::test]
async fn sai_r7_the_ai_subtitle_survives_two_reconnects_and_a_quality_change() {
    let h = Harness::new().await;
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
    let mut opened = h.open("viewer", "v1").await.unwrap();
    h.service
        .start_ai_subtitle(&opened.key, &h.session_id, source("ai"))
        .await
        .unwrap();
    for (index, text) in ["second", "third"].into_iter().enumerate() {
        h.service
            .update_ai_subtitle(&opened.key, &h.session_id, "ai", text.into())
            .await
            .unwrap();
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
        opened = h.service.bootstrap("viewer").unwrap().opened;
        {
            let starts = h.ports.m8b.started_with.lock().unwrap();
            assert!(
                matches!(&starts.last().unwrap().1.subtitle, Some(SubtitleStart::Local(src)) if src.grant_id == "ai" && src.text == text)
            );
        }
        h.send_event(playback_common::restart_state(
            &opened.key,
            PlaybackPhase::Playing,
            opened.state.duration_ms,
        ))
        .await;
        h.send_event(playback_common::tick(
            &opened.key,
            (index as u64 + 1) * 10_000,
        ))
        .await;
    }
    let result = h
        .service
        .switch_variant(&opened.key, &h.session_id, "720p")
        .await
        .unwrap();
    assert!(!result.fell_back);
    let switches = h.ports.m8b.switched_variants.lock().unwrap();
    assert!(
        matches!(&switches.last().unwrap().1.subtitle, Some(SubtitleStart::Local(src)) if src.grant_id == "ai" && src.text == "third")
    );
}
