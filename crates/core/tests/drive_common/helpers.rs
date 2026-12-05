use super::*;
pub fn entry(name: &str, kind: EntryKind) -> DriveEntry {
    DriveEntry {
        width: None,
        height: None,
        id: EntryId(name.into()),
        name: name.into(),
        kind,
        category: EntryCategory::Other,
        size_bytes: None,
        content_hash: None,
        modified_at: None,
        created_at: None,
        starred: false,
    }
}

pub fn detail(
    id: &str,
    name: &str,
    kind: EntryKind,
    starred: bool,
    parent: Option<&str>,
) -> DriveEntryDetail {
    DriveEntryDetail {
        entry: DriveEntry {
            width: None,
            height: None,
            id: EntryId(id.into()),
            name: name.into(),
            kind,
            category: EntryCategory::Doc,
            size_bytes: Some(1),
            content_hash: None,
            modified_at: None,
            created_at: None,
            starred,
        },
        location_path: parent
            .into_iter()
            .map(|p| DriveAncestor {
                id: Some(EntryId(p.into())),
                name: p.into(),
            })
            .collect(),
        created_at: None,
        folder_stats: None,
        add_source: None,
        source_link: None,
    }
}

pub fn ok(id: &str, name: &str, outcome: MutationOutcome) -> BatchItemResult {
    BatchItemResult {
        entry_id: EntryId(id.into()),
        name: name.into(),
        outcome,
        final_name: None,
        code: None,
        receipt: None,
    }
}
pub fn eid(id: &str) -> EntryId {
    EntryId(id.into())
}
