//! Narrow service bundle passed to every control area.

use std::sync::Arc;

use crate::wiring::AppState;

use super::write::{
    AppCloud, AppCollections, AppDrive, AppExtras, AppFind, AppLibrary, AppOrganize, AppScrape,
    AppShares, AppSubtitle, AppTransfers, AppTrash, AppUpload, CloudContext, CollectionsContext,
    DriveContext, ExtrasContext, FindContext, LibraryContext, OrganizeContext, ScrapeContext,
    SharesContext, SubtitleContext, TransfersContext, TrashContext, UploadContext,
};

/// Authenticated session identity handed to each area `run` function.
#[derive(Clone, Copy, Debug)]
pub struct Call<'a> {
    pub session_id: &'a str,
    pub account_scope: &'a str,
}

/// One `Arc<dyn <Area>Context>` per control area.
pub struct Areas {
    pub drive: Arc<dyn DriveContext>,
    pub trash: Arc<dyn TrashContext>,
    pub find: Arc<dyn FindContext>,
    pub extras: Arc<dyn ExtrasContext>,
    pub transfers: Arc<dyn TransfersContext>,
    pub upload: Arc<dyn UploadContext>,
    pub cloud: Arc<dyn CloudContext>,
    pub library: Arc<dyn LibraryContext>,
    pub scrape: Arc<dyn ScrapeContext>,
    pub organize: Arc<dyn OrganizeContext>,
    pub collections: Arc<dyn CollectionsContext>,
    pub shares: Arc<dyn SharesContext>,
    pub subtitle: Arc<dyn SubtitleContext>,
}

impl Areas {
    // reuse-ignore: builds every area adapter from AppState Arcs once at pipe start
    pub fn from_state(state: &AppState) -> Self {
        Self {
            drive: Arc::new(AppDrive::from_state(state)),
            trash: Arc::new(AppTrash::from_state(state)),
            find: Arc::new(AppFind::from_state(state)),
            extras: Arc::new(AppExtras::from_state(state)),
            transfers: Arc::new(AppTransfers::from_state(state)),
            upload: Arc::new(AppUpload::from_state(state)),
            cloud: Arc::new(AppCloud::from_state(state)),
            library: Arc::new(AppLibrary::from_state(state)),
            scrape: Arc::new(AppScrape::from_state(state)),
            organize: Arc::new(AppOrganize::from_state(state)),
            collections: Arc::new(AppCollections::from_state(state)),
            shares: Arc::new(AppShares::from_state(state)),
            subtitle: Arc::new(AppSubtitle::from_state(state)),
        }
    }
}
