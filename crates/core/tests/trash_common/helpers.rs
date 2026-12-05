use super::*;

pub fn eid(id: &str) -> EntryId {
    EntryId(id.into())
}

pub fn ok(id: &str, name: &str, outcome: MutationOutcome) -> BatchItemResult {
    BatchItemResult {
        entry_id: eid(id),
        name: name.into(),
        outcome,
        final_name: None,
        code: None,
        receipt: None,
    }
}

pub fn trash_item(id: &str, name: &str) -> TrashEntry {
    TrashEntry {
        id: eid(id),
        name: name.into(),
        kind: EntryKind::File,
        category: EntryCategory::Doc,
        size_bytes: None,
        deleted_at: None,
        original_parent_id: None,
        original_path_label: "全部文件".into(),
        retention_label: None,
    }
}

pub fn page(items: Vec<TrashEntry>, next: Option<String>) -> TrashPage {
    TrashPage {
        items,
        next_cursor: next,
    }
}

pub fn script_discovery(spy: &TrashSpy, counts: &[usize]) {
    let total = counts.len();
    for (index, count) in counts.iter().enumerate() {
        let items = (0..*count)
            .map(|n| trash_item(&format!("t{index}-{n}"), &format!("t{index}-{n}")))
            .collect();
        let next = (index + 1 < total).then(|| format!("d{index}"));
        spy.queue_page(Ok(page(items, next)));
    }
}

pub fn tail(cursor: &str) -> TrashListQuery {
    TrashListQuery {
        cursor: Some(cursor.into()),
        ..Default::default()
    }
}

pub fn drive_detail(id: &str, name: &str, parent: Option<&str>) -> DriveEntryDetail {
    DriveEntryDetail {
        entry: DriveEntry {
            width: None,
            height: None,
            id: eid(id),
            name: name.into(),
            kind: EntryKind::File,
            category: EntryCategory::Doc,
            size_bytes: Some(1),
            content_hash: None,
            modified_at: None,
            created_at: None,
            starred: false,
        },
        location_path: parent
            .into_iter()
            .map(|p| DriveAncestor {
                id: Some(eid(p)),
                name: p.into(),
            })
            .collect(),
        created_at: None,
        folder_stats: None,
        add_source: None,
        source_link: None,
    }
}
