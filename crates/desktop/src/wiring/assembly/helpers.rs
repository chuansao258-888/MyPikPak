use super::*;
use std::sync::Arc;

use super::super::state::AppState;
use super::super::{
    assemblies::{DesktopUploads, SearchAssembly, TransferAssembly},
    settings::SettingsAssembly,
};
use mypikpak_core::{
    capability::CatalogError,
    cloud::ports::{ArchiveRemote, CloudRemote},
    drive::DriveRemote,
    session::{AuthRemote, CredentialStore},
    share::ShareRemote,
    trash::{TokenSource, TrashRemote},
};
impl AppState {
    #[allow(clippy::too_many_arguments)]
    pub(in crate::wiring) fn with_full_services(
        instance: String,
        remote: Option<Arc<dyn AuthRemote>>,
        store: Arc<dyn CredentialStore>,
        login_enabled: bool,
        drive: Option<Arc<dyn DriveRemote>>,
        transfers: TransferAssembly,
        trash: Option<Arc<dyn TrashRemote>>,
        token_source: Option<TokenSource>,
        share: Option<Arc<dyn ShareRemote>>,
        uploads: Option<DesktopUploads>,
        cloud: Option<Arc<dyn CloudRemote>>,
        archive: Option<Arc<dyn ArchiveRemote>>,
        search: SearchAssembly,
    ) -> Result<Self, CatalogError> {
        Self::with_all_services(
            instance,
            remote,
            store,
            login_enabled,
            drive,
            transfers,
            ServiceAssemblies::fake_without_media(
                search,
                SettingsAssembly::in_memory(),
                None,
                None,
                super::super::playback::PlaybackAssembly::disabled(None),
                trash,
                token_source,
                share,
                uploads,
                cloud,
                archive,
            ),
        )
    }

    pub(in crate::wiring) fn with_all_services(
        instance: String,
        remote: Option<Arc<dyn AuthRemote>>,
        store: Arc<dyn CredentialStore>,
        login_enabled: bool,
        drive: Option<Arc<dyn DriveRemote>>,
        transfers: TransferAssembly,
        services: ServiceAssemblies,
    ) -> Result<Self, CatalogError> {
        Self::with_all_services_with_catalog(
            instance,
            remote,
            store,
            login_enabled,
            drive,
            transfers,
            services,
            CATALOG,
        )
    }
}
