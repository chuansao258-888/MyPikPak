use std::sync::{Arc, Condvar, Mutex};

use mypikpak_core::playback::ports::{LocalFilmSource, LocalFolderFilm};
use mypikpak_domain::playback::{EntryId, MediaCategory, PlaybackEventKind, SubtitleAutoKind};
use tokio::sync::mpsc::UnboundedReceiver;

use super::playback_common::{Harness, with_timeout};
use super::support::{SRT, cloud, next_auto, open_with_tracks, settle, subtitle_track};

async fn next_candidates_changed(
    rx: &mut UnboundedReceiver<mypikpak_domain::playback::PlaybackEvent>,
) {
    with_timeout("subtitle candidates changed", async {
        loop {
            let event = rx.recv().await.expect("event stream");
            if matches!(event.kind, PlaybackEventKind::SubtitleCandidatesChanged) {
                return;
            }
        }
    })
    .await;
}

fn assert_no_candidates_changed(
    rx: &mut UnboundedReceiver<mypikpak_domain::playback::PlaybackEvent>,
) {
    while let Ok(event) = rx.try_recv() {
        assert!(
            !matches!(event.kind, PlaybackEventKind::SubtitleCandidatesChanged),
            "unexpected SubtitleCandidatesChanged event"
        );
    }
}

#[tokio::test(start_paused = true)]
async fn lc144_subtitle_appears_after_open_updates_and_selects() {
    let h = Harness::with_subtitle_auto().await;
    h.ports.local_film.cover(Vec::new());
    let (key, mut rx) = open_with_tracks(&h, Vec::new()).await;
    settle(100).await;
    assert!(
        h.service
            .subtitle_candidates(&key, &h.session_id)
            .await
            .unwrap()
            .groups[1]
            .items
            .is_empty()
    );

    h.ports
        .local_film
        .cover(vec![cloud("sub-late", "movie.srt")]);
    h.ports.media.set_text("sub-late", SRT);
    h.service
        .folder_changed("account-a", &[Some(EntryId("root".into()))]);

    next_candidates_changed(&mut rx).await;
    let (kind, label) = next_auto(&mut rx).await;
    assert_eq!(kind, SubtitleAutoKind::Cloud);
    assert_eq!(label, "movie.srt");
    let menu = h
        .service
        .subtitle_candidates(&key, &h.session_id)
        .await
        .unwrap();
    assert_eq!(menu.groups[1].items.len(), 1);
    assert!(menu.groups[1].items[0].selected);
}

#[tokio::test(start_paused = true)]
async fn lc144_user_choice_kept_only_list_changes() {
    let h = Harness::with_subtitle_auto().await;
    h.ports.local_film.cover(Vec::new());
    let (key, mut rx) = open_with_tracks(&h, vec![subtitle_track("1", "English", "en")]).await;
    assert_eq!(next_auto(&mut rx).await.0, SubtitleAutoKind::Embedded);

    with_timeout(
        "user pick embedded",
        h.service
            .select_subtitle_candidate(&key, &h.session_id, Some("embedded:1".into())),
    )
    .await
    .expect("user pick");

    h.ports
        .local_film
        .cover(vec![cloud("sub-exact", "movie.srt")]);
    h.ports.media.set_text("sub-exact", SRT);
    h.service
        .folder_changed("account-a", &[Some(EntryId("root".into()))]);

    next_candidates_changed(&mut rx).await;
    settle(100).await;
    assert!(h.ports.media.text_calls().is_empty());
    let menu = h
        .service
        .subtitle_candidates(&key, &h.session_id)
        .await
        .unwrap();
    assert_eq!(menu.groups[1].items.len(), 1);
    assert!(!menu.groups[1].items[0].selected);
    assert!(menu.groups[0].items[0].selected);
}

#[tokio::test(start_paused = true)]
async fn lc144_remembered_off_stays_off() {
    let h = Harness::with_subtitle_auto().await;
    h.ports.choices.set_choice("account-a", "mv", "off", "");
    h.ports.local_film.cover(Vec::new());
    let (_key, mut rx) = open_with_tracks(&h, Vec::new()).await;
    assert_eq!(next_auto(&mut rx).await.0, SubtitleAutoKind::Off);

    h.ports
        .local_film
        .cover(vec![cloud("sub-exact", "movie.srt")]);
    h.ports.media.set_text("sub-exact", SRT);
    h.service
        .folder_changed("account-a", &[Some(EntryId("root".into()))]);

    next_candidates_changed(&mut rx).await;
    settle(100).await;
    assert!(h.ports.media.text_calls().is_empty());
    let state = h.service.bootstrap("viewer-1").unwrap().opened.state;
    assert!(state.subtitle_track.is_none());
}

#[tokio::test(start_paused = true)]
async fn lc144_same_list_sends_no_event() {
    let h = Harness::with_subtitle_auto().await;
    h.ports.local_film.cover(vec![cloud("sub-1", "movie.srt")]);
    h.ports.media.set_text("sub-1", SRT);
    let (_key, mut rx) = open_with_tracks(&h, Vec::new()).await;
    next_candidates_changed(&mut rx).await;
    assert_eq!(next_auto(&mut rx).await.0, SubtitleAutoKind::Cloud);
    assert_eq!(h.ports.media.text_calls(), vec!["sub-1"]);

    h.service
        .folder_changed("account-a", &[Some(EntryId("root".into()))]);
    settle(100).await;
    assert_no_candidates_changed(&mut rx);
    assert_eq!(h.ports.media.text_calls(), vec!["sub-1"]);
}

#[tokio::test(start_paused = true)]
async fn lc144_same_step_auto_choice_not_replaced() {
    let h = Harness::with_subtitle_auto().await;
    h.ports
        .local_film
        .cover(vec![cloud("sub-a", "movie.a.srt")]);
    h.ports.media.set_text("sub-a", SRT);
    let (key, mut rx) = open_with_tracks(&h, Vec::new()).await;
    next_candidates_changed(&mut rx).await;
    let (kind, label) = next_auto(&mut rx).await;
    assert_eq!(kind, SubtitleAutoKind::Cloud);
    assert_eq!(label, "movie.a.srt");

    // A second step-6 fallback sorts earlier by name, but must not replace
    // the already-selected step-6 automatic choice.
    h.ports.local_film.cover(vec![
        cloud("sub-0", "movie.0.srt"),
        cloud("sub-a", "movie.a.srt"),
    ]);
    h.ports.media.set_text("sub-0", SRT);
    h.service
        .folder_changed("account-a", &[Some(EntryId("root".into()))]);

    next_candidates_changed(&mut rx).await;
    settle(100).await;
    assert_eq!(h.ports.media.text_calls(), vec!["sub-a"]);
    let menu = h
        .service
        .subtitle_candidates(&key, &h.session_id)
        .await
        .unwrap();
    assert_eq!(menu.groups[1].items.len(), 2);
    assert!(menu.groups[1].items[1].selected);
    assert!(!menu.groups[1].items[0].selected);
}

#[tokio::test(start_paused = true)]
async fn lc144_other_folder_change_does_nothing() {
    let h = Harness::with_subtitle_auto().await;
    h.ports.local_film.cover(Vec::new());
    let (_key, mut rx) = open_with_tracks(&h, Vec::new()).await;
    settle(100).await;
    let calls_before = h.ports.local_film.calls();

    h.ports
        .local_film
        .cover(vec![cloud("sub-other", "movie.srt")]);
    h.ports.media.set_text("sub-other", SRT);
    h.service
        .folder_changed("account-a", &[Some(EntryId("other-folder".into()))]);
    settle(100).await;
    assert_eq!(h.ports.local_film.calls(), calls_before);
    assert_no_candidates_changed(&mut rx);
    assert!(h.ports.media.text_calls().is_empty());
}

#[tokio::test(start_paused = true)]
async fn lc144_remembered_cloud_arriving_later_wins() {
    let h = Harness::with_subtitle_auto().await;
    h.ports
        .choices
        .set_choice("account-a", "mv", "cloud", "sub-rem");
    h.ports
        .local_film
        .cover(vec![cloud("sub-exact", "movie.srt")]);
    h.ports.media.set_text("sub-exact", SRT);
    let (key, mut rx) = open_with_tracks(&h, Vec::new()).await;
    next_candidates_changed(&mut rx).await;
    let (_, label) = next_auto(&mut rx).await;
    assert_eq!(label, "movie.srt");

    h.ports.local_film.cover(vec![
        cloud("sub-exact", "movie.srt"),
        cloud("sub-rem", "movie.eng.srt"),
    ]);
    h.ports.media.set_text("sub-rem", SRT);
    h.service
        .folder_changed("account-a", &[Some(EntryId("root".into()))]);

    next_candidates_changed(&mut rx).await;
    let (kind, label) = next_auto(&mut rx).await;
    assert_eq!(kind, SubtitleAutoKind::Cloud);
    assert_eq!(label, "movie.eng.srt");
    let menu = h
        .service
        .subtitle_candidates(&key, &h.session_id)
        .await
        .unwrap();
    assert_eq!(menu.groups[1].items.len(), 2);
}

struct BlockingGate {
    state: Mutex<(bool, bool)>,
    cv: Condvar,
}

impl BlockingGate {
    fn new() -> Self {
        Self {
            state: Mutex::new((false, false)),
            cv: Condvar::new(),
        }
    }

    fn park(&self) {
        let mut guard = self.state.lock().unwrap();
        guard.0 = true;
        self.cv.notify_all();
        while !guard.1 {
            guard = self.cv.wait(guard).unwrap();
        }
    }

    fn wait_entered(&self) {
        let mut guard = self.state.lock().unwrap();
        while !guard.0 {
            guard = self.cv.wait(guard).unwrap();
        }
    }

    fn release(&self) {
        let mut guard = self.state.lock().unwrap();
        guard.1 = true;
        self.cv.notify_all();
    }
}

struct GatedLocalFilmSource {
    inner: Arc<super::playback_common::LocalFilmRecorder>,
    gate: Arc<BlockingGate>,
    armed: Mutex<bool>,
}

impl LocalFilmSource for GatedLocalFilmSource {
    fn folder_film(
        &self,
        account: &str,
        parent_id: Option<&EntryId>,
        category: MediaCategory,
    ) -> Option<LocalFolderFilm> {
        let should_park = if category == MediaCategory::Text {
            let mut armed = self.armed.lock().unwrap();
            let was = *armed;
            *armed = false;
            was
        } else {
            false
        };
        if should_park {
            let snapshot = self.inner.folder_film(account, parent_id, category);
            self.gate.park();
            return snapshot;
        }
        self.inner.folder_film(account, parent_id, category)
    }
}

#[tokio::test]
async fn lc144_change_during_first_run_keeps_new_list() {
    let local_inner = Arc::new(super::playback_common::LocalFilmRecorder::default());
    local_inner.cover(vec![cloud("sub-old", "movie.eng.srt")]);
    let gate = Arc::new(BlockingGate::new());
    let gated = Arc::new(GatedLocalFilmSource {
        inner: Arc::clone(&local_inner),
        gate: Arc::clone(&gate),
        armed: Mutex::new(true),
    });

    let h = Harness::with_subtitle_auto_and_local_film(gated).await;
    h.ports.media.set_text("sub-old", SRT);
    h.ports.media.set_text("sub-new", SRT);

    let (key, mut rx) = open_with_tracks(&h, Vec::new()).await;
    tokio::task::spawn_blocking({
        let gate = Arc::clone(&gate);
        move || gate.wait_entered()
    })
    .await
    .unwrap();

    // Update the folder while the first run is still blocked inside folder_film
    // with the old snapshot.
    local_inner.cover(vec![cloud("sub-new", "movie.srt")]);
    h.service
        .folder_changed("account-a", &[Some(EntryId("root".into()))]);
    next_candidates_changed(&mut rx).await;
    let (kind, label) = next_auto(&mut rx).await;
    assert_eq!(kind, SubtitleAutoKind::Cloud);
    assert_eq!(label, "movie.srt");

    // Now release the first run; its older snapshot must NOT overwrite the new list.
    gate.release();
    settle(150).await;

    let menu = h
        .service
        .subtitle_candidates(&key, &h.session_id)
        .await
        .unwrap();
    let labels: Vec<&str> = menu.groups[1]
        .items
        .iter()
        .map(|item| item.label.as_str())
        .collect();
    assert_eq!(labels, vec!["movie.srt"]);
    assert_eq!(h.ports.media.text_calls(), vec!["sub-new"]);
}

/// The provider named the subtitles while the index did not know the folder: a change there takes nothing away.
#[tokio::test(start_paused = true)]
async fn lc144_unknown_folder_keeps_the_list_of_the_provider() {
    let h = Harness::with_subtitle_auto().await;
    h.ports
        .entries
        .lock()
        .unwrap()
        .push(cloud("sub-1", "movie.srt"));
    h.ports.media.set_text("sub-1", SRT);
    let (key, mut rx) = open_with_tracks(&h, Vec::new()).await;
    assert_eq!(next_auto(&mut rx).await.0, SubtitleAutoKind::Cloud);
    settle(100).await;
    assert_no_candidates_changed(&mut rx);
    let asked = h.ports.local_film.calls();

    h.service
        .folder_changed("account-a", &[Some(EntryId("root".into()))]);
    settle(100).await;

    assert!(h.ports.local_film.calls() > asked, "the index was asked");
    assert_no_candidates_changed(&mut rx);
    let menu = h
        .service
        .subtitle_candidates(&key, &h.session_id)
        .await
        .unwrap();
    assert_eq!(menu.groups[1].items.len(), 1);
}
