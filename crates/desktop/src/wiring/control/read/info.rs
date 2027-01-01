//! `info` command: resolves one item and returns its row (CLI-R9).

use mypikpak_core::drive::resolve::ResolvedPath;
use mypikpak_domain::{
    control::{ControlData, ControlOutcome, EntryRow},
    drive::EntryCategory,
};

use super::{ReadContext, detail_path, entry_to_row, resolve_error_to_control};

// reuse-ignore: resolves one item and returns its row; ls::run lists a folder
pub async fn run(ctx: &dyn ReadContext, session_id: &str, item: &str) -> (ControlOutcome, u64) {
    let entry = match ctx.resolve_for_read(session_id, item).await {
        Ok(ResolvedPath::Root) => {
            return (
                ControlOutcome::Data(ControlData::Entry(EntryRow {
                    id: None,
                    name: "/".to_owned(),
                    category: EntryCategory::Folder,
                    path: Some("/".to_owned()),
                    size_bytes: None,
                    modified_at: None,
                    purge_at: None,
                    old_path: None,
                    starred: None,
                })),
                1,
            );
        }
        Ok(ResolvedPath::Entry(entry)) => entry,
        Err(error) => return (ControlOutcome::Error(resolve_error_to_control(error)), 0),
    };

    let path = match ctx.get_entry(session_id, &entry.id).await {
        Ok(detail) => Some(detail_path(&detail)),
        Err(_) => item.starts_with('/').then(|| item.to_owned()),
    };
    (
        ControlOutcome::Data(ControlData::Entry(entry_to_row(&entry, path))),
        1,
    )
}
