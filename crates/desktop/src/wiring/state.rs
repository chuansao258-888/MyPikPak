use std::{
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::Instant,
};

use mypikpak_core::{
    capability::CapabilityService,
    cloud::CloudService,
    drive::DriveService,
    search::SearchService,
    session::SessionService,
    share::ShareService,
    transfers::{Destination, TransferService, UPLOAD_ENQUEUE_OPERATION},
    trash::TrashService,
};
use mypikpak_domain::{error::DomainError, transfers::UploadCandidate};
use tauri::Runtime;

use super::{assembly::UploadPicker, streams::WindowStreams};
use crate::{
    ipc::{dto::CapabilitySnapshotDto, error::IpcError},
    platform::{
        diag,
        pickers::{CloudGrants, DestinationRegistry, DirectoryPicker, ResolvedCloudGrant},
        upload_fs::{NativeSources, scan_paths},
    },
};

pub struct AppState {
    pub(super) capability: Arc<CapabilityService>,
    pub(super) capability_reads: AtomicUsize,
    pub session: Arc<SessionService>,
    pub drive: Arc<DriveService>,
    pub trash: TrashService,
    pub share: Arc<ShareService>,
    pub search: Arc<SearchService>,
    pub(super) clipboard_fail_once: AtomicBool,
    pub streams: WindowStreams,
    pub transfer: Arc<TransferService>,
    pub cloud: Arc<CloudService>,
    pub cloud_grants: Arc<CloudGrants>,
    pub destinations: Arc<DestinationRegistry>,
    pub picker: Arc<dyn DirectoryPicker>,
    pub(super) default_directory: Option<(PathBuf, String)>,
    pub(super) upload_sources: Arc<NativeSources>,
    pub(super) upload_picker: Option<UploadPicker>,
    pub(super) close_guard: Mutex<mypikpak_core::desktop_policy::CloseGuard>,
}

impl AppState {
    pub fn copy_share_text<R: Runtime>(
        &self,
        window: &tauri::WebviewWindow<R>,
        value: &str,
    ) -> bool {
        if cfg!(debug_assertions) && self.clipboard_fail_once.swap(false, Ordering::Relaxed) {
            return false;
        }
        crate::platform::clipboard::write(window, value)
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
        self.transfer.with_upload_session(expected, epoch, || {
            self.upload_sources.issue(expected, selections)
        })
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

    pub fn default_destination(&self) -> Result<(PathBuf, String), DomainError> {
        match self.default_directory.clone() {
            Some(directory) => Ok(directory),
            None => crate::platform::pickers::default_download_directory(),
        }
    }

    pub async fn pick_torrent_display<R: Runtime>(
        &self,
        window: &tauri::WebviewWindow<R>,
    ) -> Result<Option<String>, DomainError> {
        let Some(path) = crate::platform::pickers::pick_torrent(window).await? else {
            return Ok(None);
        };
        path.file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .filter(|name| !name.is_empty())
            .ok_or(DomainError::DriveInvalidResponse)
            .map(Some)
    }

    pub fn issue_torrent_grant(&self, window: &str, session: &str, display_name: String) -> String {
        self.cloud_grants
            .issue_torrent(window, session, display_name)
    }

    pub fn clipboard_magnet_grant(&self, window: &str, session: &str) -> Option<String> {
        let text = crate::platform::clipboard::read_magnet()?;
        Some(self.cloud_grants.issue_magnet(window, session, text))
    }

    pub fn resolve_torrent_grant(
        &self,
        token: &str,
        window: &str,
        session: &str,
    ) -> Result<String, DomainError> {
        match self.cloud_grants.resolve(token, window, session)? {
            ResolvedCloudGrant::Torrent { display_name } => Ok(display_name),
            ResolvedCloudGrant::Magnet { .. } => Err(DomainError::InvalidInput),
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
            ResolvedCloudGrant::Torrent { .. } => Err(DomainError::InvalidInput),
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
