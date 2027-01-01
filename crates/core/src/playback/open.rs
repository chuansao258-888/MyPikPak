use std::pin::Pin;
use std::{
    collections::VecDeque,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
};

use mypikpak_domain::{
    error::DomainError,
    playback::{
        EntryId, FilmQueue, MediaCategory, MediaVariant, PlaybackId, PlaybackPhase, PlaybackRate,
        PlaybackState, SessionKey, StreamGrant, VariantLabel, WindowLabel,
    },
};
use tokio::sync::Notify;
use tokio::time::Duration;

use super::{
    MediaStart, OpenedPlayback, PlaybackService, ResolvedOpen, STREAM_RESOLVE_OPERATION, film,
    ports::MediaDescriptor,
    reopen_resolve::{before_deadline, provisional_start_error},
    service::uses_controller,
    session::{DomainErrorKind, SessionCore, SessionOwner, SessionRecord, WindowSlot},
};

/// VWR-B01: every await while an open gate is held shares this deadline.
pub const PLAYBACK_OPEN_TIMEOUT: Duration =
    Duration::from_millis(mypikpak_domain::limits::HTTP_REQUEST_TIMEOUT_MS);

/// M8-R56: pick the first selectable variant in Original -> 720p -> 480p order.
/// Video/audio with no selectable variant returns `media_unavailable` (`DriveNotFound`).
pub(super) fn select_initial_variant(
    category: MediaCategory,
    variants: &[MediaVariant],
) -> Result<Option<String>, DomainError> {
    if !uses_controller(category) {
        return Ok(None);
    }
    let priority = [
        VariantLabel::Original,
        VariantLabel::P720,
        VariantLabel::P480,
    ];
    for wanted in priority {
        if let Some(found) = variants.iter().find(|v| v.selectable && v.label == wanted) {
            return Ok(Some(found.variant_id.clone()));
        }
    }
    Err(DomainError::DriveNotFound)
}

impl PlaybackService {
    /// M8-R17/M8-R56 order: capability and input, account fence, entry read,
    /// resolve, variant selection + stream grant, film listing, second account
    /// fence, one-shot commit. Nothing before the commit may touch or release
    /// the session that already owns the window.
    pub async fn open(
        &self,
        expected_session_id: &str,
        window: &str,
        entry_id: EntryId,
    ) -> Result<OpenedPlayback, DomainError> {
        if window.trim().is_empty() {
            return Err(DomainError::InvalidInput);
        }
        let owned_window = window.to_owned();
        self.open_for_kind(expected_session_id, entry_id, move |_| owned_window)
            .await
    }

    pub async fn open_for_kind(
        &self,
        expected_session_id: &str,
        entry_id: EntryId,
        select_window: impl FnOnce(MediaCategory) -> String,
    ) -> Result<OpenedPlayback, DomainError> {
        self.open_for_kind_with_order(expected_session_id, entry_id, false, select_window)
            .await
    }

    /// Opens a session with the optional work-page parts order.
    pub async fn open_for_kind_with_order(
        &self,
        expected_session_id: &str,
        entry_id: EntryId,
        parts_order: bool,
        select_window: impl FnOnce(MediaCategory) -> String,
    ) -> Result<OpenedPlayback, DomainError> {
        let _fg = self.foreground_gate.enter();
        let account = self
            .fence(expected_session_id)
            .ok()
            .map(|(account, _)| account);
        let result = self
            .open_for_kind_inner(
                expected_session_id,
                entry_id.clone(),
                parts_order,
                select_window,
            )
            .await;
        if let Ok(opened) = &result
            && let Some(entry) = opened.film.items.get(opened.film.index as usize)
        {
            self.observer.opened(&opened.key, entry);
            self.prefetch_ai_lines(&opened.key, entry);
        }
        if result.is_err()
            && let Some(account) = account
        {
            crate::shared::sync::lock(&self.descriptor_cache).evict(&account, &entry_id);
        }
        result
    }

    async fn open_for_kind_inner(
        &self,
        expected_session_id: &str,
        entry_id: EntryId,
        parts_order: bool,
        select_window: impl FnOnce(MediaCategory) -> String,
    ) -> Result<OpenedPlayback, DomainError> {
        self.capability.require_enabled(STREAM_RESOLVE_OPERATION)?;
        if entry_id.0.trim().is_empty() {
            return Err(DomainError::InvalidInput);
        }
        let (account, epoch) = self.fence(expected_session_id)?;
        // VWR-B01 + M8-R98b-4: one timer is shared by every await below — the
        // remote resolve, the entry read, the open-gate wait, the stream
        // refresh, the command lock and the controller start. It is armed
        // BEFORE the first await, so no step of an open (including one that
        // blocks after `resolve_done`) may outlive `PLAYBACK_OPEN_TIMEOUT`.
        // Core owns no clock reads; Tokio's timer is also compatible with
        // paused time in the timeout regression tests.
        let deadline = crate::shared::retry::sleep_for(PLAYBACK_OPEN_TIMEOUT);
        tokio::pin!(deadline);
        let cached =
            crate::shared::sync::lock(&self.descriptor_cache).get(&account, epoch, &entry_id);
        let cached_was_miss = cached.is_none();
        let ResolvedOpen {
            entry: metadata,
            mut descriptor,
            initial_grant,
        } = if let Some(cached) = cached {
            ResolvedOpen {
                entry: cached.entry,
                descriptor: cached.descriptor,
                initial_grant: cached.initial_grant,
            }
        } else {
            self.resolve_open_network(&account, &entry_id, deadline.as_mut())
                .await?
        };
        self.session
            .with_committed_account(expected_session_id, Some(epoch), |_, committed| {
                if committed != &account {
                    return Err(DomainError::SessionChanged);
                }
                if cached_was_miss && uses_controller(metadata.category) {
                    crate::shared::sync::lock(&self.descriptor_cache).insert(
                        &account,
                        epoch,
                        &entry_id,
                        super::descriptor_cache::CachedOpen {
                            entry: metadata.clone(),
                            descriptor: descriptor.clone(),
                            initial_grant: initial_grant.clone(),
                            cached_at: crate::shared::clock::monotonic_now(),
                        },
                    );
                }
                Ok(())
            })?;
        let window = select_window(metadata.category);
        if window.trim().is_empty() {
            return Err(DomainError::InvalidInput);
        }
        // M8-R98b-4: waiting for this window's earlier open is a step too; it
        // shares the same deadline instead of hanging the call indefinitely.
        let _window_guard = tokio::select! {
            biased;
            _ = &mut deadline => return Err(DomainError::PlaybackOpenTimeout),
            guard = self.enter_open_gate(&window) => guard,
        };
        let selected_variant = select_initial_variant(metadata.category, &descriptor.variants)?;
        // BA-10: both local film reads hit the store; keep them off the async
        // worker and inside the one shared open deadline (VWR-B01).
        let (film_order, local_seed, film) = {
            let display_store = self.display_store.clone();
            let local_film_source = self.local_film_source.clone();
            let account = account.clone();
            let metadata = metadata.clone();
            let joined = before_deadline(
                deadline.as_mut(),
                crate::tasks::spawn_blocking(move || {
                    let film_order = film::resolve_film_order(
                        display_store.as_deref(),
                        &account,
                        metadata.parent_id.as_ref(),
                        metadata.category,
                        parts_order,
                    );
                    let (local_seed, film) = film::initial_film_from_local(
                        local_film_source.as_deref(),
                        &account,
                        &metadata,
                        film_order,
                    );
                    (film_order, local_seed, film)
                }),
            )
            .await?;
            joined.map_err(|_| DomainError::StorageFailed)?
        };
        self.session
            .with_committed_account(expected_session_id, Some(epoch), |_, _| Ok(()))?;
        let resume_from_ms = if matches!(
            metadata.category,
            MediaCategory::Video | MediaCategory::Audio
        ) {
            tokio::select! {
                biased;
                _ = &mut deadline => None,
                result = self.history.resume_position_ms(expected_session_id, &entry_id.0) => result,
            }
        } else {
            None
        };
        let (volume, muted) = self.volume_preference.get();
        let make_start = |grant, variant_id| MediaStart {
            account: account.clone(),
            grant,
            variant_id,
            position_ms: resume_from_ms.unwrap_or(0),
            rate: PlaybackRate::R1_0,
            volume,
            muted,
            paused: false,
            audio_track: None,
            subtitle: None,
        };
        let (media_start, cached_grant) = if let Some(ref variant_id) = selected_variant {
            let grant = match initial_grant {
                Some(grant) => grant,
                None => tokio::select! {
                    biased;
                    _ = &mut deadline => return Err(DomainError::PlaybackOpenTimeout),
                    result = self.remote.refresh(&account, &entry_id, variant_id) => result?,
                },
            };
            (Some(make_start(grant, variant_id.clone())), None)
        } else {
            (None, initial_grant)
        };
        let active_grant = media_start.as_ref().map(|start| start.grant.clone());
        self.session
            .with_committed_account(expected_session_id, Some(epoch), |_, _| Ok(()))?;
        let owner = SessionOwner {
            account: account.clone(),
            login_session: expected_session_id.to_owned(),
            login_epoch: epoch,
        };
        // A replacement waits for pending retirement without blocking an
        // in-flight switch on the previous record's command lock.
        if let Some(previous) = self.slot(&window) {
            before_deadline(deadline.as_mut(), previous.wait_for_retirement()).await?;
        }
        self.session
            .with_committed_account(expected_session_id, Some(epoch), |_, _| Ok(()))?;
        let (key, record, replaced) = self.commit_window(
            &window,
            &owner,
            film,
            &descriptor,
            selected_variant,
            cached_grant,
            active_grant,
            resume_from_ms,
            (volume, muted),
        );
        // M8-R98b-4: the committed record already replaced the window's old
        // slot, so waiting on its command lock is a step that shares the same
        // deadline; on expiry the half-open session is rolled back.
        let _command = tokio::select! {
            biased;
            _ = &mut deadline => {
                let plain = self.still_owned(&record).is_ok();
                self.rollback_open(&window, &record, replaced, plain).await;
                return Err(DomainError::PlaybackOpenTimeout);
            }
            command = record.command_lock.lock() => command,
        };
        if let Err(error) = self
            .history
            .begin_session(key.clone(), &account, &entry_id.0)
        {
            self.rollback_open(&window, &record, replaced, true).await;
            return Err(error);
        }
        let mut started = before_deadline(
            deadline.as_mut(),
            self.start_controller(metadata.category, &key, media_start),
        )
        .await
        .and_then(|result| result);
        if !cached_was_miss && started.as_ref().is_err_and(provisional_start_error) {
            started = async {
                self.still_owned(&record)
                    .map_err(DomainErrorKind::into_error)?;
                crate::shared::sync::lock(&self.descriptor_cache)
                    .evict_epoch(&account, epoch, &entry_id);
                let retry = self
                    .resolve_open_network(&account, &entry_id, deadline.as_mut())
                    .await?;
                if retry.entry.category != metadata.category {
                    return Err(DomainError::SourceUnreadable);
                }
                let variant =
                    select_initial_variant(metadata.category, &retry.descriptor.variants)?
                        .ok_or(DomainError::InvalidInput)?;
                self.still_owned(&record)
                    .map_err(DomainErrorKind::into_error)?;
                let grant = match retry.initial_grant {
                    Some(grant) => grant,
                    None => {
                        before_deadline(
                            deadline.as_mut(),
                            self.remote.refresh(&account, &entry_id, &variant),
                        )
                        .await??
                    }
                };
                self.still_owned(&record)
                    .map_err(DomainErrorKind::into_error)?;
                descriptor = retry.descriptor;
                {
                    let mut core = crate::shared::sync::lock(&record.core);
                    core.variants.clone_from(&descriptor.variants);
                    core.state.duration_ms = descriptor.duration_ms;
                    core.state.variant_id = Some(variant.clone());
                }
                record.set_active_grant(grant.clone());
                before_deadline(
                    deadline.as_mut(),
                    self.start_controller(
                        metadata.category,
                        &key,
                        Some(make_start(grant, variant)),
                    ),
                )
                .await?
            }
            .await;
        }
        if let Err(error) = started {
            self.history.end_session(&key);
            let plain = self.still_owned(&record).is_ok();
            self.rollback_open(&window, &record, replaced, plain).await;
            return Err(error);
        }
        if let Err(kind) = self.still_owned(&record) {
            self.release_if_used(metadata.category, &key).await;
            self.history.end_session(&key);
            self.rollback_open(&window, &record, replaced, false).await;
            return Err(kind.into_error());
        }
        record
            .controller_live
            .store(uses_controller(metadata.category), Ordering::Release);
        // M8-R96 A (restored by M8-R98b F1): a controller session's first
        // player stays `Loading` until its first `PLAYBACK_RESTART` arrives
        // as the controller's `StateChanged` (`Playing`, or `Paused` for a
        // paused start) — never an optimistic phase here. Image/text
        // sessions have no controller and no such event, so they report
        // started once `start` succeeded.
        if !uses_controller(metadata.category) {
            record.set_phase(PlaybackPhase::Playing);
        }
        drop(_command);
        if let Some(previous) = replaced {
            self.claim_and_release(&previous.record).await;
        }
        let prefetch = self.neighbor_prefetch();
        prefetch.install(&record);
        let sibling_source = Arc::clone(&self.sibling_source);
        let session = Arc::clone(&self.session);
        let bg_record = Arc::clone(&record);
        let bg_entry = metadata;
        self.tasks.spawn(
            "playback.film-stream",
            crate::shared::tasks::TaskScope::Global,
            async move {
                film::stream_into_record(
                    sibling_source,
                    session,
                    bg_record,
                    prefetch,
                    bg_entry,
                    film_order,
                    local_seed,
                )
                .await;
            },
        );
        Ok(OpenedPlayback {
            resume_from_ms,
            ..Self::snapshot(&record)
        })
    }

    async fn resolve_open_network(
        &self,
        account: &str,
        entry_id: &EntryId,
        mut deadline: Pin<&mut tokio::time::Sleep>,
    ) -> Result<ResolvedOpen, DomainError> {
        let result = before_deadline(
            deadline.as_mut(),
            self.remote.resolve_open(account, entry_id),
        )
        .await?;
        if let Some(resolved) = result? {
            return Ok(resolved);
        }
        let entry =
            before_deadline(deadline.as_mut(), self.film_source.entry(account, entry_id)).await??;
        let descriptor = if matches!(
            entry.category,
            MediaCategory::Text | MediaCategory::NoPreview
        ) {
            MediaDescriptor {
                duration_ms: 0,
                variants: Vec::new(),
            }
        } else {
            before_deadline(deadline.as_mut(), self.remote.resolve(account, entry_id)).await??
        };
        Ok(ResolvedOpen {
            entry,
            descriptor,
            initial_grant: None,
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn commit_window(
        &self,
        window: &str,
        owner: &SessionOwner,
        film: FilmQueue,
        descriptor: &MediaDescriptor,
        variant_id: Option<String>,
        cached_grant: Option<StreamGrant>,
        active_grant: Option<StreamGrant>,
        resume_from_ms: Option<u64>,
        volume_preference: (u8, bool),
    ) -> (SessionKey, Arc<SessionRecord>, Option<WindowSlot>) {
        let mut windows = crate::shared::sync::lock(&self.windows);
        let generation = windows
            .get(window)
            .map_or(0, |slot| slot.record.key().generation)
            + 1;
        let record = Arc::new(SessionRecord {
            playback_id: PlaybackId(format!(
                "p-{}",
                self.next_playback_id.fetch_add(1, Ordering::Relaxed)
            )),
            window_label: WindowLabel(window.to_owned()),
            account: owner.account.clone(),
            login_session: owner.login_session.clone(),
            login_epoch: owner.login_epoch,
            released: AtomicBool::new(false),
            controller_live: AtomicBool::new(false),
            picker_active: AtomicBool::new(false),
            siblings_notify: Arc::new(Notify::new()),
            command_lock: Default::default(),
            prefetch: Default::default(),
            retire: Default::default(),
            subtitle_auto_task: Default::default(),
            subtitle_text_cache: Default::default(),
            subtitle_text_fetched: Default::default(),
            subtitle_fetch_lock: Default::default(),
            core: Mutex::new(SessionCore {
                generation,
                film,
                state: PlaybackState {
                    phase: PlaybackPhase::Loading,
                    position_ms: resume_from_ms.unwrap_or(0),
                    duration_ms: descriptor.duration_ms,
                    variant_id,
                    rate: PlaybackRate::R1_0,
                    volume: volume_preference.0,
                    muted: volume_preference.1,
                    audio_track: None,
                    subtitle_track: None,
                    tracks: Vec::new(),
                },
                variants: descriptor.variants.clone(),
                cached_grant,
                active_grant,
                reconnect_spent_at_ms: None,
                siblings_loaded: false,
                resume_from_ms,
                last_tick_emit_ms: None,
                observer_position_ms: None,
                observer_buffering: false,
                subtitle_grants: VecDeque::new(),
                ai_subtitle_grant: None,
                ai_subtitle_text: None,
                server_subtitles: Vec::new(),
                subscriber: None,
                pending_key: None,
                pending_events: Vec::new(),
                subtitle_origin: super::session::SubtitleOrigin::Auto,
                subtitle_selection_gen: 0,
                subtitle_auto_rank: None,
                subtitle_candidates: Vec::new(),
                subtitle_candidates_gen: 0,
                subtitle_candidates_applied: 0,
                subtitle_candidate_notices: Default::default(),
                subtitle_selected_candidate: None,
                switched_subtitle: None,
            }),
        });
        let key = record.key();
        let replaced = windows.insert(
            window.to_owned(),
            WindowSlot {
                record: Arc::clone(&record),
            },
        );
        (key, record, replaced)
    }
}
