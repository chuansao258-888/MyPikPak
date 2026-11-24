use std::sync::Arc;

use mypikpak_core::{
    drive::DriveRemote,
    search::{ObservedDriveRemote, ObservedTrashRemote, SearchService},
    trash::TrashRemote,
};

pub(super) type ObservedRemotes = (Option<Arc<dyn DriveRemote>>, Option<Arc<dyn TrashRemote>>);

/// Wraps `drive` and `trash` ports with search write-through / browse-diff /
/// L3-trigger / L4-repair observers (M7-R3).
pub(super) fn observe_remotes(
    drive: Option<Arc<dyn DriveRemote>>,
    trash: Option<Arc<dyn TrashRemote>>,
    search: &Arc<SearchService>,
) -> ObservedRemotes {
    let drive = drive.map(|inner| {
        Arc::new(ObservedDriveRemote::new(inner, search.clone())) as Arc<dyn DriveRemote>
    });
    let trash = trash.map(|inner| {
        Arc::new(ObservedTrashRemote::new(inner, search.clone())) as Arc<dyn TrashRemote>
    });
    (drive, trash)
}
