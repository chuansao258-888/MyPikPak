use std::{path::PathBuf, sync::Arc};

use mypikpak_core::{
    capability::{AdapterKind, CatalogError},
    drive::{DriveRemote, ThumbnailContentRemote},
    session::{AuthRemote, CredentialStore},
};

use super::{
    assemblies::{SearchAssembly, TransferAssembly},
    assembly::ServiceAssemblies,
    playback::PlaybackAssembly,
    settings::{InMemoryPreferenceStore, SettingsAssembly},
    state::AppState,
};
use crate::platform::notifications::WindowsNotificationPort;

impl AppState {
    /// R59-F: assembly with a live thumbnail remote (and optional disk-cache
    /// directory) wired alongside the drive service; used by the thumbnail
    /// protocol tests.
    pub fn with_thumbnail_services(
        instance: String,
        remote: Option<Arc<dyn AuthRemote>>,
        store: Arc<dyn CredentialStore>,
        drive: Arc<dyn DriveRemote>,
        thumbnail_remote: Option<Arc<dyn ThumbnailContentRemote>>,
        thumbnail_data_dir: Option<PathBuf>,
        thumbnail_link_store: Option<Arc<dyn mypikpak_core::thumbnails::ThumbnailLinkStore>>,
    ) -> Result<Self, CatalogError> {
        Self::with_all_services(
            instance,
            remote,
            store,
            true,
            Some(drive),
            TransferAssembly::disabled(),
            ServiceAssemblies {
                adapter_kind: AdapterKind::Fake,
                trash: None,
                token_source: None,
                share: None,
                uploads: None,
                cloud: None,
                archive: None,
                search: SearchAssembly::disabled(),
                page_snapshots: None,
                settings: SettingsAssembly {
                    store: Arc::new(InMemoryPreferenceStore::default()),
                    secrets: None,
                    login_item: None,
                    magnet_protocol: None,
                    notifications: Some(Arc::new(WindowsNotificationPort::new())),
                    wallpaper: None,
                    proxy_tester: None,
                    proxy_consumer: None,
                    update_feed: None,
                },
                wallpaper_store: None,
                account_remote: None,
                playback: PlaybackAssembly::disabled(None),
                display_store: None,
                pin_store: None,
                collection_store: None,
                library_store: None,
                thumbnail_remote,
                thumbnail_link_store,
                thumbnail_data_dir,
            },
        )
    }
}
