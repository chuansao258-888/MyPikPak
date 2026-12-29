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
    let mut a = left
        .char_indices()
        .flat_map(|(index, ch)| ch.to_lowercase().map(move |lower| (lower, index)))
        .peekable();
    let mut b = right
        .char_indices()
        .flat_map(|(index, ch)| ch.to_lowercase().map(move |lower| (lower, index)))
        .peekable();
    loop {
        match (a.peek().copied(), b.peek().copied()) {
            (Some((x, ai)), Some((y, bi))) if x.is_ascii_digit() && y.is_ascii_digit() => {
                let a_end = digit_run_end(left, ai);
                let b_end = digit_run_end(right, bi);
                while a.peek().is_some_and(|(ch, _)| ch.is_ascii_digit()) {
                    a.next();
                }
                while b.peek().is_some_and(|(ch, _)| ch.is_ascii_digit()) {
                    b.next();
                }
                let an = significant_digits(&left[ai..a_end]);
                let bn = significant_digits(&right[bi..b_end]);
                let order = an.len().cmp(&bn.len()).then_with(|| an.cmp(bn));
                if order != Ordering::Equal {
                    return order;
                }
            }
            (Some((x, _)), Some((y, _))) => {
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

fn digit_run_end(value: &str, start: usize) -> usize {
    let bytes = value.as_bytes();
    let mut end = start;
    while bytes.get(end).is_some_and(u8::is_ascii_digit) {
        end += 1;
    }
    end
}

fn significant_digits(digits: &str) -> &str {
    let significant = digits.trim_start_matches('0');
    if significant.is_empty() {
        "0"
    } else {
        significant
    }
}

pub fn compare_parts(left: &DriveEntry, right: &DriveEntry) -> Ordering {
    natural_case_insensitive_cmp(
        name_without_extension(&left.name),
        name_without_extension(&right.name),
    )
    .then_with(|| natural_case_insensitive_cmp(&left.name, &right.name))
    .then_with(|| left.id.0.cmp(&right.id.0))
}

fn name_without_extension(name: &str) -> &str {
    name.rsplit_once('.')
        .filter(|(stem, _)| !stem.is_empty())
        .map_or(name, |(stem, _)| stem)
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

    #[test]
    fn natural_case_insensitive_cmp_preserves_order_and_leading_zeros() {
        assert_eq!(
            natural_case_insensitive_cmp("file2", "FILE10"),
            Ordering::Less
        );
        assert_eq!(
            natural_case_insensitive_cmp("file02", "file2"),
            Ordering::Equal
        );
        assert_eq!(
            natural_case_insensitive_cmp("file000", "file0"),
            Ordering::Equal
        );
        assert_eq!(natural_case_insensitive_cmp("Ä2", "ä10"), Ordering::Less);
        assert_eq!(
            natural_case_insensitive_cmp("İ2", "i\u{307}2"),
            Ordering::Equal
        );
    }

    #[test]
    fn lc100_the_part_without_a_number_comes_first() {
        let mut numbered = [
            entry(
                "v2",
                "[x]abc-476-2.mp4",
                EntryKind::File,
                EntryCategory::Video,
            ),
            entry(
                "v3",
                "[x]abc-476-3.mp4",
                EntryKind::File,
                EntryCategory::Video,
            ),
            entry(
                "v4",
                "[x]abc-476-4.mp4",
                EntryKind::File,
                EntryCategory::Video,
            ),
            entry(
                "v1",
                "[x]abc-476.mp4",
                EntryKind::File,
                EntryCategory::Video,
            ),
        ];
        numbered.sort_by(compare_parts);
        assert_eq!(
            numbered
                .iter()
                .map(|part| part.id.0.as_str())
                .collect::<Vec<_>>(),
            ["v1", "v2", "v3", "v4"]
        );

        let mut copies = [
            entry(
                "copy",
                "ABC-1 (2).mp4",
                EntryKind::File,
                EntryCategory::Video,
            ),
            entry("first", "ABC-1.mp4", EntryKind::File, EntryCategory::Video),
        ];
        copies.sort_by(compare_parts);
        assert_eq!(copies[0].id.0, "first");

        let mut tens = [
            entry(
                "ten",
                "abc-476-10.mp4",
                EntryKind::File,
                EntryCategory::Video,
            ),
            entry(
                "nine",
                "abc-476-9.mp4",
                EntryKind::File,
                EntryCategory::Video,
            ),
        ];
        tens.sort_by(compare_parts);
        assert_eq!(tens[0].id.0, "nine");

        let mut extensions = [
            entry(
                "mp4",
                "archive.tar.mp4",
                EntryKind::File,
                EntryCategory::Video,
            ),
            entry(
                "mkv",
                "archive.tar.mkv",
                EntryKind::File,
                EntryCategory::Video,
            ),
            entry("id-b", "same.mp4", EntryKind::File, EntryCategory::Video),
            entry("id-a", "same.mp4", EntryKind::File, EntryCategory::Video),
        ];
        extensions.sort_by(compare_parts);
        assert_eq!(
            extensions
                .iter()
                .map(|part| part.id.0.as_str())
                .collect::<Vec<_>>(),
            ["mkv", "mp4", "id-a", "id-b"]
        );
    }

    #[test]
    fn lc100_file_list_order_is_unchanged() {
        let mut entries = [
            entry(
                "v2",
                "[x]abc-476-2.mp4",
                EntryKind::File,
                EntryCategory::Video,
            ),
            entry(
                "v3",
                "[x]abc-476-3.mp4",
                EntryKind::File,
                EntryCategory::Video,
            ),
            entry(
                "v4",
                "[x]abc-476-4.mp4",
                EntryKind::File,
                EntryCategory::Video,
            ),
            entry(
                "v1",
                "[x]abc-476.mp4",
                EntryKind::File,
                EntryCategory::Video,
            ),
        ];
        sort_entries(&mut entries, SortField::Name, SortDirection::Asc, true);
        assert_eq!(
            entries
                .iter()
                .map(|part| part.id.0.as_str())
                .collect::<Vec<_>>(),
            ["v2", "v3", "v4", "v1"]
        );
    }
}
