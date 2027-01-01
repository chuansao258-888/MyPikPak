#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::disallowed_methods,
    clippy::disallowed_macros
)]
mod playback_common;

use std::sync::{Arc, Mutex};

use mypikpak_core::playback::{
    AI_SUBTITLE_LABEL, AiSubtitleSource, PinFuture, SubtitleSource, SubtitleStart,
};
use mypikpak_domain::{
    error::DomainError,
    playback::{
        EntryId, MediaCategory, MediaVariant, PlaybackEvent, PlaybackEventKind, PlaybackFailure,
        PlaybackPhase, PlaybackState, SubtitleCandidates, SubtitleFormat, TrackKind, VariantLabel,
    },
};
use playback_common::{Harness, Latch, entry};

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

const ACCOUNT: &str = "account-a";
const LINES: &str = "1\n00:00:00,000 --> 00:00:01,000\nhello\n";
const NEWER: &str = "1\n00:00:00,000 --> 00:00:01,000\nnewer\n";

struct Lines {
    text: Mutex<Option<String>>,
    gate: Mutex<Option<Arc<Latch>>>,
}

impl Lines {
    fn with(text: Option<&str>) -> Arc<Self> {
        Arc::new(Self {
            text: Mutex::new(text.map(str::to_owned)),
            gate: Mutex::new(None),
        })
    }

    fn set(&self, text: Option<&str>) {
        *self.text.lock().unwrap() = text.map(str::to_owned);
    }
}

impl AiSubtitleSource for Lines {
    fn newest_lines<'a>(
        &'a self,
        _: &'a str,
        _: &'a EntryId,
    ) -> PinFuture<'a, Result<Option<String>, DomainError>> {
        let gate = self.gate.lock().unwrap().clone();
        let text = self.text.lock().unwrap().clone();
        Box::pin(async move {
            if let Some(gate) = gate {
                gate.park().await;
            }
            Ok(text)
        })
    }
}

fn ai_items(list: &SubtitleCandidates) -> Vec<&mypikpak_domain::playback::SubtitleMenuItem> {
    list.groups
        .iter()
        .flat_map(|group| group.items.iter())
        .filter(|item| item.label == AI_SUBTITLE_LABEL)
        .collect()
}

async fn listed(h: &Harness, key: &mypikpak_domain::playback::SessionKey) -> SubtitleCandidates {
    h.service
        .subtitle_candidates(key, &h.session_id)
        .await
        .unwrap()
}

#[tokio::test]
async fn sai_r7_the_list_has_one_ai_entry_while_lines_exist() {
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
    let lines = Lines::with(Some(LINES));
    h.service.set_ai_subtitles(lines.clone());
    let mut opened = h.open("viewer", "v1").await.unwrap();
    let first = listed(&h, &opened.key).await;
    assert_eq!(ai_items(&first).len(), 1);
    assert!(
        ai_items(&first)[0]
            .candidate_id
            .starts_with("local:ai-sub-")
    );

    h.service
        .start_ai_subtitle(&opened.key, &h.session_id, source("ai"))
        .await
        .unwrap();
    h.service
        .update_ai_subtitle(&opened.key, &h.session_id, "ai", NEWER.into())
        .await
        .unwrap();
    assert_eq!(ai_items(&listed(&h, &opened.key).await).len(), 1);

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
    assert_eq!(ai_items(&listed(&h, &opened.key).await).len(), 1);

    h.send_event(playback_common::restart_state(
        &opened.key,
        PlaybackPhase::Playing,
        opened.state.duration_ms,
    ))
    .await;
    let switched = h
        .service
        .switch_variant(&opened.key, &h.session_id, "720p")
        .await
        .unwrap();
    assert!(!switched.fell_back);
    assert_eq!(ai_items(&listed(&h, &switched.opened.key).await).len(), 1);
}

#[tokio::test]
async fn sai_r7_the_entry_works_after_opening_again() {
    let h = Harness::new().await;
    let lines = Lines::with(Some(LINES));
    h.service.set_ai_subtitles(lines.clone());
    let opened = h.open("viewer", "v1").await.unwrap();
    h.close(&opened.key).await.unwrap();

    lines.set(Some(NEWER));
    let opened = h.open("viewer", "v1").await.unwrap();
    let list = listed(&h, &opened.key).await;
    let item = ai_items(&list);
    assert_eq!(item.len(), 1);
    h.service
        .select_subtitle_candidate(
            &opened.key,
            &h.session_id,
            Some(item[0].candidate_id.clone()),
        )
        .await
        .unwrap();
    let loaded = h.ports.m8b.loaded_subtitles.lock().unwrap();
    assert_eq!(loaded.last().unwrap().1.text, NEWER);
    assert_eq!(loaded.last().unwrap().1.file_name, AI_SUBTITLE_LABEL);
}

#[tokio::test]
async fn sai_r7_a_video_without_lines_has_no_entry() {
    let h = Harness::new().await;
    h.service.set_ai_subtitles(Lines::with(None));
    let opened = h.open("viewer", "v1").await.unwrap();
    assert!(ai_items(&listed(&h, &opened.key).await).is_empty());
}

#[tokio::test]
async fn sai_r7_the_entry_is_there_for_a_share_before_the_upload() {
    let h = Harness::new().await;
    h.ports.entries.lock().unwrap().push(entry(
        "shared:handle:file",
        MediaCategory::Video,
        Some("root"),
    ));
    h.service.set_ai_subtitles(Lines::with(Some(LINES)));
    let opened = h.open("viewer", "shared:handle:file").await.unwrap();
    assert_eq!(ai_items(&listed(&h, &opened.key).await).len(), 1);
}

#[tokio::test]
async fn sai_r7_the_stored_run_is_read_after_the_open() {
    let h = Harness::new().await;
    let lines = Lines::with(Some(LINES));
    let gate = Latch::new();
    *lines.gate.lock().unwrap() = Some(gate.clone());
    h.service.set_ai_subtitles(lines);
    let opened = tokio::time::timeout(
        std::time::Duration::from_secs(2),
        h.service
            .open(&h.session_id, "viewer", EntryId("v1".into())),
    )
    .await
    .expect("open waited for the stored run")
    .unwrap();
    assert_eq!(opened.state.phase, PlaybackPhase::Loading);
    gate.release.add_permits(1);
}

#[tokio::test]
async fn sai_r6_after_the_upload_the_file_is_the_remembered_choice() {
    let h = Harness::with_subtitle_auto().await;
    h.service.set_ai_subtitles(Lines::with(Some(LINES)));
    let opened = h.open("viewer", "v1").await.unwrap();
    let list = listed(&h, &opened.key).await;
    let item = ai_items(&list);
    h.service
        .select_subtitle_candidate(
            &opened.key,
            &h.session_id,
            Some(item[0].candidate_id.clone()),
        )
        .await
        .unwrap();
    h.service
        .remember_ai_upload(ACCOUNT, &EntryId("v1".into()), &EntryId("file-zh".into()))
        .await;
    let stored = h
        .ports
        .choices
        .choices
        .lock()
        .unwrap()
        .get(&(ACCOUNT.into(), "v1".into()))
        .cloned()
        .unwrap();
    assert_eq!(stored.kind, "cloud");
    assert_eq!(stored.key, "file-zh");
}

#[tokio::test]
async fn sai_r6_another_choice_is_kept_after_the_upload() {
    let h = Harness::with_subtitle_auto().await;
    h.service.set_ai_subtitles(Lines::with(Some(LINES)));
    let opened = h.open("viewer", "v1").await.unwrap();
    let list = listed(&h, &opened.key).await;
    let item = ai_items(&list);
    h.service
        .select_subtitle_candidate(
            &opened.key,
            &h.session_id,
            Some(item[0].candidate_id.clone()),
        )
        .await
        .unwrap();
    h.ports.choices.set_choice(ACCOUNT, "v1", "off", "");
    h.service
        .select_subtitle_candidate(&opened.key, &h.session_id, None)
        .await
        .unwrap();
    h.service
        .remember_ai_upload(ACCOUNT, &EntryId("v1".into()), &EntryId("file-zh".into()))
        .await;
    let stored = h
        .ports
        .choices
        .choices
        .lock()
        .unwrap()
        .get(&(ACCOUNT.into(), "v1".into()))
        .cloned()
        .unwrap();
    assert_eq!(stored.kind, "off");
}

#[tokio::test]
async fn sai_r6_the_upload_after_close_remembers_the_file_if_ai_was_chosen() {
    let h = Harness::with_subtitle_auto().await;
    h.service.set_ai_subtitles(Lines::with(Some(LINES)));
    let opened = h.open("viewer", "v1").await.unwrap();
    let list = listed(&h, &opened.key).await;
    let item = ai_items(&list);
    h.service
        .select_subtitle_candidate(
            &opened.key,
            &h.session_id,
            Some(item[0].candidate_id.clone()),
        )
        .await
        .unwrap();
    h.close(&opened.key).await.unwrap();
    h.service
        .remember_ai_upload(ACCOUNT, &EntryId("v1".into()), &EntryId("file-zh".into()))
        .await;
    let stored = h
        .ports
        .choices
        .choices
        .lock()
        .unwrap()
        .get(&(ACCOUNT.into(), "v1".into()))
        .cloned()
        .unwrap();
    assert_eq!(stored.kind, "cloud");
    assert_eq!(stored.key, "file-zh");
}

#[tokio::test]
async fn sai_r6_off_before_close_stays_after_the_upload() {
    let h = Harness::with_subtitle_auto().await;
    h.service.set_ai_subtitles(Lines::with(Some(LINES)));
    let opened = h.open("viewer", "v1").await.unwrap();
    let list = listed(&h, &opened.key).await;
    let item = ai_items(&list);
    h.service
        .select_subtitle_candidate(
            &opened.key,
            &h.session_id,
            Some(item[0].candidate_id.clone()),
        )
        .await
        .unwrap();
    h.service
        .select_subtitle_candidate(&opened.key, &h.session_id, None)
        .await
        .unwrap();
    h.close(&opened.key).await.unwrap();
    h.service
        .remember_ai_upload(ACCOUNT, &EntryId("v1".into()), &EntryId("file-zh".into()))
        .await;
    let stored = h
        .ports
        .choices
        .choices
        .lock()
        .unwrap()
        .get(&(ACCOUNT.into(), "v1".into()))
        .cloned()
        .unwrap();
    assert_eq!(stored.kind, "off");
}

fn stored_choice(h: &Harness, entry: &str) -> mypikpak_core::playback::RememberedSubtitleChoice {
    h.ports
        .choices
        .choices
        .lock()
        .unwrap()
        .get(&(ACCOUNT.into(), entry.into()))
        .cloned()
        .unwrap()
}

async fn wait_loaded(h: &Harness, count: usize) {
    tokio::time::timeout(std::time::Duration::from_secs(2), async {
        loop {
            if h.ports.m8b.loaded_subtitles.lock().unwrap().len() >= count {
                return;
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("subtitle attach");
}

#[tokio::test]
async fn sai_r6_a_choice_made_before_closing_is_kept_after_the_upload() {
    let h = Harness::with_subtitle_auto().await;
    h.service.set_ai_subtitles(Lines::with(Some(LINES)));
    let opened = h.open("viewer", "v1").await.unwrap();
    h.service
        .claim_ai_subtitle(&opened.key, &h.session_id)
        .await
        .unwrap();
    h.service
        .select_subtitle_candidate(&opened.key, &h.session_id, None)
        .await
        .unwrap();
    h.close(&opened.key).await.unwrap();
    h.service
        .remember_ai_upload(ACCOUNT, &EntryId("v1".into()), &EntryId("file-zh".into()))
        .await;
    let stored = stored_choice(&h, "v1");
    assert_eq!(stored.kind, "off");
}

#[tokio::test]
async fn sai_r6_a_closed_player_remembers_the_file_while_ai_was_chosen() {
    let h = Harness::with_subtitle_auto().await;
    h.service.set_ai_subtitles(Lines::with(Some(LINES)));
    let opened = h.open("viewer", "v1").await.unwrap();
    h.service
        .claim_ai_subtitle(&opened.key, &h.session_id)
        .await
        .unwrap();
    assert_eq!(stored_choice(&h, "v1").kind, "ai");
    h.close(&opened.key).await.unwrap();
    h.service
        .remember_ai_upload(ACCOUNT, &EntryId("v1".into()), &EntryId("file-zh".into()))
        .await;
    let stored = stored_choice(&h, "v1");
    assert_eq!(stored.kind, "cloud");
    assert_eq!(stored.key, "file-zh");
}

#[tokio::test]
async fn sai_r7_a_remembered_ai_choice_comes_back_at_the_next_opening() {
    let h = Harness::with_subtitle_auto().await;
    h.service.set_ai_subtitles(Lines::with(Some(LINES)));
    let opened = h.open("viewer", "v1").await.unwrap();
    let list = listed(&h, &opened.key).await;
    let item = ai_items(&list);
    h.service
        .select_subtitle_candidate(
            &opened.key,
            &h.session_id,
            Some(item[0].candidate_id.clone()),
        )
        .await
        .unwrap();
    assert_eq!(stored_choice(&h, "v1").kind, "ai");
    h.close(&opened.key).await.unwrap();
    let before = h.ports.m8b.loaded_subtitles.lock().unwrap().len();
    let opened = h.open("viewer", "v1").await.unwrap();
    assert_eq!(
        h.ports.m8b.loaded_subtitles.lock().unwrap().len(),
        before,
        "remembered AI must wait for the first frame"
    );
    h.send_event(playback_common::restart_state(
        &opened.key,
        PlaybackPhase::Playing,
        opened.state.duration_ms,
    ))
    .await;
    wait_loaded(&h, before + 1).await;
    let loaded = h.ports.m8b.loaded_subtitles.lock().unwrap();
    assert_eq!(loaded.last().unwrap().1.text, LINES);
    assert_eq!(loaded.last().unwrap().1.file_name, AI_SUBTITLE_LABEL);
}

struct LateThenEmpty {
    first: Mutex<Option<String>>,
    gate: Arc<Latch>,
    calls: std::sync::atomic::AtomicUsize,
    finished: std::sync::atomic::AtomicUsize,
}

impl AiSubtitleSource for LateThenEmpty {
    fn newest_lines<'a>(
        &'a self,
        _: &'a str,
        _: &'a EntryId,
    ) -> PinFuture<'a, Result<Option<String>, DomainError>> {
        let call = self.calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let gate = self.gate.clone();
        let first = self.first.lock().unwrap().clone();
        Box::pin(async move {
            if call == 0 {
                gate.park().await;
                self.finished
                    .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                return Ok(first);
            }
            Ok(None)
        })
    }
}

#[tokio::test]
async fn sai_r7_a_late_read_does_not_replace_newer_lines() {
    let h = Harness::new().await;
    let gate = Latch::new();
    let lines = Arc::new(LateThenEmpty {
        first: Mutex::new(Some(LINES.into())),
        gate: gate.clone(),
        calls: std::sync::atomic::AtomicUsize::new(0),
        finished: std::sync::atomic::AtomicUsize::new(0),
    });
    h.service.set_ai_subtitles(lines.clone());
    let opened = h.open("viewer", "v1").await.unwrap();
    tokio::time::timeout(std::time::Duration::from_secs(2), gate.entered())
        .await
        .expect("prefetch parked");
    h.service
        .start_ai_subtitle(
            &opened.key,
            &h.session_id,
            SubtitleSource {
                grant_id: "ai".into(),
                file_name: AI_SUBTITLE_LABEL.into(),
                format: SubtitleFormat::Srt,
                text: NEWER.into(),
            },
        )
        .await
        .unwrap();
    gate.release.add_permits(1);
    tokio::time::timeout(std::time::Duration::from_secs(2), async {
        loop {
            if lines.finished.load(std::sync::atomic::Ordering::SeqCst) >= 1 {
                return;
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("late store read");
    let list = listed(&h, &opened.key).await;
    let item = ai_items(&list);
    h.service
        .select_subtitle_candidate(
            &opened.key,
            &h.session_id,
            Some(item[0].candidate_id.clone()),
        )
        .await
        .unwrap();
    let loaded = h.ports.m8b.loaded_subtitles.lock().unwrap();
    assert_eq!(loaded.last().unwrap().1.text, NEWER);
}
