use std::cmp::Ordering;

use crate::drive::{DriveEntry, EntryCategory, EntryKind, SortDirection, SortField};

/// Authoritative directory ordering for provider and local-index paths.
pub fn sort_entries(
    items: &mut [DriveEntry],
    field: SortField,
    direction: SortDirection,
    folders_first: bool,
) {
    items.sort_by(|left, right| compare_entries(left, right, field, direction, folders_first));
}

pub fn compare_entries(
    left: &DriveEntry,
    right: &DriveEntry,
    field: SortField,
    direction: SortDirection,
    folders_first: bool,
) -> Ordering {
    if folders_first {
        let folder_order = match (left.kind, right.kind) {
            (EntryKind::Folder, EntryKind::File) => Ordering::Less,
            (EntryKind::File, EntryKind::Folder) => Ordering::Greater,
            _ => Ordering::Equal,
        };
        if folder_order != Ordering::Equal {
            return folder_order;
        }
    }
    let ordering = match field {
        SortField::Name => natural_case_insensitive_cmp(&left.name, &right.name),
        SortField::ModifiedAt => left.modified_at.cmp(&right.modified_at),
        SortField::SizeBytes => left.size_bytes.cmp(&right.size_bytes),
    };
    let ordering = if direction == SortDirection::Asc {
        ordering
    } else {
        ordering.reverse()
    };
    ordering
        .then_with(|| category_rank(left.category).cmp(&category_rank(right.category)))
        .then_with(|| natural_case_insensitive_cmp(&left.name, &right.name))
        .then_with(|| left.id.0.cmp(&right.id.0))
}

fn category_rank(category: EntryCategory) -> u8 {
    match category {
        EntryCategory::Folder => 0,
        EntryCategory::Video => 1,
        EntryCategory::Image => 2,
        EntryCategory::Audio => 3,
        EntryCategory::Doc => 4,
        EntryCategory::Archive => 5,
        EntryCategory::Other => 6,
    }
}

pub fn natural_case_insensitive_cmp(left: &str, right: &str) -> Ordering {
    let left = left.to_lowercase();
    let right = right.to_lowercase();
    let mut a = left.chars().peekable();
    let mut b = right.chars().peekable();
    loop {
        match (a.peek().copied(), b.peek().copied()) {
            (Some(x), Some(y)) if x.is_ascii_digit() && y.is_ascii_digit() => {
                let an = take_digits(&mut a);
                let bn = take_digits(&mut b);
                let order = an.len().cmp(&bn.len()).then_with(|| an.cmp(&bn));
                if order != Ordering::Equal {
                    return order;
                }
            }
            (Some(x), Some(y)) => {
                a.next();
                b.next();
                let order = x.cmp(&y);
                if order != Ordering::Equal {
                    return order;
                }
            }
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
        }
    }
}

fn take_digits(iter: &mut std::iter::Peekable<std::str::Chars<'_>>) -> String {
    let mut digits = String::new();
    while iter.peek().is_some_and(char::is_ascii_digit) {
        digits.push(iter.next().expect("peeked digit"));
    }
    let trimmed = digits.trim_start_matches('0');
    if trimmed.is_empty() {
        "0".into()
    } else {
        trimmed.into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::drive::{EntryId, EntryKind};

    fn entry(id: &str, name: &str, kind: EntryKind, category: EntryCategory) -> DriveEntry {
        DriveEntry {
            width: None,
            height: None,
            id: EntryId(id.into()),
            name: name.into(),
            kind,
            category,
            size_bytes: Some(id.len() as u64),
            content_hash: None,
            modified_at: Some(format!("2026-01-{:02}T00:00:00Z", id.len())),
            created_at: None,
            starred: false,
        }
    }

    #[test]
    fn mixed_local_and_network_inputs_have_one_natural_order() {
        let seed = vec![
            entry("4", "file10", EntryKind::File, EntryCategory::Doc),
            entry("1", "Zoo", EntryKind::Folder, EntryCategory::Folder),
            entry("3", "file2", EntryKind::File, EntryCategory::Video),
            entry("2", "alpha", EntryKind::Folder, EntryCategory::Folder),
            entry("5", "FILE02", EntryKind::File, EntryCategory::Image),
        ];
        for field in [SortField::Name, SortField::ModifiedAt, SortField::SizeBytes] {
            for direction in [SortDirection::Asc, SortDirection::Desc] {
                let mut local = seed.clone();
                let mut network = seed.iter().rev().cloned().collect::<Vec<_>>();
                sort_entries(&mut local, field, direction, true);
                sort_entries(&mut network, field, direction, true);
                assert_eq!(local, network);
            }
        }
        let mut names = seed;
        sort_entries(&mut names, SortField::Name, SortDirection::Asc, true);
        assert_eq!(
            names.iter().map(|e| e.name.as_str()).collect::<Vec<_>>(),
            vec!["alpha", "Zoo", "file2", "FILE02", "file10"]
        );
    }
}
