use std::{path::PathBuf, sync::Arc};

use mypikpak_core::{
    account::AccountRemote,
    cloud::ports::{ArchiveRemote, CloudRemote},
    drive::{FolderDisplayStore, ThumbnailContentRemote},
    share::ShareRemote,
    trash::TokenSource,
};

use super::super::{
    assemblies::{DesktopUploads, SearchAssembly},
    playback::PlaybackAssembly,
    settings::SettingsAssembly,
};
use crate::platform::wallpaper::WindowsWallpaperStore;

pub(in crate::wiring) struct ServiceAssemblies {
    pub(in crate::wiring) adapter_kind: mypikpak_core::capability::AdapterKind,
    pub(in crate::wiring) trash: Option<Arc<dyn mypikpak_core::trash::TrashRemote>>,
    pub(in crate::wiring) token_source: Option<TokenSource>,
    pub(in crate::wiring) share: Option<Arc<dyn ShareRemote>>,
    pub(in crate::wiring) uploads: Option<DesktopUploads>,
    pub(in crate::wiring) cloud: Option<Arc<dyn CloudRemote>>,
    pub(in crate::wiring) archive: Option<Arc<dyn ArchiveRemote>>,
    pub(in crate::wiring) search: SearchAssembly,
    pub(in crate::wiring) page_snapshots:
        Option<Arc<dyn mypikpak_core::page_snapshot::PageSnapshotStore>>,
    pub(in crate::wiring) settings: SettingsAssembly,
    pub(in crate::wiring) wallpaper_store: Option<Arc<WindowsWallpaperStore>>,
    pub(in crate::wiring) account_remote: Option<Arc<dyn AccountRemote>>,
    pub(in crate::wiring) playback: PlaybackAssembly,
    pub(in crate::wiring) display_store: Option<Arc<dyn FolderDisplayStore>>,
    pub(in crate::wiring) pin_store: Option<Arc<dyn mypikpak_core::drive::LocalPinStore>>,
    pub(in crate::wiring) collection_store:
        Option<Arc<dyn mypikpak_core::collections::CollectionStore>>,
    pub(in crate::wiring) library_store: Option<Arc<dyn mypikpak_core::library::LibraryStore>>,
    pub(in crate::wiring) thumbnail_remote: Option<Arc<dyn ThumbnailContentRemote>>,
    /// THC-B12 (TL-PR-5): persisted thumbnail links for the clear paths
    /// (THC-B07, logout); `None` in the fake assembly.
    pub(in crate::wiring) thumbnail_link_store:
        Option<Arc<dyn mypikpak_core::thumbnails::ThumbnailLinkStore>>,
    pub(in crate::wiring) thumbnail_data_dir: Option<PathBuf>,
}
