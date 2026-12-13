use super::*;
use std::sync::Arc;

use super::super::state::AppState;
use super::super::{
    assemblies::{DesktopUploads, SearchAssembly, TransferAssembly},
    settings::{InMemoryPreferenceStore, SettingsAssembly},
};
use crate::platform::notifications::WindowsNotificationPort;
use mypikpak_core::{
    capability::{AdapterKind, CatalogError},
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
            ServiceAssemblies {
                adapter_kind: AdapterKind::Fake,
                trash,
                token_source,
                share,
                uploads,
                cloud,
                archive,
                search,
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
                playback: super::super::playback::PlaybackAssembly::disabled(None),
                display_store: None,
                pin_store: None,
                collection_store: None,
                library_store: None,
                thumbnail_remote: None,
                thumbnail_link_store: None,
                thumbnail_data_dir: None,
            },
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
