use mypikpak_core::sync::lock;
use std::{
    collections::VecDeque,
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
    },
    time::Instant,
};

use mypikpak_core::{
    account::AccountService,
    capability::CapabilityService,
    cloud::{
        CloudService, LinkPreviewOutcome, LinkPreviewService, LinkPreviewSource, ResourceStatus,
    },
    drive::{DriveService, FolderDisplayStore},
    playback::{HistoryService, PlaybackService},
    search::{ObservedDriveRemote, SearchService},
    session::SessionService,
    settings::SettingsService,
    share::ShareService,
    thumbnails::ThumbnailService,
    transfers::{
        Destination, TransferService, UPLOAD_ENQUEUE_OPERATION, UploadCompletionObserver,
        UploadCompletionSlot, ports::Clock,
    },
    trash::TrashService,
};
use mypikpak_domain::{error::DomainError, transfers::UploadCandidate};
use tauri::Runtime;

use super::{
    assemblies::UploadPicker,
    media_handles::MediaHandleRegistry,
    notifications::NotificationBridge,
    playback::WorkspaceFeedbackHub,
    startup,
    streams::WindowStreams,
    thumbnail_handles::{PreviewFuture, PreviewImageSource, ThumbnailHandleRegistry},
};
use crate::{
    ipc::{dto::CapabilitySnapshotDto, error::IpcError},
    limits,
    platform::{
        diag,
        pickers::{CloudGrants, DestinationRegistry, DirectoryPicker, ResolvedCloudGrant},
        upload_drop::DropInbox,
        upload_fs::{NativeSources, Selection, scan_dropped_paths, scan_paths},
        wallpaper::WindowsWallpaperStore,
    },
};

pub type PostLogoutHook =
    Arc<dyn Fn() -> std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send>> + Send + Sync>;

type ClearUploadFolderAccount = Arc<dyn Fn(&str) + Send + Sync>;

type ClipboardTextSource = Arc<dyn Fn() -> Option<String> + Send + Sync>;
type ClipboardSequenceSource = Arc<dyn Fn() -> Option<u32> + Send + Sync>;

/// MAG-1b: memory-only cap for magnets handed over by the OS before the UI is
/// ready; the oldest entry is dropped on overflow. Never persisted, never
/// logged.
pub use crate::limits::MAGNET_MAX_PENDING_EXTERNAL as MAX_PENDING_EXTERNAL_MAGNETS;

/// CLIP-2b / MAG-1c: a magnet the workspace may add, already converted into a
/// one-shot grant. The raw URI deliberately does not leave this type.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClipboardMagnetHit {
    pub kind: String,
    pub grant_id: String,
    pub fingerprint: String,
    pub display_name: String,
}

pub struct AppState {
    pub(super) capability: Arc<CapabilityService>,
    pub(super) capability_reads: AtomicUsize,
    pub session: Arc<SessionService>,
    pub account: Arc<AccountService>,
    pub drive: Arc<DriveService>,
    pub pins: Option<Arc<mypikpak_core::drive::LocalPinService>>,
    pub collections: Option<Arc<mypikpak_core::collections::CollectionService>>,
    pub library: Option<Arc<mypikpak_core::library::LibraryService>>,
    pub display_store: Arc<dyn FolderDisplayStore>,
    pub trash: Arc<TrashService>,
    pub(crate) scrape: Option<super::library::ScrapeRuntime>,
    pub(crate) site_browser: Option<Arc<super::site_browser::SiteBrowser>>,
    pub(crate) library_sync_notifier: Arc<super::library_sync::DesktopSyncNotifier>,
    pub(crate) nfo_reader: Option<Arc<mypikpak_core::library::nfo_read::MediaNfoReader>>,
    pub(crate) preview_job: Mutex<Option<(String, String, String)>>,
    /// SCRX R2: the running per-account subtitle worker (dropping stops it).
    pub(crate) subtitle_worker:
        Mutex<Option<(String, mypikpak_core::library::subtitle::SubtitleHandle)>>,
    /// SCRX R5: the playback remote + content link reader the server subtitle
    /// source needs; wired only on the real-PikPak path.
    pub(crate) subtitle_server: Option<(
        Arc<dyn mypikpak_core::playback::PlaybackRemote>,
        Arc<dyn crate::platform::server_subtitle::SubtitleLinkReader>,
    )>,
    pub share: Arc<ShareService>,
    pub search: Arc<SearchService>,
    pub duplicates: Option<Arc<mypikpak_core::duplicates::DuplicatesService>>,
    /// STU-B04/STU-B06: persisted first-page snapshots for network-only pages,
    /// keyed by account scope inside the store.
    pub page_snapshots: Option<Arc<dyn mypikpak_core::page_snapshot::PageSnapshotStore>>,
    pub settings: Arc<SettingsService>,
    pub notifications: Arc<NotificationBridge>,
    pub(super) wallpaper_store: Option<Arc<WindowsWallpaperStore>>,
    pub(super) clipboard_magnet_enabled: Arc<AtomicBool>,
    pub(super) clipboard_magnet_throttle: Mutex<mypikpak_core::clipboard::FocusThrottle>,
    pub(super) clipboard_share_enabled: Arc<AtomicBool>,
    /// CLD-PV-4 (R7): mirrors `general.link_preview`; off sends no whatslink request.
    pub(super) link_preview_enabled: Arc<AtomicBool>,
    /// CLD-PV-2: the adapter assembled alongside the scrape runtime (or a dev fake).
    pub(super) link_preview_source: Mutex<Option<Arc<dyn LinkPreviewSource>>>,
    /// CLD-PV R10: single-flight + result cache keyed by (window, grant).
    pub(super) link_preview_cache: crate::wiring::preview::LinkPreviewCache,
    pub(super) clipboard_share_throttle: Mutex<mypikpak_core::clipboard::FocusThrottle>,
    pub(super) clipboard_share_source: Mutex<Option<ClipboardTextSource>>,
    /// CLIP-WIN-3: only the clipboard change counter is retained here; text is
    /// never cached (CLIP-1d).
    pub(super) clipboard_share_last_seq: Mutex<Option<u32>>,
    pub(super) clipboard_magnet_last_seq: Mutex<Option<u32>>,
    pub(super) clipboard_sequence_source: Mutex<Option<ClipboardSequenceSource>>,
    /// CLD-POP: de-dupe, label sequence, popup payloads and the injected host.
    pub(super) clip_popup: crate::wiring::clip_popup::ClipPopupRuntime,
    /// MAG-1b: magnets handed over by the OS (protocol launch), memory-only.
    pub(super) pending_external_magnets: Mutex<VecDeque<mypikpak_core::clipboard::MagnetLink>>,
    pub(super) clipboard_fail_once: AtomicBool,
    pub streams: WindowStreams,
    pub(crate) tasks: mypikpak_core::tasks::TaskRegistry,
    pub transfer: Arc<TransferService>,
    pub cloud: Arc<CloudService>,
    pub cloud_grants: Arc<CloudGrants>,
    pub destinations: Arc<DestinationRegistry>,
    pub picker: Arc<dyn DirectoryPicker>,
    pub(super) upload_sources: Arc<NativeSources>,
    /// TRF-DD02: one-shot claims from a native drop to the UI's take command.
    pub(super) drop_inbox: Arc<DropInbox>,
    /// TRF-DD01: monotonic instant of the last emitted `upload_drag` over event.
    pub(super) upload_drag_throttle: Mutex<Option<Instant>>,
    /// TRF-U06 (UPL-PR-2): the assembly's completion slot, re-pointed at the
    /// selected session's observed drive; empty after logout.
    pub(super) upload_completion: Arc<UploadCompletionSlot>,
    /// LC-5: a tar pack asks it for the same folder refresh.
    pub(crate) upload_observer: Option<Arc<ObservedDriveRemote>>,
    pub(super) upload_picker: Option<UploadPicker>,
    pub(super) close_guard: Mutex<mypikpak_core::desktop_policy::CloseGuard>,
    pub playback: Arc<PlaybackService>,
    pub(crate) subtitle_ai: Arc<super::subtitle_ai::SubtitleAiRuntime>,
    pub play_history: Arc<HistoryService>,
    pub media_handles: Arc<MediaHandleRegistry>,
    pub(crate) data_dir: Option<std::path::PathBuf>,
    pub thumbnails: Arc<ThumbnailService>,
    pub thumbnail_handles: Arc<ThumbnailHandleRegistry>,
    /// CLIP-3b: the content-plane source behind a task preview handle. Wired
    /// only on the real-PikPak path; without it a preview handle answers 404.
    pub(super) preview_images: Option<Arc<dyn PreviewImageSource>>,
    pub feedback_hub: Arc<WorkspaceFeedbackHub>,
    pub viewer_windows: Arc<dyn crate::windows::viewer::ViewerWindows>,
    /// VWR-B17a-4: per-window barriers for player windows created before the
    /// network stream resolve settles.
    pub pending_viewer_opens: crate::windows::viewer::PendingViewerOpens,
    pub mpv_controller: Option<Arc<crate::platform::mpv::MpvController>>,
    pub viewer_window_seq: AtomicU64,
    /// Monotonic workspace intent fence for VWR-B02 media opens.
    pub workspace_open_seq: AtomicU64,
    pub(super) clear_upload_folder_account: Option<ClearUploadFolderAccount>,
    /// Server-side session revoke, wired only on the real-PikPak path
    /// (core's logout owns the local clear; AUTH-05 belongs to the provider).
    pub(super) post_logout: Option<PostLogoutHook>,
    /// DSK-START-01 (PV2-P04): startup main-window presentation gate.
    pub startup: Mutex<startup::StartupPresentation>,
    /// BE-R7: the injected clock commands read wall time from.
    pub clock: Arc<dyn Clock>,
}

impl AppState {
    pub fn set_post_logout(&mut self, hook: PostLogoutHook) {
        self.post_logout = Some(hook);
    }

    /// Task scope for work tied to the active account (viewer reveal,
    /// playback reconnect, preview, thumbnail fetch); Global when signed out.
    /// The registry's active fence is the single source of truth.
    pub(crate) fn account_scope(&self) -> mypikpak_core::tasks::TaskScope {
        self.tasks.active_scope()
    }

    /// TRF-U06 (UPL-PR-2): with a selected session the completion slot points
    /// at the observed drive remote; without one (logout / session clear) the
    /// slot is emptied so late completions are a no-op.
    pub(super) fn select_upload_observer(&self, has_session: bool) {
        if has_session {
            self.upload_completion.set(
                self.upload_observer
                    .clone()
                    .map(|observer| observer as Arc<dyn UploadCompletionObserver>),
            );
        } else {
            self.upload_completion.set(None);
        }
    }

    /// STU-B04: installs the persisted first-page snapshot store (the same
    /// SQLite file the local index uses).
    pub fn set_page_snapshots(
        &mut self,
        store: Arc<dyn mypikpak_core::page_snapshot::PageSnapshotStore>,
    ) {
        self.page_snapshots = Some(store);
    }

    /// CLIP-3b: installs the content-plane preview source on the real path.
    pub fn set_preview_images(&mut self, source: Arc<dyn PreviewImageSource>) {
        self.preview_images = Some(source);
    }

    /// Reads a preview handle's bytes. `None` when no content plane is wired,
    /// which the protocol answers as a plain 404.
    pub fn read_preview_image<'a>(
        &'a self,
        url: &'a mypikpak_domain::settings::SecretText,
    ) -> Option<PreviewFuture<'a>> {
        let source = self.preview_images.as_ref()?;
        Some(source.fetch(url, super::thumbnail_handles::PREVIEW_IMAGE_MAX_BYTES))
    }

    #[doc(hidden)]
    pub fn take_post_logout(
        &self,
    ) -> Option<std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send>>> {
        self.post_logout.as_ref().map(|hook| hook())
    }

    pub fn copy_share_text<R: Runtime>(
        &self,
        window: &tauri::WebviewWindow<R>,
        value: &str,
    ) -> bool {
        if cfg!(debug_assertions) && self.clipboard_fail_once.swap(false, Ordering::Relaxed) {
            return false;
        }
        let copied = crate::platform::clipboard::write(window, value);
        if copied {
            self.record_own_clipboard_write();
        }
        copied
    }

    pub fn capability_snapshot(&self) -> CapabilitySnapshotDto {
        self.capability_reads.fetch_add(1, Ordering::Relaxed);
        CapabilitySnapshotDto {
            operations: self
                .capability
                .snapshot()
                .map(|(operation, enabled)| (operation.clone(), enabled).into())
                .collect(),
        }
    }

    pub fn capability_reads(&self) -> usize {
        self.capability_reads.load(Ordering::Relaxed)
    }

    pub fn require_capability(&self, operation: &str) -> Result<(), DomainError> {
        self.capability.require_enabled(operation)
    }

    pub async fn pick_directory(&self) -> Result<Option<PathBuf>, DomainError> {
        self.picker.pick().await
    }

    pub async fn pick_upload_sources(
        &self,
        expected: &str,
        folder: bool,
    ) -> Result<Vec<(UploadCandidate, u32)>, DomainError> {
        let epoch = self
            .transfer
            .require_upload(expected, UPLOAD_ENQUEUE_OPERATION)?;
        let picker = self
            .upload_picker
            .as_ref()
            .ok_or(DomainError::UnsupportedCapability)?;
        let paths = picker(folder).await?;
        let selections = scan_paths(paths, folder).await?;
        let issued = self.transfer.with_upload_session(expected, epoch, || {
            self.upload_sources.issue(expected, selections)
        })?;
        self.spawn_folder_counts(expected, &issued);
        Ok(issued)
    }

    /// LUP-B10: the background count of every deferred folder grant, reporting
    /// through the transfer subscription while the confirm dialog is open.
    // reuse-ignore: spawns background count tasks; folder_scan_progress is the port reader it reports through (different layers)
    fn spawn_folder_counts(&self, session: &str, candidates: &[(UploadCandidate, u32)]) {
        let ids: Vec<mypikpak_domain::transfers::SourceGrantId> = candidates
            .iter()
            .map(|(candidate, _)| candidate.source_grant_id.clone())
            .collect();
        for (grant_id, deferred) in self.upload_sources.deferred_of(session, &ids) {
            let transfer = Arc::clone(&self.transfer);
            let root = deferred.root.clone();
            let count = Arc::clone(&deferred.count);
            self.tasks
                .spawn("upload-folder-count", self.account_scope(), async move {
                    crate::platform::upload_fs::count_deferred(
                        root,
                        count,
                        Arc::new(move |files, bytes, done| {
                            transfer.folder_scan_progress(grant_id.clone(), files, bytes, done);
                        }),
                    )
                    .await;
                });
        }
    }

    /// TRF-DD02: the shared tail for picker and native-drop selections: gate on
    /// the committed upload epoch, then issue the upload grants.
    fn issue_upload_selections(
        &self,
        expected: &str,
        selections: Vec<Selection>,
    ) -> Result<Vec<(UploadCandidate, u32)>, DomainError> {
        let epoch = self
            .transfer
            .require_upload(expected, UPLOAD_ENQUEUE_OPERATION)?;
        self.transfer.with_upload_session(expected, epoch, || {
            self.upload_sources.issue(expected, selections)
        })
    }

    /// TRF-DD01: `DragDropEvent::Over` arrives in a stream; the UI event is
    /// emitted at most once per 100 ms. `Enter` always passes and re-arms.
    pub(crate) fn allow_upload_drag_over(&self) -> bool {
        let mut last = lock(&self.upload_drag_throttle);
        let now = crate::platform::clock::monotonic_now();
        if last.is_some_and(|at| now.duration_since(at) < limits::UPLOAD_DRAG_THROTTLE) {
            return false;
        }
        *last = Some(now);
        true
    }

    pub(crate) fn reset_upload_drag_throttle(&self) {
        *lock(&self.upload_drag_throttle) = None;
    }

    /// LC-134 R1: names one drop, so its answer finds the folder it was made in.
    pub(crate) fn new_drop_token(&self) -> Option<String> {
        crate::platform::token::confirmation_token()
    }

    /// TRF-DD02 (UPL-PR-9): process one native drop on the workspace window.
    /// Without a committed session the drop is ignored (`None`, no event);
    /// otherwise the paths are scanned, issued as grants and parked for the
    /// one-shot `transfer_take_dropped_sources` claim. Paths never leave Rust.
    pub(crate) async fn accept_workspace_drop(
        &self,
        window: &str,
        paths: Vec<PathBuf>,
    ) -> Option<Result<String, IpcError>> {
        if paths.is_empty() {
            return None;
        }
        let projection = self.session.restore_or_get_session().await.ok()?;
        let session = projection.session?;
        let issued = scan_dropped_paths(paths)
            .await
            .and_then(|selections| self.issue_upload_selections(&session.session_id, selections))
            .and_then(|candidates| {
                self.spawn_folder_counts(&session.session_id, &candidates);
                self.drop_inbox.put(window, &session.session_id, candidates)
            });
        Some(issued.map_err(|error| IpcError::transfer(error, "transfer.take_dropped_sources")))
    }

    pub(crate) fn take_dropped_sources(
        &self,
        window: &str,
        session: &str,
        drop_id: &str,
    ) -> Result<Vec<(UploadCandidate, u32)>, DomainError> {
        // A claim is only honored while the upload capability is on, mirroring
        // the gate that produced the claim.
        self.transfer
            .require_upload(session, UPLOAD_ENQUEUE_OPERATION)?;
        self.drop_inbox.take(drop_id, window, session)
    }

    pub(crate) fn upload_scan_progress(
        &self,
        session: &str,
        grant_id: &mypikpak_domain::transfers::SourceGrantId,
    ) -> Option<(u64, u64, bool)> {
        use mypikpak_core::transfers::ports::SourceGrants as _;
        self.upload_sources.folder_scan_progress(session, grant_id)
    }

    pub fn issue_destination(
        &self,
        window: &str,
        session: &str,
        path: PathBuf,
        label: String,
    ) -> String {
        self.destinations.issue(window, session, path, label)
    }

    pub fn resolve_destination(
        &self,
        token: &str,
        window: &str,
        session: &str,
    ) -> Result<Destination, DomainError> {
        self.destinations.resolve(token, window, session)
    }

    pub async fn default_destination(
        &self,
        expected_session_id: &str,
    ) -> Result<(PathBuf, String, bool), DomainError> {
        let resolved = self
            .settings
            .default_download_directory(expected_session_id)
            .await?;
        Ok((
            PathBuf::from(resolved.path.0),
            resolved.label,
            resolved.fell_back,
        ))
    }

    pub async fn pick_torrent_display<R: Runtime>(
        &self,
        window: &tauri::WebviewWindow<R>,
    ) -> Result<Option<(String, String)>, DomainError> {
        let Some(path) = crate::platform::pickers::pick_torrent(window).await? else {
            return Ok(None);
        };
        mypikpak_core::tasks::spawn_blocking(move || {
            crate::platform::pickers::load_torrent_grant_from_path(&path)
        })
        .await
        .map_err(|_| DomainError::TorrentInvalid)?
        .map(Some)
    }

    pub fn issue_torrent_grant(
        &self,
        window: &str,
        session: &str,
        display_name: String,
        magnet: String,
    ) -> String {
        self.cloud_grants
            .issue_torrent(window, session, display_name, magnet)
    }

    /// Explicit 「读取剪贴板磁力」 action (CLIP-2a): preference-gated, unthrottled.
    pub fn clipboard_magnet_grant(
        &self,
        window: &str,
        session: &str,
    ) -> Option<ClipboardMagnetHit> {
        if !self.clipboard_magnet_enabled.load(Ordering::Relaxed) {
            return None;
        }
        self.magnet_hit(window, session, self.read_clipboard_magnet())
    }

    /// CLIP-WIN-1: explicit magnet read marshalled to the window's UI/STA
    /// thread. Like the sync form it is preference-gated and never sequence
    /// short-circuited (the user asked for this read).
    pub async fn clipboard_magnet_grant_on_window<R: Runtime>(
        &self,
        window: &tauri::WebviewWindow<R>,
        window_label: &str,
        session: &str,
    ) -> Option<ClipboardMagnetHit> {
        if !self.clipboard_magnet_enabled.load(Ordering::Relaxed) {
            return None;
        }
        // CLD-LINK-R3: the manual clipboard read accepts ed2k/thunder/ftp/magnet and preserves the kind.
        let link = self
            .read_clipboard_text_on_window(window)
            .await
            .as_deref()
            .and_then(mypikpak_core::clipboard::parse_clipboard_download_link);
        self.clipboard_link_hit(window_label, session, link)
    }

    /// CLIP-2b: focus-triggered magnet detection. Preference off performs zero
    /// clipboard reads; each read is spaced by this path's own focus throttle;
    /// non-matching text is dropped here and never leaves this call.
    pub fn clipboard_magnet_hit(
        &self,
        window: &str,
        session: &str,
        now_ms: i64,
    ) -> Option<ClipboardMagnetHit> {
        if !self.clipboard_magnet_enabled.load(Ordering::Relaxed) {
            return None;
        }
        if !lock(&self.clipboard_magnet_throttle).allow(now_ms) {
            return None;
        }
        let link = match self.clipboard_sequence_gate() {
            Some(Some(sequence)) => {
                if self.is_own_clipboard_sequence(sequence)
                    || *lock(&self.clipboard_magnet_last_seq) == Some(sequence)
                {
                    return None;
                }
                let link = self
                    .read_clipboard_text()
                    .as_deref()
                    .and_then(mypikpak_core::clipboard::parse_clipboard_download_link);
                *lock(&self.clipboard_magnet_last_seq) = Some(sequence);
                link
            }
            _ => self
                .read_clipboard_text()
                .as_deref()
                .and_then(mypikpak_core::clipboard::parse_clipboard_download_link),
        };
        self.clipboard_link_hit(window, session, link)
    }

    /// CLIP-WIN-1/3: window-backed focus magnet detection on the UI/STA thread
    /// with the same throttle and sequence short-circuit as the sync form.
    pub async fn clipboard_magnet_hit_on_window<R: Runtime>(
        &self,
        window: &tauri::WebviewWindow<R>,
        window_label: &str,
        session: &str,
        now_ms: i64,
    ) -> Option<ClipboardMagnetHit> {
        if !self.clipboard_magnet_enabled.load(Ordering::Relaxed) {
            return None;
        }
        if !lock(&self.clipboard_magnet_throttle).allow(now_ms) {
            return None;
        }
        let link = match self.clipboard_sequence_gate() {
            Some(Some(sequence)) => {
                if self.is_own_clipboard_sequence(sequence)
                    || *lock(&self.clipboard_magnet_last_seq) == Some(sequence)
                {
                    return None;
                }
                let link = self
                    .read_clipboard_text_on_window(window)
                    .await
                    .as_deref()
                    .and_then(mypikpak_core::clipboard::parse_clipboard_download_link);
                *lock(&self.clipboard_magnet_last_seq) = Some(sequence);
                link
            }
            _ => self
                .read_clipboard_text_on_window(window)
                .await
                .as_deref()
                .and_then(mypikpak_core::clipboard::parse_clipboard_download_link),
        };
        self.clipboard_link_hit(window_label, session, link)
    }

    fn magnet_hit(
        &self,
        window: &str,
        session: &str,
        link: Option<mypikpak_core::clipboard::MagnetLink>,
    ) -> Option<ClipboardMagnetHit> {
        use mypikpak_core::clipboard::ClipboardLinkKind;

        let link = link?;
        Some(ClipboardMagnetHit {
            kind: super::clip_popup::kind_label(ClipboardLinkKind::Magnet).into(),
            grant_id: self
                .cloud_grants
                .issue_magnet(window, session, link.uri.clone()),
            fingerprint: link.fingerprint.clone(),
            display_name: link.display_name.clone(),
        })
    }

    pub(super) fn clipboard_link_hit(
        &self,
        window: &str,
        session: &str,
        link: Option<mypikpak_core::clipboard::ClipboardDownloadLink>,
    ) -> Option<ClipboardMagnetHit> {
        use mypikpak_core::clipboard::ClipboardLinkKind;

        let link = link?;
        let kind = super::clip_popup::kind_label(link.kind);
        let grant_id = match link.kind {
            ClipboardLinkKind::Magnet => self.cloud_grants.issue_magnet(window, session, link.uri),
            _ => self.cloud_grants.issue_link(
                window,
                session,
                mypikpak_domain::cloud::CloudTaskKind::Url,
                link.uri,
            ),
        };
        Some(ClipboardMagnetHit {
            kind: kind.into(),
            grant_id,
            fingerprint: link.fingerprint,
            display_name: link.display_name,
        })
    }

    fn read_clipboard_magnet(&self) -> Option<mypikpak_core::clipboard::MagnetLink> {
        if cfg!(debug_assertions) {
            let injected = lock(&self.clipboard_share_source).clone();
            if let Some(source) = injected {
                return source()
                    .as_deref()
                    .and_then(mypikpak_core::clipboard::parse_magnet_link);
            }
        }
        crate::platform::clipboard::read_magnet()
    }

    /// MAG-1b: enqueue the first magnet found in a launch argument list
    /// (cold-start argv or the single-instance handoff). Returns the number of
    /// entries added, so callers stay free of URI handling.
    pub fn queue_external_magnets<I, S>(&self, args: I) -> usize
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        let Some(link) = mypikpak_core::clipboard::extract_magnet_from_args(args) else {
            return 0;
        };
        let mut pending = lock(&self.pending_external_magnets);
        pending.push_back(link);
        while pending.len() > MAX_PENDING_EXTERNAL_MAGNETS {
            pending.pop_front();
        }
        1
    }

    /// MAG-1c: pop one pending external magnet and turn it into a grant.
    pub fn take_pending_magnet(&self, window: &str, session: &str) -> Option<ClipboardMagnetHit> {
        let link = lock(&self.pending_external_magnets).pop_front();
        self.magnet_hit(window, session, link)
    }

    /// LNK-1: a pending external magnet belongs to the popup section; it never
    /// leaves the queue unless a popup was built for it.
    pub(super) fn pop_pending_external_magnet(
        &self,
    ) -> Option<mypikpak_core::clipboard::MagnetLink> {
        lock(&self.pending_external_magnets).pop_front()
    }

    pub(super) fn requeue_pending_external_magnet(
        &self,
        link: mypikpak_core::clipboard::MagnetLink,
    ) {
        lock(&self.pending_external_magnets).push_front(link);
    }

    pub(super) fn has_pending_external_magnet(&self) -> bool {
        !lock(&self.pending_external_magnets).is_empty()
    }

    /// CLIP-1b/1d: preference-off performs zero clipboard reads; each read is
    /// spaced by the focus throttle; non-matching text is dropped here.
    pub fn clipboard_share_hit(&self, now_ms: i64) -> Option<mypikpak_core::clipboard::ShareLink> {
        if !self.clipboard_share_enabled.load(Ordering::Relaxed) {
            return None;
        }
        if !lock(&self.clipboard_share_throttle).allow(now_ms) {
            return None;
        }
        match self.clipboard_sequence_gate() {
            Some(Some(sequence)) => {
                if self.is_own_clipboard_sequence(sequence)
                    || *lock(&self.clipboard_share_last_seq) == Some(sequence)
                {
                    return None;
                }
                let text = self.read_clipboard_text();
                *lock(&self.clipboard_share_last_seq) = Some(sequence);
                mypikpak_core::clipboard::parse_share_link(&text?)
            }
            _ => {
                let text = self.read_clipboard_text()?;
                mypikpak_core::clipboard::parse_share_link(&text)
            }
        }
    }

    /// CLIP-WIN-1/3: window-backed focus share detection on the UI/STA thread
    /// with the same throttle and sequence short-circuit as the sync form.
    pub async fn clipboard_share_hit_on_window<R: Runtime>(
        &self,
        window: &tauri::WebviewWindow<R>,
        now_ms: i64,
    ) -> Option<mypikpak_core::clipboard::ShareLink> {
        if !self.clipboard_share_enabled.load(Ordering::Relaxed) {
            return None;
        }
        if !lock(&self.clipboard_share_throttle).allow(now_ms) {
            return None;
        }
        match self.clipboard_sequence_gate() {
            Some(Some(sequence)) => {
                if self.is_own_clipboard_sequence(sequence)
                    || *lock(&self.clipboard_share_last_seq) == Some(sequence)
                {
                    return None;
                }
                let text = self.read_clipboard_text_on_window(window).await;
                *lock(&self.clipboard_share_last_seq) = Some(sequence);
                mypikpak_core::clipboard::parse_share_link(&text?)
            }
            _ => {
                let text = self.read_clipboard_text_on_window(window).await?;
                mypikpak_core::clipboard::parse_share_link(&text)
            }
        }
    }

    pub(super) fn read_clipboard_text(&self) -> Option<String> {
        if cfg!(debug_assertions) {
            let injected = lock(&self.clipboard_share_source).clone();
            if let Some(source) = injected {
                return source();
            }
        }
        crate::platform::clipboard::read_text()
    }

    async fn read_clipboard_text_on_window<R: Runtime>(
        &self,
        window: &tauri::WebviewWindow<R>,
    ) -> Option<String> {
        if cfg!(debug_assertions) {
            let injected = lock(&self.clipboard_share_source).clone();
            if let Some(source) = injected {
                return source();
            }
        }
        crate::platform::clipboard::read_text_on_window(window).await
    }

    /// CLIP-WIN-3: `None` disables the sequence check (a test injected
    /// clipboard text but no sequence source); `Some(seq)` lets an unchanged
    /// counter skip the read.
    pub(super) fn is_sequence_injected(&self) -> bool {
        cfg!(debug_assertions) && lock(&self.clipboard_sequence_source).is_some()
    }

    pub(super) fn clipboard_sequence_gate(&self) -> Option<Option<u32>> {
        let text_injected = cfg!(debug_assertions) && lock(&self.clipboard_share_source).is_some();
        let sequence_injected = self.is_sequence_injected();
        if sequence_injected || !text_injected {
            Some(self.current_clipboard_sequence())
        } else {
            None
        }
    }

    pub(super) fn current_clipboard_sequence(&self) -> Option<u32> {
        if cfg!(debug_assertions) {
            let injected = lock(&self.clipboard_sequence_source).clone();
            if let Some(source) = injected {
                return source();
            }
        }
        crate::platform::clipboard::sequence_number()
    }

    /// Debug-only test seam (mirrors `clipboard_fail_once`): substitutes the
    /// platform clipboard so tests can count reads without touching the
    /// user's real clipboard.
    #[doc(hidden)]
    pub fn set_clipboard_share_source(
        &self,
        source: impl Fn() -> Option<String> + Send + Sync + 'static,
    ) {
        *lock(&self.clipboard_share_source) = Some(Arc::new(source));
    }

    /// Debug-only test seam for CLIP-WIN-3: injects the clipboard change
    /// counter so sequence short-circuits stay deterministic.
    #[doc(hidden)]
    pub fn set_clipboard_sequence_source(
        &self,
        source: impl Fn() -> Option<u32> + Send + Sync + 'static,
    ) {
        *lock(&self.clipboard_sequence_source) = Some(Arc::new(source));
    }

    pub fn read_wallpaper_token(
        &self,
        token: &str,
    ) -> Result<Option<(Vec<u8>, &'static str)>, DomainError> {
        let Some(store) = &self.wallpaper_store else {
            return Ok(None);
        };
        store.read_by_token(token)
    }

    pub async fn read_wallpaper_token_async(
        &self,
        token: &str,
    ) -> Result<Option<(Vec<u8>, &'static str)>, DomainError> {
        let Some(store) = &self.wallpaper_store else {
            return Ok(None);
        };
        store.read_by_token_async(token).await
    }

    pub fn mark_wallpaper_committed(&self, token: &str) {
        if let Some(store) = &self.wallpaper_store {
            store.mark_committed(token);
        }
    }

    pub fn resolve_torrent_grant(
        &self,
        token: &str,
        window: &str,
        session: &str,
    ) -> Result<(String, String), DomainError> {
        match self.cloud_grants.resolve(token, window, session)? {
            ResolvedCloudGrant::Torrent {
                display_name,
                magnet,
            } => Ok((display_name, magnet)),
            ResolvedCloudGrant::Magnet { .. } | ResolvedCloudGrant::Link { .. } => {
                Err(DomainError::InvalidInput)
            }
        }
    }

    pub fn resolve_magnet_grant(
        &self,
        token: &str,
        window: &str,
        session: &str,
    ) -> Result<String, DomainError> {
        match self.cloud_grants.resolve(token, window, session)? {
            ResolvedCloudGrant::Magnet { text } => Ok(text),
            ResolvedCloudGrant::Torrent { .. } | ResolvedCloudGrant::Link { .. } => {
                Err(DomainError::InvalidInput)
            }
        }
    }

    pub fn resolve_cloud_link_grant(
        &self,
        token: &str,
        window: &str,
        session: &str,
        expected_kind: mypikpak_domain::cloud::CloudTaskKind,
    ) -> Result<String, DomainError> {
        match self.cloud_grants.resolve(token, window, session)? {
            ResolvedCloudGrant::Magnet { text }
                if expected_kind == mypikpak_domain::cloud::CloudTaskKind::Magnet =>
            {
                Ok(text)
            }
            ResolvedCloudGrant::Link { kind, text } if kind == expected_kind => Ok(text),
            other => {
                let held = match other {
                    ResolvedCloudGrant::Torrent { .. } => "torrent",
                    ResolvedCloudGrant::Magnet { .. } => "magnet",
                    ResolvedCloudGrant::Link { .. } => "link",
                };
                let message =
                    format!("grant_rejected reason=kind held={held} expected={expected_kind:?}");
                diag::log_event(
                    diag::LogLevel::Warn,
                    "cloud",
                    &diag::DiagEvent {
                        op: "legacy",
                        code: "-",
                        elapsed_ms: None,
                        fields: &[("msg", message.as_str())],
                    },
                );
                Err(DomainError::InvalidInput)
            }
        }
    }

    /// CLD-PV (R11): production installs the converter over the scrape client;
    /// the fake assembly installs its own source.
    pub(super) fn install_link_preview(&mut self, source: Arc<dyn LinkPreviewSource>) {
        *lock(&self.link_preview_source) = Some(source);
    }

    #[doc(hidden)]
    pub fn set_link_preview_source(&self, source: Arc<dyn LinkPreviewSource>) {
        *lock(&self.link_preview_source) = Some(source);
    }

    #[doc(hidden)]
    pub fn set_link_preview_enabled(&self, enabled: bool) {
        self.link_preview_enabled.store(enabled, Ordering::Relaxed);
    }

    /// CLD-PV (PV-CR-9): the session commit loop drops every preview cached for
    /// the previous account on logout/switch.
    pub(crate) fn clear_link_preview_cache(&self) {
        self.link_preview_cache.clear();
    }

    fn preview_link(&self) -> Option<Arc<dyn LinkPreviewSource>> {
        lock(&self.link_preview_source).clone()
    }

    /// CLD-PV-2/3 (R6/R10): resolve the grant (never consumed), join the
    /// third-party preview with CLD-09 under one 5 s deadline, cache by
    /// (window, grant) once the preview switch is on.
    pub(crate) async fn link_preview(
        &self,
        window: &str,
        session: &str,
        grant_id: &str,
    ) -> Result<crate::wiring::preview::LinkPreviewResult, DomainError> {
        let link = match self.cloud_grants.resolve(grant_id, window, session)? {
            ResolvedCloudGrant::Torrent { .. } => {
                return Ok(crate::wiring::preview::LinkPreviewResult {
                    preview: None,
                    status: ResourceStatus::Ok,
                    outcome: "unknown",
                });
            }
            ResolvedCloudGrant::Magnet { text } | ResolvedCloudGrant::Link { text, .. } => text,
        };
        if !self.link_preview_enabled.load(Ordering::Relaxed) {
            return Ok(crate::wiring::preview::LinkPreviewResult {
                preview: None,
                status: self.resource_status_within_budget(session, &link).await,
                outcome: "disabled",
            });
        }
        let source = self.preview_link();
        let key = (window.to_owned(), grant_id.to_owned());
        Ok(self
            .link_preview_cache
            .get_or_fetch(key, || async {
                // R5: one 5 s deadline for both legs; each leg keeps its own
                // adapter timeout underneath.
                let service = LinkPreviewService::new(source);
                let joined = tokio::time::timeout(limits::LINK_PREVIEW_TIMEOUT, async {
                    tokio::join!(
                        service.preview(&link),
                        self.cloud.resource_status(session, &link),
                    )
                })
                .await;
                let (outcome, status) = match joined {
                    Ok((outcome, Ok(status))) => (outcome, status),
                    Ok((outcome, Err(_))) => (outcome, ResourceStatus::Other),
                    Err(_) => (LinkPreviewOutcome::Failed, ResourceStatus::Other),
                };
                let (preview, outcome) = match outcome {
                    LinkPreviewOutcome::Found(preview) => (Some(preview), "ok"),
                    LinkPreviewOutcome::Missing => (None, "unknown"),
                    LinkPreviewOutcome::Disabled => (None, "disabled"),
                    LinkPreviewOutcome::Failed => (None, "failed"),
                };
                crate::wiring::preview::LinkPreviewResult {
                    preview,
                    status,
                    outcome,
                }
            })
            .await)
    }

    async fn resource_status_within_budget(&self, session: &str, link: &str) -> ResourceStatus {
        match tokio::time::timeout(
            limits::LINK_PREVIEW_TIMEOUT,
            self.cloud.resource_status(session, link),
        )
        .await
        {
            Ok(Ok(status)) => status,
            // CLD-09 never blocks a submission: timeout and provider failure
            // both read as `unknown`.
            Ok(Err(_)) | Err(_) => ResourceStatus::Other,
        }
    }

    pub fn diag_report<T>(
        &self,
        operation: &'static str,
        started: Instant,
        result: &Result<T, IpcError>,
    ) {
        diag::report(operation, started, result);
    }
}
