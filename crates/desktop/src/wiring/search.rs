use std::sync::Arc;

use mypikpak_core::{
    drive::DriveRemote,
    search::{ObservedDriveRemote, ObservedTrashRemote, SearchService},
    trash::TrashRemote,
};

/// UPL-PR-2: also hands out the concrete observed drive so the session commit
/// loop can point the upload completion slot at it.
pub(super) type ObservedRemotes = (
    Option<Arc<dyn DriveRemote>>,
    Option<Arc<dyn TrashRemote>>,
    Option<Arc<ObservedDriveRemote>>,
);

/// Wraps `drive` and `trash` ports with search write-through / browse-diff /
/// L3-trigger / L4-repair observers (M7-R3).
pub(super) fn observe_remotes(
    drive: Option<Arc<dyn DriveRemote>>,
    trash: Option<Arc<dyn TrashRemote>>,
    search: &Arc<SearchService>,
) -> ObservedRemotes {
    let mut observed_drive = None;
    let drive = drive.map(|inner| {
        let observed = Arc::new(ObservedDriveRemote::new(inner, search.clone()));
        observed_drive = Some(observed.clone());
        observed as Arc<dyn DriveRemote>
    });
    let trash = trash.map(|inner| {
        Arc::new(ObservedTrashRemote::new(inner, search.clone())) as Arc<dyn TrashRemote>
    });
    (drive, trash, observed_drive)
}
