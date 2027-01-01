//! Single source of truth for CLI drive paths (`/A/B`).
//! Root ancestors (`id: None`) and a single leading root label (`全部文件`)
//! are stripped so every path returned by the CLI can be passed back as an
//! item (CLI-R9, CLI-R17).

use mypikpak_domain::drive::{DriveEntryDetail, EntryId};

/// Root label emitted by the index, trash, and duplicate views.
pub const INDEX_ROOT_LABEL: &str = "全部文件";

/// (a) Full `/A/B` path of a `DriveEntryDetail`.
/// Ancestors with `id: None` represent the root and contribute no segment.
pub fn detail_path(detail: &DriveEntryDetail) -> String {
    let parent = detail_parent_path(detail);
    join_child_path(&parent, &detail.entry.name)
}

/// (b) Parent `/A` path of a `DriveEntryDetail` (`/` directly under root).
pub fn detail_parent_path(detail: &DriveEntryDetail) -> String {
    let mut path = String::new();
    for ancestor in &detail.location_path {
        if ancestor.id.is_none() {
            continue;
        }
        path.push('/');
        path.push_str(&ancestor.name);
    }
    if path.is_empty() {
        String::from("/")
    } else {
        path
    }
}

/// Closest real parent id of a `DriveEntryDetail` (`None` directly under root).
pub fn detail_parent_id(detail: &DriveEntryDetail) -> Option<EntryId> {
    detail
        .location_path
        .iter()
        .rev()
        .find_map(|ancestor| ancestor.id.clone())
}

/// (c) Converts a label from the index, trash, or duplicates (`全部文件/a/b`,
/// `全部文件 / a / b`, `/a/b`, `全部文件`, etc.) into a normalized `/a/b` path.
/// Strips at most one leading root label so a user folder named `全部文件`
/// under root keeps its name.
pub fn label_to_path(label: &str) -> String {
    let trimmed = label.trim();
    if trimmed.is_empty() {
        return String::from("/");
    }
    let raw: Vec<&str> = if trimmed.contains(" / ") {
        trimmed.split(" / ").collect()
    } else {
        trimmed.trim_start_matches('/').split('/').collect()
    };
    let mut segments: Vec<&str> = raw
        .into_iter()
        .map(str::trim)
        .filter(|segment| !segment.is_empty())
        .collect();
    if segments.first() == Some(&INDEX_ROOT_LABEL) {
        segments.remove(0);
    }
    if segments.is_empty() {
        String::from("/")
    } else {
        format!("/{}", segments.join("/"))
    }
}

/// Joins a child name onto a label path from the index, trash, or duplicates.
pub fn label_child_path(label: &str, name: &str) -> String {
    join_child_path(&label_to_path(label), name)
}

/// (d) Joins one child name onto a `/A/B` folder path.
pub fn join_child_path(parent: &str, name: &str) -> String {
    let base = if parent.is_empty() { "/" } else { parent };
    if base == "/" {
        format!("/{name}")
    } else {
        format!("{}/{name}", base.trim_end_matches('/'))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mypikpak_domain::drive::{DriveAncestor, DriveEntry, EntryCategory, EntryKind};

    fn detail(ancestors: Vec<(Option<&str>, &str)>, name: &str) -> DriveEntryDetail {
        DriveEntryDetail {
            entry: DriveEntry {
                id: EntryId("file-1".into()),
                name: name.into(),
                kind: EntryKind::File,
                category: EntryCategory::Doc,
                size_bytes: Some(1),
                modified_at: None,
                created_at: None,
                starred: false,
                width: None,
                height: None,
                content_hash: None,
            },
            location_path: ancestors
                .into_iter()
                .map(|(id, name)| DriveAncestor {
                    id: id.map(|value| EntryId(value.into())),
                    name: name.into(),
                })
                .collect(),
            created_at: None,
            folder_stats: None,
            add_source: None,
            source_link: None,
        }
    }

    #[test]
    fn cli_r17_every_path_can_be_given_back() {
        let root_child = detail(vec![(None, "全部文件")], "b.txt");
        assert_eq!(detail_path(&root_child), "/b.txt");
        assert_eq!(detail_parent_path(&root_child), "/");

        let nested = detail(vec![(None, "全部文件"), (Some("f1"), "A")], "b.txt");
        assert_eq!(detail_path(&nested), "/A/b.txt");
        assert_eq!(detail_parent_path(&nested), "/A");
        assert_eq!(detail_parent_id(&nested), Some(EntryId("f1".into())));

        // A user folder named 全部文件 under root keeps its name.
        let user_root_named = detail(vec![(None, "全部文件"), (Some("f2"), "全部文件")], "b.txt");
        assert_eq!(detail_path(&user_root_named), "/全部文件/b.txt");

        assert_eq!(label_to_path("全部文件"), "/");
        assert_eq!(label_to_path("全部文件/a/b"), "/a/b");
        assert_eq!(label_to_path("全部文件 / a / b"), "/a/b");
        assert_eq!(label_to_path("全部文件/全部文件"), "/全部文件");
        assert_eq!(label_to_path("/全部文件/a"), "/a");
        assert_eq!(label_child_path("全部文件 / A", "b.txt"), "/A/b.txt");
        assert_eq!(label_child_path("全部文件", "b.txt"), "/b.txt");
        assert_eq!(
            label_child_path("全部文件/全部文件", "b.txt"),
            "/全部文件/b.txt"
        );
        for path in [
            detail_path(&root_child),
            detail_path(&nested),
            detail_path(&user_root_named),
            label_child_path("全部文件 / A", "b.txt"),
            label_child_path("全部文件/全部文件", "b.txt"),
        ] {
            assert!(path.starts_with('/'), "{path}");
            assert!(!path.starts_with("/全部文件/A"), "{path}");
            assert!(
                mypikpak_core::drive::resolve::parse_drive_path(&path).is_some(),
                "{path}"
            );
        }
    }
}
