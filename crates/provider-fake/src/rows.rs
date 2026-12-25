//! The one parser for synthetic TSV columns. A malformed row yields `None` and is
//! skipped; the parity test of each module pins that every shipped row parses.

use mypikpak_domain::drive::{DriveEntry, EntryCategory, EntryId, EntryKind, FilterCategory};

pub(crate) fn category(value: &str) -> Option<EntryCategory> {
    match value {
        "folder" => Some(EntryCategory::Folder),
        "video" => Some(EntryCategory::Video),
        "image" => Some(EntryCategory::Image),
        "audio" => Some(EntryCategory::Audio),
        "doc" => Some(EntryCategory::Doc),
        "archive" => Some(EntryCategory::Archive),
        "other" => Some(EntryCategory::Other),
        _ => None,
    }
}

/// Empty column = unknown size (`Some(None)`); unparseable = malformed (`None`).
pub(crate) fn size(value: &str) -> Option<Option<u64>> {
    if value.is_empty() {
        return Some(None);
    }
    value.parse().ok().map(Some)
}

/// One `account parent id name category size time starred` row of a tree fixture,
/// plus whatever trailing columns that fixture adds.
pub(crate) struct TreeRow<'a> {
    pub(crate) account: &'a str,
    pub(crate) parent: &'a str,
    pub(crate) entry: DriveEntry,
    pub(crate) extra: Vec<&'a str>,
}

// reuse-ignore: parses one fixture row and returns the domain DriveEntry itself
pub(crate) fn tree_row(line: &str) -> Option<TreeRow<'_>> {
    let columns: Vec<_> = line.split('\t').collect();
    let [
        account,
        parent,
        id,
        name,
        kind,
        bytes,
        time,
        starred,
        ref extra @ ..,
    ] = columns[..]
    else {
        return None;
    };
    let category = category(kind)?;
    let is_image = category == EntryCategory::Image;
    let time = (!time.is_empty()).then(|| time.to_owned());
    Some(TreeRow {
        account,
        parent,
        entry: DriveEntry {
            width: is_image.then_some(1920),
            height: is_image.then_some(1080),
            id: EntryId(id.into()),
            name: name.into(),
            kind: if category == EntryCategory::Folder {
                EntryKind::Folder
            } else {
                EntryKind::File
            },
            category,
            size_bytes: size(bytes)?,
            content_hash: None,
            modified_at: time.clone(),
            created_at: time,
            starred: starred == "1",
        },
        extra: extra.to_vec(),
    })
}

/// Shared provider-fake category filter for drive and trash listings.
pub(crate) fn matches_filter_category(
    filter: FilterCategory,
    kind: EntryKind,
    category: EntryCategory,
) -> bool {
    match filter {
        FilterCategory::All => true,
        FilterCategory::Folder => kind == EntryKind::Folder,
        FilterCategory::Video => category == EntryCategory::Video,
        FilterCategory::File => kind == EntryKind::File,
    }
}
