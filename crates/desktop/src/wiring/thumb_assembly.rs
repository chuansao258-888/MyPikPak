use std::{path::PathBuf, sync::Arc};

use mypikpak_core::{
    capability::CatalogError,
    drive::{DriveRemote, ThumbnailContentRemote},
    session::{AuthRemote, CredentialStore},
};

use super::{
    assemblies::{SearchAssembly, TransferAssembly},
    assembly::ServiceAssemblies,
    playback::PlaybackAssembly,
    settings::SettingsAssembly,
    state::AppState,
};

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
            {
                let mut services = ServiceAssemblies::fake_without_media(
                    SearchAssembly::disabled(),
                    SettingsAssembly::in_memory(),
                    None,
                    None,
                    PlaybackAssembly::disabled(None),
                    None,
                    None,
                    None,
                    None,
                    None,
                    None,
                );
                services.thumbnail_remote = thumbnail_remote;
                services.thumbnail_link_store = thumbnail_link_store;
                services.thumbnail_data_dir = thumbnail_data_dir;
                services
            },
        )
    }
}
