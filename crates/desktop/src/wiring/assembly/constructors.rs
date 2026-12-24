use std::sync::Arc;

use super::super::assemblies::{DesktopUploads, SearchAssembly, TransferAssembly};
use super::super::state::AppState;
use mypikpak_core::{
    capability::CatalogError,
    cloud::ports::{ArchiveRemote, CloudRemote},
    drive::DriveRemote,
    session::{AuthRemote, CredentialStore},
    share::ShareRemote,
    trash::{TokenSource, TrashRemote},
};
#[cfg(any(debug_assertions, feature = "dev-fake"))]
use mypikpak_provider_fake::auth::FakeAuth;
impl AppState {
    pub fn with_share(
        store: Arc<dyn CredentialStore>,
        drive: Arc<dyn DriveRemote>,
        share: Option<Arc<dyn ShareRemote>>,
        token_source: TokenSource,
    ) -> Result<Self, CatalogError> {
        #[cfg(any(debug_assertions, feature = "dev-fake"))]
        let auth: Option<Arc<dyn AuthRemote>> = Some(Arc::new(FakeAuth::default()));
        #[cfg(not(any(debug_assertions, feature = "dev-fake")))]
        let auth = None;
        Self::with_full_services(
            "share-test".into(),
            auth,
            store,
            true,
            Some(drive),
            TransferAssembly::disabled(),
            None,
            Some(token_source),
            share,
            None,
            None,
            None,
            SearchAssembly::disabled(),
        )
    }
    pub fn with_session(
        instance: String,
        remote: Option<Arc<dyn AuthRemote>>,
        store: Arc<dyn CredentialStore>,
        login_enabled: bool,
    ) -> Result<Self, CatalogError> {
        Self::with_full_services(
            instance,
            remote,
            store,
            login_enabled,
            None,
            TransferAssembly::disabled(),
            None,
            None,
            None,
            None,
            None,
            None,
            SearchAssembly::disabled(),
        )
    }

    pub fn with_drive(
        instance: String,
        remote: Option<Arc<dyn AuthRemote>>,
        store: Arc<dyn CredentialStore>,
        login_enabled: bool,
        drive: Option<Arc<dyn DriveRemote>>,
    ) -> Result<Self, CatalogError> {
        Self::with_services(instance, remote, store, login_enabled, drive, None, None)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn with_services(
        instance: String,
        remote: Option<Arc<dyn AuthRemote>>,
        store: Arc<dyn CredentialStore>,
        login_enabled: bool,
        drive: Option<Arc<dyn DriveRemote>>,
        trash: Option<Arc<dyn TrashRemote>>,
        token_source: Option<TokenSource>,
    ) -> Result<Self, CatalogError> {
        Self::with_full_services(
            instance,
            remote,
            store,
            login_enabled,
            drive,
            TransferAssembly::disabled(),
            trash,
            token_source,
            None,
            None,
            None,
            None,
            SearchAssembly::disabled(),
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn with_transfers(
        instance: String,
        remote: Option<Arc<dyn AuthRemote>>,
        store: Arc<dyn CredentialStore>,
        login_enabled: bool,
        drive: Option<Arc<dyn DriveRemote>>,
        transfers: TransferAssembly,
    ) -> Result<Self, CatalogError> {
        Self::with_full_services(
            instance,
            remote,
            store,
            login_enabled,
            drive,
            transfers,
            None,
            None,
            None,
            None,
            None,
            None,
            SearchAssembly::disabled(),
        )
    }

    pub fn with_upload_services(
        instance: String,
        remote: Arc<dyn AuthRemote>,
        store: Arc<dyn CredentialStore>,
        drive: Arc<dyn DriveRemote>,
        transfers: TransferAssembly,
        uploads: DesktopUploads,
    ) -> Result<Self, CatalogError> {
        Self::with_full_services(
            instance,
            Some(remote),
            store,
            true,
            Some(drive),
            transfers,
            None,
            None,
            None,
            Some(uploads),
            None,
            None,
            SearchAssembly::disabled(),
        )
    }

    /// `search` carries the local index a tar pack refreshes (LC-5).
    #[allow(clippy::too_many_arguments)]
    pub fn with_cloud_services(
        instance: String,
        remote: Arc<dyn AuthRemote>,
        store: Arc<dyn CredentialStore>,
        drive: Arc<dyn DriveRemote>,
        transfers: TransferAssembly,
        cloud: Option<Arc<dyn CloudRemote>>,
        archive: Option<Arc<dyn ArchiveRemote>>,
        search: SearchAssembly,
    ) -> Result<Self, CatalogError> {
        Self::with_full_services(
            instance,
            Some(remote),
            store,
            true,
            Some(drive),
            transfers,
            None,
            None,
            None,
            None,
            cloud,
            archive,
            search,
        )
    }

    /// M7a assembly: drive facets plus the generation-based search service.
    pub fn with_search_services(
        instance: String,
        store: Arc<dyn CredentialStore>,
        drive: Arc<dyn DriveRemote>,
        share: Option<Arc<dyn ShareRemote>>,
        search: SearchAssembly,
    ) -> Result<Self, CatalogError> {
        #[cfg(any(debug_assertions, feature = "dev-fake"))]
        let auth: Option<Arc<dyn AuthRemote>> = Some(Arc::new(FakeAuth::default()));
        #[cfg(not(any(debug_assertions, feature = "dev-fake")))]
        let auth = None;
        Self::with_full_services(
            instance,
            auth,
            store,
            true,
            Some(drive),
            TransferAssembly::disabled(),
            None,
            None,
            share,
            None,
            None,
            None,
            search,
        )
    }
}
