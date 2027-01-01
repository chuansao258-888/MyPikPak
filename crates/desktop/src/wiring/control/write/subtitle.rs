//! CLI `subtitle` command (phase C4, CLI-R18): starts or joins an AI subtitle
//! run without opening a player window. Never downloads missing components,
//! never ignores a low battery, and never claims a player session.

use std::sync::Arc;

use mypikpak_core::{
    drive::{
        DriveService,
        resolve::{ResolveError, ResolvedPath},
    },
    playback::subtitle_ai::{
        LanguageCode, RunSnapshot, RunState, StartOutcome, StartRequest, SubtitleAiService,
        can_listen_to, can_translate_into,
    },
    search::SearchService,
};
use mypikpak_domain::{
    control::{
        ControlData, ControlError, ControlErrorCode, ControlOutcome, ControlRequest, ControlRow,
        ControlWait, ItemRow,
    },
    drive::{DriveEntryDetail, EntryCategory, EntryId, EntryKind},
    error::DomainError,
};
use tokio::sync::watch;

use super::super::{
    areas::Call,
    errors::{fixed_error, map_domain_error, to_control_error},
    read::{BoxFuture, EventSink, emit_rows_in_chunks, resolve_error_to_control},
};
use crate::wiring::AppState;

/// Narrow service surface for the CLI `subtitle` command.
pub trait SubtitleContext: Send + Sync {
    /// Resolves the target video using live listings (CLI-R9).
    // reuse-ignore: live CLI path resolve for subtitle target video
    fn resolve_for_write<'a>(
        &'a self,
        session_id: &'a str,
        address: &'a str,
    ) -> BoxFuture<'a, Result<ResolvedPath, ResolveError>>;

    /// Reads entry detail to determine the video's parent folder.
    // reuse-ignore: entry detail lookup to place the generated subtitle beside the video
    fn get_entry<'a>(
        &'a self,
        session_id: &'a str,
        id: &'a EntryId,
    ) -> BoxFuture<'a, Result<DriveEntryDetail, DomainError>>;

    /// Subscribes to live AI subtitle run snapshots.
    // reuse-ignore: SubtitleAiService::watch subscription for CLI Done/Follow waiting
    fn watch(&self) -> watch::Receiver<Vec<RunSnapshot>>;

    /// Waits for the first component check (L14); returns `true` when known.
    // reuse-ignore: CLI waits for the first look of parts before SubtitleAiService::start
    fn wait_for_parts_look(&self) -> BoxFuture<'_, bool> {
        Box::pin(async { true })
    }

    /// Starts (or joins) an AI subtitle run without claiming a player session.
    // reuse-ignore: SubtitleAiService::start adapter for the CLI subtitle area
    fn start<'a>(
        &'a self,
        session_id: &'a str,
        request: StartRequest,
    ) -> BoxFuture<'a, Result<StartOutcome, DomainError>>;
}

/// `AppState` adapter for the CLI `subtitle` command.
pub struct AppSubtitle {
    drive: Arc<DriveService>,
    search: Arc<SearchService>,
    service: Arc<SubtitleAiService>,
}

impl AppSubtitle {
    // reuse-ignore: builds the subtitle area adapter from AppState Arcs once at pipe start
    pub fn from_state(state: &AppState) -> Self {
        Self {
            drive: Arc::clone(&state.drive),
            search: Arc::clone(&state.search),
            service: Arc::clone(&state.subtitle_ai.service),
        }
    }
}

impl SubtitleContext for AppSubtitle {
    fn resolve_for_write<'a>(
        &'a self,
        session_id: &'a str,
        address: &'a str,
    ) -> BoxFuture<'a, Result<ResolvedPath, ResolveError>> {
        super::common::resolve_for_write(&self.drive, &self.search, session_id, address)
    }

    fn get_entry<'a>(
        &'a self,
        sid: &'a str,
        id: &'a EntryId,
    ) -> super::common::EntryDetailFuture<'a> {
        Box::pin(async move { self.drive.get_entry(sid, id).await })
    }

    fn watch(&self) -> watch::Receiver<Vec<RunSnapshot>> {
        self.service.watch()
    }

    fn wait_for_parts_look(&self) -> BoxFuture<'_, bool> {
        let mut parts = self.service.parts_watch();
        Box::pin(async move {
            let waited = tokio::time::timeout(
                crate::limits::CONTROL_SUBTITLE_PARTS_WAIT,
                parts.wait_for(|list| !list.is_empty()),
            )
            .await;
            waited.is_ok()
        })
    }

    fn start<'a>(
        &'a self,
        session_id: &'a str,
        request: StartRequest,
    ) -> BoxFuture<'a, Result<StartOutcome, DomainError>> {
        Box::pin(async move { self.service.start(session_id, request).await })
    }
}

/// Executes `ControlRequest::Subtitle`. Any other variant returns `UnknownRequest`.
// reuse-ignore: area entry point matching ControlRequest::Subtitle
pub async fn run(
    ctx: &dyn SubtitleContext,
    call: &Call<'_>,
    request: &ControlRequest,
    sink: &mut dyn EventSink,
) -> (ControlOutcome, u64) {
    let ControlRequest::Subtitle {
        write,
        video,
        to_lang,
        from_lang,
        wait,
    } = request
    else {
        return (
            ControlOutcome::Error(fixed_error(ControlErrorCode::UnknownRequest)),
            0,
        );
    };

    let target = match LanguageCode::parse(to_lang) {
        Ok(code) if can_translate_into(code.as_str()) => code,
        _ => {
            return (
                ControlOutcome::Error(ControlError::new(
                    ControlErrorCode::Usage,
                    "This target language is not supported for AI subtitles.",
                    "Choose a supported target language (zh, zh-Hant, yue, en, ja, ko).",
                )),
                0,
            );
        }
    };

    let source = match from_lang.as_deref() {
        None => None,
        Some(raw) => match LanguageCode::parse(raw) {
            Ok(code) if can_listen_to(code.as_str()) => Some(code),
            _ => return (ControlOutcome::Error(invalid_from_lang_error()), 0),
        },
    };

    let resolved = match ctx.resolve_for_write(call.session_id, video).await {
        Ok(resolved) => resolved,
        Err(error) => return (ControlOutcome::Error(resolve_error_to_control(error)), 0),
    };
    let entry = match resolved {
        ResolvedPath::Entry(entry) => entry,
        ResolvedPath::Root => return (ControlOutcome::Error(not_a_video_error()), 0),
    };
    if entry.kind != EntryKind::File || entry.category != EntryCategory::Video {
        return (ControlOutcome::Error(not_a_video_error()), 0);
    }

    let detail = match ctx.get_entry(call.session_id, &entry.id).await {
        Ok(detail) => detail,
        Err(error) => return (ControlOutcome::Error(to_control_error(error)), 0),
    };
    if detail.entry.kind != EntryKind::File || detail.entry.category != EntryCategory::Video {
        return (ControlOutcome::Error(not_a_video_error()), 0);
    }

    // CLI-R8: dry runs resolve and validate, then report without starting a run.
    if write.dry_run {
        let row = ControlRow::Item(ItemRow {
            item: video.clone(),
            code: None,
            message: Some(format!("would start AI subtitles ({})", target.as_str())),
        });
        let sent = emit_rows_in_chunks(vec![row], sink).await;
        return (
            ControlOutcome::Data(ControlData::Written {
                rows: sent,
                dry_run: true,
            }),
            sent,
        );
    }

    let mut rx = ctx.watch();
    let existing = rx
        .borrow()
        .iter()
        .find(|run| {
            run.key.account == call.account_scope
                && run.key.entry == detail.entry.id
                && run.key.target == target
                && (source.is_none() || run.source == source)
                && is_under_way(run.state)
        })
        .cloned();

    let snapshot = if let Some(active) = existing {
        active
    } else {
        let parent = crate::wiring::control::paths::detail_parent_id(&detail);
        let shared = detail.entry.id.is_shared();
        let start_request = StartRequest {
            entry: detail.entry.id,
            target,
            source,
            audio_track: None,
            position_ms: 0,
            duration_ms: 0,
            video_name: detail.entry.name,
            parent,
            shared,
            from_player: false,
            ignore_battery: false,
        };
        if !ctx.wait_for_parts_look().await {
            return (
                ControlOutcome::Error(ControlError::new(
                    ControlErrorCode::Failed,
                    "AI subtitle components are still being checked.",
                    "Wait a moment and run the command again.",
                )),
                0,
            );
        }
        match ctx.start(call.session_id, start_request).await {
            Ok(StartOutcome::Started(snapshot)) => snapshot,
            Ok(StartOutcome::PartsMissing) => {
                return (
                    ControlOutcome::Error(ControlError::new(
                        ControlErrorCode::Failed,
                        "AI subtitle components are not downloaded yet.",
                        "Start AI subtitles once in the player to download them.",
                    )),
                    0,
                );
            }
            Ok(StartOutcome::LowBattery) => {
                return (
                    ControlOutcome::Error(ControlError::new(
                        ControlErrorCode::Failed,
                        "Battery is too low to start AI subtitles.",
                        "Connect power or charge the battery and try again.",
                    )),
                    0,
                );
            }
            Err(error) => return (ControlOutcome::Error(to_control_error(error)), 0),
        }
    };

    let mut sent = 0u64;
    if *wait != ControlWait::Done {
        let initial_row = ControlRow::Item(snapshot_to_row(video, &snapshot));
        sent = emit_rows_in_chunks(vec![initial_row], sink).await;
        if sent == 0 || *wait == ControlWait::Queued {
            return (
                ControlOutcome::Data(ControlData::Written {
                    rows: sent,
                    dry_run: false,
                }),
                sent,
            );
        }
    }

    let request_id = snapshot.request_id.clone();
    let mut last = snapshot;
    loop {
        let maybe_current = {
            rx.borrow_and_update()
                .iter()
                .find(|run| run.request_id == request_id)
                .cloned()
        };
        if let Some(current) = maybe_current
            && current != last
        {
            last = current;
            if *wait == ControlWait::Follow
                && !sink
                    .send_changed(ControlRow::Item(snapshot_to_row(video, &last)))
                    .await
            {
                return (
                    ControlOutcome::Data(ControlData::Written {
                        rows: sent,
                        dry_run: false,
                    }),
                    sent,
                );
            }
        }
        if is_terminal(last.state) {
            break;
        }
        tokio::select! {
            _ = sink.closed() => {
                return (
                    ControlOutcome::Data(ControlData::Written {
                        rows: sent,
                        dry_run: false,
                    }),
                    sent,
                );
            }
            changed = rx.changed() => {
                if changed.is_err() {
                    break;
                }
            }
        }
    }

    if *wait == ControlWait::Done {
        sent =
            emit_rows_in_chunks(vec![ControlRow::Item(snapshot_to_row(video, &last))], sink).await;
    }

    match last.state {
        RunState::Done => (
            ControlOutcome::Data(ControlData::Written {
                rows: sent,
                dry_run: false,
            }),
            sent,
        ),
        RunState::Stopped => (
            ControlOutcome::Error(ControlError::new(
                ControlErrorCode::Failed,
                "The AI subtitle run was stopped.",
                "Run the command again to resume from the saved lines.",
            )),
            sent,
        ),
        RunState::UploadFailed => (
            ControlOutcome::Error(ControlError::new(
                ControlErrorCode::Failed,
                "AI subtitles were generated, but uploading the file failed.",
                "Open the player to retry the upload.",
            )),
            sent,
        ),
        RunState::Failed(error) => (ControlOutcome::Error(to_control_error(error)), sent),
        RunState::Waiting | RunState::Listening | RunState::Translating | RunState::Uploading => (
            ControlOutcome::Error(ControlError::new(
                ControlErrorCode::Failed,
                "The AI subtitle status stream ended before the run finished.",
                "Open the player to check the run status.",
            )),
            sent,
        ),
    }
}

fn not_a_video_error() -> ControlError {
    ControlError::new(
        ControlErrorCode::Usage,
        "The target item is not a video.",
        "Pass the path or id:<id> of a video file.",
    )
}

fn invalid_from_lang_error() -> ControlError {
    ControlError::new(
        ControlErrorCode::Usage,
        "The spoken language value is not valid.",
        "Pass a language code such as ja, en or zh, or leave --from-lang out to detect it.",
    )
}

fn is_under_way(state: RunState) -> bool {
    matches!(
        state,
        RunState::Waiting | RunState::Listening | RunState::Translating | RunState::Uploading
    )
}

fn is_terminal(state: RunState) -> bool {
    matches!(
        state,
        RunState::Done | RunState::Stopped | RunState::UploadFailed | RunState::Failed(_)
    )
}

fn snapshot_to_row(video: &str, snapshot: &RunSnapshot) -> ItemRow {
    let code = match snapshot.state {
        RunState::Stopped | RunState::UploadFailed => Some(ControlErrorCode::Failed),
        RunState::Failed(error) => Some(map_domain_error(error)),
        RunState::Waiting
        | RunState::Listening
        | RunState::Translating
        | RunState::Uploading
        | RunState::Done => None,
    };
    let message = match (snapshot.state, snapshot.file_name.as_deref()) {
        (RunState::Done, Some(file_name)) => format!("done: {file_name}"),
        (RunState::Done, None) => "done".to_owned(),
        (RunState::Waiting, _) => "waiting".to_owned(),
        (RunState::Listening, _) => "listening".to_owned(),
        (RunState::Translating, _) => "translating".to_owned(),
        (RunState::Stopped, _) => "stopped".to_owned(),
        (RunState::Uploading, _) => "uploading".to_owned(),
        (RunState::UploadFailed, _) => "upload_failed".to_owned(),
        (RunState::Failed(_), _) => "failed".to_owned(),
    };
    ItemRow {
        item: video.to_owned(),
        code,
        message: Some(message),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use std::sync::Mutex;

    use mypikpak_core::playback::subtitle_ai::{Progress, RunKey};
    use mypikpak_domain::{
        control::ControlWrite,
        drive::{DriveAncestor, DriveEntry},
    };

    use super::*;

    struct FakeSubtitle {
        entry: DriveEntry,
        parent: Option<EntryId>,
        watch_tx: watch::Sender<Vec<RunSnapshot>>,
        start_outcome: StartOutcome,
        started: Mutex<Vec<StartRequest>>,
    }

    impl FakeSubtitle {
        fn new(
            entry: DriveEntry,
            parent: Option<EntryId>,
            initial: Vec<RunSnapshot>,
            start_outcome: StartOutcome,
        ) -> Self {
            Self {
                entry,
                parent,
                watch_tx: watch::Sender::new(initial),
                start_outcome,
                started: Mutex::new(Vec::new()),
            }
        }
    }

    impl SubtitleContext for FakeSubtitle {
        fn resolve_for_write<'a>(
            &'a self,
            _session_id: &'a str,
            _address: &'a str,
        ) -> BoxFuture<'a, Result<ResolvedPath, ResolveError>> {
            let entry = self.entry.clone();
            Box::pin(async move { Ok(ResolvedPath::Entry(entry)) })
        }

        fn get_entry<'a>(
            &'a self,
            _session_id: &'a str,
            _id: &'a EntryId,
        ) -> BoxFuture<'a, Result<DriveEntryDetail, DomainError>> {
            let entry = self.entry.clone();
            let location_path = self
                .parent
                .clone()
                .map(|id| {
                    vec![DriveAncestor {
                        id: Some(id),
                        name: "Videos".into(),
                    }]
                })
                .unwrap_or_default();
            Box::pin(async move {
                Ok(DriveEntryDetail {
                    entry,
                    location_path,
                    created_at: None,
                    folder_stats: None,
                    add_source: None,
                    source_link: None,
                })
            })
        }

        fn watch(&self) -> watch::Receiver<Vec<RunSnapshot>> {
            self.watch_tx.subscribe()
        }

        fn start<'a>(
            &'a self,
            _session_id: &'a str,
            request: StartRequest,
        ) -> BoxFuture<'a, Result<StartOutcome, DomainError>> {
            self.started.lock().unwrap().push(request);
            let outcome = self.start_outcome.clone();
            Box::pin(async move { Ok(outcome) })
        }
    }

    #[derive(Default)]
    struct RecordingSink {
        rows: Vec<ControlRow>,
        changed: Vec<ControlRow>,
    }

    impl EventSink for RecordingSink {
        fn send_rows(&mut self, rows: Vec<ControlRow>) -> BoxFuture<'_, bool> {
            self.rows.extend(rows);
            Box::pin(async { true })
        }

        fn send_changed(&mut self, row: ControlRow) -> BoxFuture<'_, bool> {
            self.changed.push(row);
            Box::pin(async { true })
        }
    }

    fn video_entry(id: &str, name: &str) -> DriveEntry {
        super::super::common::test_file_entry(id, name, EntryCategory::Video, Some(1_024))
    }

    fn run_snapshot(
        request_id: &str,
        account: &str,
        entry: &str,
        target: &str,
        state: RunState,
        file_name: Option<&str>,
    ) -> RunSnapshot {
        RunSnapshot {
            request_id: request_id.into(),
            key: RunKey {
                account: account.into(),
                entry: EntryId(entry.into()),
                target: LanguageCode::parse(target).unwrap(),
            },
            source: None,
            state,
            progress: Progress::default(),
            line_count: 0,
            file_name: file_name.map(str::to_owned),
        }
    }

    fn call() -> Call<'static> {
        Call {
            session_id: "sess-1",
            account_scope: "acc-1",
        }
    }

    fn subtitle_request(dry_run: bool, wait: ControlWait) -> ControlRequest {
        ControlRequest::Subtitle {
            write: ControlWrite {
                request_id: "req-1".into(),
                dry_run,
            },
            video: "/Videos/film.mp4".into(),
            to_lang: "zh".into(),
            from_lang: None,
            wait,
        }
    }

    #[tokio::test]
    async fn cli_r18_a_subtitle_without_its_parts_downloads_nothing() {
        let ctx = FakeSubtitle::new(
            video_entry("v1", "film.mp4"),
            Some(EntryId("folder-1".into())),
            Vec::new(),
            StartOutcome::PartsMissing,
        );
        let mut sink = RecordingSink::default();
        let (outcome, count) = run(
            &ctx,
            &call(),
            &subtitle_request(false, ControlWait::Queued),
            &mut sink,
        )
        .await;
        assert_eq!(count, 0);
        assert!(sink.rows.is_empty());
        let ControlOutcome::Error(error) = outcome else {
            panic!("expected error when parts are missing");
        };
        assert_eq!(error.code, ControlErrorCode::Failed);
        assert!(
            error.hint.to_ascii_lowercase().contains("player"),
            "hint should tell the user to start AI subtitles once in the player: {}",
            error.hint
        );
        let started = ctx.started.lock().unwrap();
        assert_eq!(started.len(), 1);
        assert!(!started[0].from_player);
        assert!(!started[0].ignore_battery);
        assert_eq!(
            started[0].parent.as_ref().map(|id| id.0.as_str()),
            Some("folder-1")
        );
    }

    #[tokio::test]
    async fn cli_r18_a_subtitle_run_is_joined_and_not_started_twice() {
        let active = run_snapshot(
            "run-existing",
            "acc-1",
            "v1",
            "zh",
            RunState::Listening,
            None,
        );
        let ctx = FakeSubtitle::new(
            video_entry("v1", "film.mp4"),
            Some(EntryId("folder-1".into())),
            vec![active.clone()],
            StartOutcome::Started(active),
        );
        let mut sink = RecordingSink::default();
        let (outcome, count) = run(
            &ctx,
            &call(),
            &subtitle_request(false, ControlWait::Queued),
            &mut sink,
        )
        .await;
        assert_eq!(count, 1);
        assert_eq!(
            outcome,
            ControlOutcome::Data(ControlData::Written {
                rows: 1,
                dry_run: false,
            })
        );
        assert!(ctx.started.lock().unwrap().is_empty());
        assert_eq!(
            sink.rows,
            vec![ControlRow::Item(ItemRow {
                item: "/Videos/film.mp4".into(),
                code: None,
                message: Some("listening".into()),
            })]
        );
    }

    #[tokio::test]
    async fn cli_r18_a_subtitle_waits_for_the_file() {
        let initial = run_snapshot("run-wait", "acc-1", "v1", "zh", RunState::Waiting, None);
        let ctx = Arc::new(FakeSubtitle::new(
            video_entry("v1", "film.mp4"),
            Some(EntryId("folder-1".into())),
            Vec::new(),
            StartOutcome::Started(initial.clone()),
        ));
        let tx = ctx.watch_tx.clone();
        let pusher = tokio::spawn(async move {
            tokio::task::yield_now().await;
            tx.send_replace(vec![run_snapshot(
                "run-wait",
                "acc-1",
                "v1",
                "zh",
                RunState::Translating,
                None,
            )]);
            tokio::task::yield_now().await;
            tx.send_replace(vec![run_snapshot(
                "run-wait",
                "acc-1",
                "v1",
                "zh",
                RunState::Done,
                Some("film.zh.srt"),
            )]);
        });
        let mut sink = RecordingSink::default();
        let (outcome, count) = run(
            ctx.as_ref(),
            &call(),
            &subtitle_request(false, ControlWait::Follow),
            &mut sink,
        )
        .await;
        pusher.await.unwrap();
        assert_eq!(count, 1);
        assert_eq!(
            outcome,
            ControlOutcome::Data(ControlData::Written {
                rows: 1,
                dry_run: false,
            })
        );
        assert_eq!(ctx.started.lock().unwrap().len(), 1);
        assert_eq!(
            sink.rows,
            vec![ControlRow::Item(ItemRow {
                item: "/Videos/film.mp4".into(),
                code: None,
                message: Some("waiting".into()),
            })]
        );
        assert_eq!(
            sink.changed.last(),
            Some(&ControlRow::Item(ItemRow {
                item: "/Videos/film.mp4".into(),
                code: None,
                message: Some("done: film.zh.srt".into()),
            }))
        );
    }

    #[tokio::test]
    async fn cli_r18_a_subtitle_dry_run_starts_nothing() {
        let ctx = FakeSubtitle::new(
            video_entry("v1", "film.mp4"),
            Some(EntryId("folder-1".into())),
            Vec::new(),
            StartOutcome::PartsMissing,
        );
        let mut sink = RecordingSink::default();
        let (outcome, count) = run(
            &ctx,
            &call(),
            &subtitle_request(true, ControlWait::Done),
            &mut sink,
        )
        .await;
        assert_eq!(count, 1);
        assert_eq!(
            outcome,
            ControlOutcome::Data(ControlData::Written {
                rows: 1,
                dry_run: true,
            })
        );
        assert!(ctx.started.lock().unwrap().is_empty());
        assert_eq!(
            sink.rows,
            vec![ControlRow::Item(ItemRow {
                item: "/Videos/film.mp4".into(),
                code: None,
                message: Some("would start AI subtitles (zh)".into()),
            })]
        );
    }

    #[tokio::test]
    async fn cli_subtitle_waits_for_the_first_look() {
        use std::sync::atomic::{AtomicBool, Ordering};
        struct DelayedPartsSubtitle {
            inner: FakeSubtitle,
            looked: AtomicBool,
            notify: tokio::sync::Notify,
        }
        impl SubtitleContext for DelayedPartsSubtitle {
            fn resolve_for_write<'a>(
                &'a self,
                session_id: &'a str,
                address: &'a str,
            ) -> BoxFuture<'a, Result<ResolvedPath, ResolveError>> {
                self.inner.resolve_for_write(session_id, address)
            }
            fn get_entry<'a>(
                &'a self,
                session_id: &'a str,
                id: &'a EntryId,
            ) -> BoxFuture<'a, Result<DriveEntryDetail, DomainError>> {
                self.inner.get_entry(session_id, id)
            }
            fn watch(&self) -> watch::Receiver<Vec<RunSnapshot>> {
                self.inner.watch()
            }
            fn wait_for_parts_look(&self) -> BoxFuture<'_, bool> {
                Box::pin(async {
                    if !self.looked.load(Ordering::Acquire) {
                        self.notify.notified().await;
                    }
                    true
                })
            }
            fn start<'a>(
                &'a self,
                session_id: &'a str,
                request: StartRequest,
            ) -> BoxFuture<'a, Result<StartOutcome, DomainError>> {
                assert!(
                    self.looked.load(Ordering::Acquire),
                    "start must wait until the first look completes"
                );
                self.inner.start(session_id, request)
            }
        }

        let ctx = Arc::new(DelayedPartsSubtitle {
            inner: FakeSubtitle::new(
                video_entry("v1", "film.mp4"),
                Some(EntryId("folder-1".into())),
                Vec::new(),
                StartOutcome::PartsMissing,
            ),
            looked: AtomicBool::new(false),
            notify: tokio::sync::Notify::new(),
        });
        let ctx_bg = Arc::clone(&ctx);
        let task = tokio::spawn(async move {
            let mut sink = RecordingSink::default();
            run(
                ctx_bg.as_ref(),
                &call(),
                &subtitle_request(false, ControlWait::Queued),
                &mut sink,
            )
            .await
        });
        tokio::task::yield_now().await;
        assert!(
            !task.is_finished(),
            "must wait while parts are not looked yet"
        );
        ctx.looked.store(true, Ordering::Release);
        ctx.notify.notify_one();
        let (outcome, _) = task.await.unwrap();
        assert!(matches!(
            outcome,
            ControlOutcome::Error(err)
                if err.code == ControlErrorCode::Failed
                    && err.message.contains("not downloaded yet")
        ));
    }

    #[tokio::test]
    async fn cli_r18_subtitle_takes_the_spoken_language() {
        let make_req = |from_lang: Option<&str>| ControlRequest::Subtitle {
            write: ControlWrite {
                request_id: "req-1".into(),
                dry_run: false,
            },
            video: "/Videos/film.mp4".into(),
            to_lang: "zh".into(),
            from_lang: from_lang.map(str::to_owned),
            wait: ControlWait::Queued,
        };

        // Given valid language -> passed through as StartRequest.source.
        let started_snap = run_snapshot("run-1", "acc-1", "v1", "zh", RunState::Waiting, None);
        let ctx = FakeSubtitle::new(
            video_entry("v1", "film.mp4"),
            Some(EntryId("folder-1".into())),
            Vec::new(),
            StartOutcome::Started(started_snap.clone()),
        );
        let mut sink = RecordingSink::default();
        let (outcome, _) = run(&ctx, &call(), &make_req(Some("ja")), &mut sink).await;
        assert!(matches!(outcome, ControlOutcome::Data(_)));
        assert_eq!(
            ctx.started.lock().unwrap()[0]
                .source
                .as_ref()
                .map(LanguageCode::as_str),
            Some("ja")
        );

        // A run that listens for another language does not answer for this one.
        let mut other = run_snapshot("run-0", "acc-1", "v1", "zh", RunState::Listening, None);
        other.source = LanguageCode::parse("ko").ok();
        for (asked, starts) in [(Some("ja"), 1), (Some("ko"), 0), (None, 0)] {
            let ctx = FakeSubtitle::new(
                video_entry("v1", "film.mp4"),
                Some(EntryId("folder-1".into())),
                vec![other.clone()],
                StartOutcome::Started(started_snap.clone()),
            );
            let mut sink = RecordingSink::default();
            run(&ctx, &call(), &make_req(asked), &mut sink).await;
            assert_eq!(ctx.started.lock().unwrap().len(), starts, "{asked:?}");
        }

        // Left out -> StartRequest.source is None.
        let ctx = FakeSubtitle::new(
            video_entry("v1", "film.mp4"),
            Some(EntryId("folder-1".into())),
            Vec::new(),
            StartOutcome::Started(started_snap),
        );
        let mut sink = RecordingSink::default();
        let (outcome, _) = run(&ctx, &call(), &make_req(None), &mut sink).await;
        assert!(matches!(outcome, ControlOutcome::Data(_)));
        assert_eq!(ctx.started.lock().unwrap()[0].source, None);

        // Invalid values (including "auto") -> Usage error, nothing started.
        for bad in ["auto", "AUTO", "1", "", "zz9"] {
            let ctx = FakeSubtitle::new(
                video_entry("v1", "film.mp4"),
                Some(EntryId("folder-1".into())),
                Vec::new(),
                StartOutcome::PartsMissing,
            );
            let mut sink = RecordingSink::default();
            let (outcome, count) = run(&ctx, &call(), &make_req(Some(bad)), &mut sink).await;
            assert_eq!(count, 0);
            assert!(ctx.started.lock().unwrap().is_empty());
            assert!(
                matches!(outcome, ControlOutcome::Error(err) if err.code == ControlErrorCode::Usage),
                "expected Usage error for --from-lang {bad:?}"
            );
        }
    }
}
