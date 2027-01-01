//! Short tables for a terminal. Control characters in names are shown as `\u…`.

use mypikpak_domain::{
    control::{
        ArchiveRow, CollectionRow, ControlData, ControlError, ControlRow, DuplicateRow, EntryRow,
        HistoryRow, ItemRow, NameRow, OrganizeRow, RootRow, ScrapeRow, ShareRow, WorkRow,
    },
    limits::CONTROL_SIZE_STEP as SIZE_STEP,
    search::SearchIndexPhase,
};
use serde_json::Value;

/// Signs that move the cursor or turn the text around.
fn hidden(sign: char) -> bool {
    sign.is_control()
        || matches!(sign, '\u{200e}' | '\u{200f}' | '\u{2028}'..='\u{202e}'
            | '\u{2066}'..='\u{2069}' | '\u{feff}')
}

pub(super) fn safe(text: &str) -> String {
    text.chars()
        .map(|sign| {
            if hidden(sign) {
                format!("\\u{:04x}", u32::from(sign))
            } else {
                sign.to_string()
            }
        })
        .collect()
}

/// Cells of a terminal: 2 for East Asian wide signs, 0 for marks that join.
fn width(text: &str) -> usize {
    text.chars()
        .map(|sign| match u32::from(sign) {
            0x0300..=0x036f | 0x200b..=0x200d | 0xfe00..=0xfe0f => 0,
            0x1100..=0x115f
            | 0x2e80..=0x303e
            | 0x3041..=0x33ff
            | 0x3400..=0x4dbf
            | 0x4e00..=0x9fff
            | 0xa000..=0xa4cf
            | 0xac00..=0xd7a3
            | 0xf900..=0xfaff
            | 0xfe30..=0xfe4f
            | 0xff00..=0xff60
            | 0xffe0..=0xffe6
            | 0x1f300..=0x1f64f
            | 0x1f900..=0x1f9ff
            | 0x20000..=0x3fffd => 2,
            _ => 1,
        })
        .sum()
}

/// The word a value has on the wire.
macro_rules! wire {
    ($value:expr) => {{
        match serde_json::json!($value) {
            Value::String(word) => word,
            _ => String::new(),
        }
    }};
}

fn size(bytes: Option<u64>) -> String {
    let Some(bytes) = bytes else {
        return "-".to_owned();
    };
    let mut amount = bytes as f64;
    let mut unit = "B";
    for next in ["KB", "MB", "GB", "TB"] {
        if amount < SIZE_STEP as f64 {
            break;
        }
        amount /= SIZE_STEP as f64;
        unit = next;
    }
    if unit == "B" {
        format!("{bytes} B")
    } else {
        format!("{amount:.1} {unit}")
    }
}

// reuse-ignore: a missing table cell is shown as -
fn shown(value: Option<&str>) -> String {
    safe(value.unwrap_or("-"))
}

/// Columns, the last one as it is.
fn grid(rows: &[Vec<String>]) -> String {
    let mut widths = Vec::new();
    for row in rows {
        widths.resize(widths.len().max(row.len()), 0);
        for (column, cell) in row.iter().enumerate() {
            widths[column] = widths[column].max(width(cell));
        }
    }
    let mut text = String::new();
    for row in rows {
        for (column, cell) in row.iter().enumerate() {
            text.push_str(cell);
            if column + 1 < row.len() {
                text.push_str(&" ".repeat(widths[column] - width(cell) + 2));
            }
        }
        text.push('\n');
    }
    text
}

fn entry_cells(entry: &EntryRow) -> Vec<String> {
    vec![
        wire!(entry.category),
        size(entry.size_bytes),
        shown(entry.purge_at.as_deref().or(entry.modified_at.as_deref())),
        shown(entry.id.as_deref()),
        shown(entry.path.as_deref().or(Some(entry.name.as_str()))),
        shown(entry.old_path.as_deref()),
        match entry.starred {
            Some(true) => "yes".to_owned(),
            Some(false) => "no".to_owned(),
            None => "-".to_owned(),
        },
    ]
}

// reuse-ignore: turns a ControlRow into the cells of its table line
fn cells(row: &ControlRow) -> Vec<String> {
    match row {
        ControlRow::Entry(entry) => entry_cells(entry),
        ControlRow::Transfer(transfer) => {
            let state = match &transfer.error_code {
                Some(code) => format!("{} ({})", wire!(transfer.state), safe(code)),
                None => wire!(transfer.state),
            };
            vec![
                safe(&transfer.id),
                wire!(transfer.kind),
                state,
                format!(
                    "{} / {}",
                    size(Some(transfer.done_bytes)),
                    size(transfer.total_bytes)
                ),
                safe(&transfer.name),
                shown(transfer.entry_id.as_deref()),
            ]
        }
        ControlRow::Task(task) => {
            let state = match &task.error_code {
                Some(code) => format!("{} ({})", wire!(task.state), safe(code)),
                None => wire!(task.state),
            };
            vec![
                safe(&task.id),
                state,
                format!("{}%", task.progress_permille / 10),
                size(task.size_bytes),
                safe(&task.name),
                shown(task.entry_id.as_deref()),
            ]
        }
        ControlRow::Item(item) => item_cells(item),
        ControlRow::Duplicate(row) => duplicate_cells(row),
        ControlRow::Archive(row) => archive_cells(row),
        ControlRow::History(row) => history_cells(row),
        ControlRow::Work(row) => work_cells(row),
        ControlRow::Name(row) => name_cells(row),
        ControlRow::Root(row) => root_cells(row),
        ControlRow::Scrape(row) => scrape_cells(row),
        ControlRow::Organize(row) => organize_cells(row),
        ControlRow::Collection(row) => collection_cells(row),
        ControlRow::Share(row) => share_cells(row),
    }
}

fn item_cells(item: &ItemRow) -> Vec<String> {
    vec![
        safe(&item.item),
        item.code
            .map(|code| wire!(code))
            .unwrap_or_else(|| "done".to_owned()),
        shown(item.message.as_deref()),
    ]
}

fn duplicate_cells(row: &DuplicateRow) -> Vec<String> {
    let mut cells = vec![
        row.group.to_string(),
        if row.keep { "keep" } else { "-" }.to_owned(),
        match row.verified {
            Some(true) => "yes".to_owned(),
            Some(false) => "no".to_owned(),
            None => "-".to_owned(),
        },
    ];
    cells.extend(entry_cells(&row.entry));
    cells
}

fn archive_cells(row: &ArchiveRow) -> Vec<String> {
    vec![
        if row.folder { "folder" } else { "file" }.to_owned(),
        size(row.size_bytes),
        shown(row.modified_at.as_deref()),
        safe(&row.path),
    ]
}

fn history_cells(row: &HistoryRow) -> Vec<String> {
    vec![
        shown(row.played_at.as_deref()),
        row.position_ms
            .map(|value| value.to_string())
            .unwrap_or_else(|| "-".to_owned()),
        row.duration_ms
            .map(|value| value.to_string())
            .unwrap_or_else(|| "-".to_owned()),
        shown(row.entry.path.as_deref().or(Some(row.entry.name.as_str()))),
        shown(row.entry.id.as_deref()),
    ]
}

fn work_cells(row: &WorkRow) -> Vec<String> {
    vec![
        safe(&row.id),
        shown(row.code.as_deref()),
        shown(row.title.as_deref()),
        safe(&row.state),
        shown(row.path.as_deref()),
    ]
}

fn name_cells(row: &NameRow) -> Vec<String> {
    vec![row.id.to_string(), safe(&row.name), row.count.to_string()]
}

fn root_cells(row: &RootRow) -> Vec<String> {
    vec![safe(&row.id), safe(&row.kind), shown(row.path.as_deref())]
}

fn scrape_cells(row: &ScrapeRow) -> Vec<String> {
    vec![
        safe(&row.work),
        shown(row.code.as_deref()),
        safe(&row.state),
        shown(row.chosen.as_deref()),
        row.candidates.len().to_string(),
    ]
}

fn organize_cells(row: &OrganizeRow) -> Vec<String> {
    vec![
        safe(&row.id),
        safe(&row.work),
        safe(&row.from),
        safe(&row.to),
        safe(&row.state),
        shown(row.reason.as_deref()),
    ]
}

fn collection_cells(row: &CollectionRow) -> Vec<String> {
    vec![safe(&row.id), safe(&row.path), row.items.to_string()]
}

fn share_cells(row: &ShareRow) -> Vec<String> {
    vec![
        safe(&row.id),
        safe(&row.name),
        safe(&row.status),
        shown(row.expires.as_deref()),
        shown(row.link.as_deref()),
        shown(row.passcode.as_ref().map(|secret| secret.0.as_str())),
    ]
}

// reuse-ignore: the column names that belong to the kind of a ControlRow
fn header(row: &ControlRow) -> Vec<String> {
    let names: &[&str] = match row {
        ControlRow::Entry(entry) if entry.purge_at.is_some() => {
            &["TYPE", "SIZE", "REMOVED ON", "ID", "NAME", "OLD", "STAR"]
        }
        ControlRow::Entry(_) => &["TYPE", "SIZE", "MODIFIED", "ID", "NAME", "OLD", "STAR"],
        ControlRow::Transfer(_) => &["ID", "KIND", "STATE", "DONE", "NAME", "ENTRY"],
        ControlRow::Task(_) => &["ID", "STATE", "DONE", "SIZE", "NAME", "ENTRY"],
        ControlRow::Item(_) => &["ITEM", "CODE", "MESSAGE"],
        ControlRow::Duplicate(_) => &[
            "GROUP", "KEEP", "VERIFIED", "TYPE", "SIZE", "MODIFIED", "ID", "NAME", "OLD", "STAR",
        ],
        ControlRow::Archive(_) => &["TYPE", "SIZE", "MODIFIED", "PATH"],
        ControlRow::History(_) => &["PLAYED", "POSITION", "DURATION", "NAME", "ID"],
        ControlRow::Work(_) => &["ID", "CODE", "TITLE", "STATE", "PATH"],
        ControlRow::Name(_) => &["ID", "NAME", "COUNT"],
        ControlRow::Root(_) => &["ID", "KIND", "PATH"],
        ControlRow::Scrape(_) => &["WORK", "CODE", "STATE", "CHOSEN", "CANDIDATES"],
        ControlRow::Organize(_) => &["ID", "WORK", "FROM", "TO", "STATE", "REASON"],
        ControlRow::Collection(_) => &["ID", "PATH", "ITEMS"],
        ControlRow::Share(_) => &["ID", "NAME", "STATUS", "EXPIRES", "LINK", "PASSCODE"],
    };
    names.iter().map(|name| (*name).to_owned()).collect()
}

fn row_group_key(row: &ControlRow) -> (std::mem::Discriminant<ControlRow>, bool) {
    let is_trash = matches!(row, ControlRow::Entry(entry) if entry.purge_at.is_some());
    (std::mem::discriminant(row), is_trash)
}

pub(super) fn rows_text(rows: &[ControlRow]) -> String {
    let mut result = String::new();
    let mut start = 0;
    while start < rows.len() {
        let kind = row_group_key(&rows[start]);
        let end = rows[start..]
            .iter()
            .position(|row| row_group_key(row) != kind)
            .map_or(rows.len(), |offset| start + offset);
        let mut table = vec![header(&rows[start])];
        table.extend(rows[start..end].iter().map(cells));
        result.push_str(&grid(&table));
        start = end;
    }
    result
}

pub(super) fn change_line(row: &ControlRow) -> String {
    format!("{}\n", cells(row).join("  "))
}

pub(super) fn failed_text(rows: &[ControlRow]) -> String {
    rows.iter()
        .filter_map(|row| match row {
            ControlRow::Item(item) if item.code.is_some() => Some(format!(
                "failed: {} ({}) {}\n",
                safe(&item.item),
                item.code.map(|code| wire!(code)).unwrap_or_default(),
                shown(item.message.as_deref())
            )),
            _ => None,
        })
        .collect()
}

fn pairs(pairs: Vec<(&str, String)>) -> String {
    let rows: Vec<Vec<String>> = pairs
        .into_iter()
        .map(|(name, value)| vec![name.to_owned(), value])
        .collect();
    grid(&rows)
}

// reuse-ignore: renders existing control data as text
pub(super) fn result_text(
    app_version: &str,
    account: Option<&str>,
    data: &ControlData,
    rows: &[ControlRow],
) -> String {
    if let ControlData::AppStatus {
        index,
        indexed_entries,
        index_updated_at,
    } = data
    {
        let index = match index {
            SearchIndexPhase::NotBuilt => "not built",
            SearchIndexPhase::Building => "building",
            SearchIndexPhase::Active => "active",
            SearchIndexPhase::Failed => "failed",
        };
        return pairs(vec![
            ("App", safe(app_version)),
            ("Account", safe(account.unwrap_or("not signed in"))),
            ("Index", format!("{index}, {indexed_entries} entries")),
            ("Index time", shown(index_updated_at.as_deref())),
        ]);
    }
    match data {
        ControlData::Quota(quota) => pairs(vec![
            (
                "Space",
                format!(
                    "{} of {}",
                    size(quota.space_used_bytes),
                    size(quota.space_total_bytes)
                ),
            ),
            (
                "Transfer",
                format!(
                    "{} of {}",
                    size(quota.transfer_quota_used_bytes),
                    size(quota.transfer_quota_total_bytes)
                ),
            ),
        ]),
        ControlData::Entry(entry) => pairs(vec![
            ("Name", safe(&entry.name)),
            ("Path", shown(entry.path.as_deref())),
            ("Id", shown(entry.id.as_deref())),
            ("Type", wire!(entry.category)),
            ("Size", size(entry.size_bytes)),
            ("Modified", shown(entry.modified_at.as_deref())),
            ("Old", shown(entry.old_path.as_deref())),
        ]),
        ControlData::Listed { .. } => {
            if rows.is_empty() {
                "Nothing found.\n".to_owned()
            } else {
                rows_text(rows)
            }
        }
        ControlData::Written {
            rows: count,
            dry_run,
        } => {
            let summary = if *dry_run {
                format!("Would change {count} item(s); nothing was done.\n")
            } else {
                format!("Done: {count} item(s).\n")
            };
            format!("{}{summary}", rows_text(rows))
        }
        ControlData::Job {
            id,
            rows: count,
            more,
        } => format!(
            "{}{}",
            rows_text(rows),
            pairs(vec![
                ("Job", safe(id)),
                ("Rows", count.to_string()),
                ("More", if *more { "yes" } else { "no" }.to_owned()),
            ])
        ),
        ControlData::AppStatus { .. } => String::new(),
    }
}

/// Said beside the answer.
pub(super) fn note(data: &ControlData) -> Option<&'static str> {
    match data {
        ControlData::Listed { more: true, .. } | ControlData::Job { more: true, .. } => {
            Some("There is more; see --limit.\n")
        }
        _ => None,
    }
}

pub(super) fn error_text(error: &ControlError) -> String {
    let mut text = format!(
        "error: {} ({})\n{}\n",
        safe(&error.message),
        wire!(error.code),
        safe(&error.hint)
    );
    for detail in &error.details {
        text.push_str(&format!("  {}\n", safe(detail)));
    }
    text
}

#[cfg(test)]
mod tests {
    use mypikpak_domain::{
        cloud::CloudTaskState,
        control::{
            ArchiveRow, CollectionRow, DuplicateRow, HistoryRow, ItemRow, NameRow, OrganizeRow,
            RootRow, ScrapeRow, ShareRow, TaskRow, TransferRow, WorkRow,
        },
        drive::EntryCategory,
        transfers::{TransferKind, TransferState},
    };

    use super::*;

    fn entry(name: &str) -> EntryRow {
        EntryRow {
            id: Some("1".into()),
            name: name.into(),
            category: EntryCategory::Video,
            path: None,
            size_bytes: Some(1_536),
            modified_at: None,
            purge_at: None,
            old_path: None,
            starred: None,
        }
    }

    #[test]
    fn cli_r10_control_characters_in_names_are_shown_not_obeyed() {
        let text = rows_text(&[ControlRow::Entry(entry("a\u{1b}[2J\u{202e}b\nc"))]);
        assert!(text.contains(r"a\u001b[2J\u202eb\u000ac"), "{text}");
        assert_eq!(text.lines().count(), 2);
    }

    #[test]
    fn cli_r18_share_passcode_is_printed() {
        let row = ControlRow::Share(ShareRow {
            id: "s".into(),
            name: "n".into(),
            link: None,
            passcode: Some(mypikpak_domain::control::ControlSecret("code123".into())),
            status: "ok".into(),
            expires: None,
            created_at: None,
            files: None,
        });
        assert!(rows_text(&[row]).contains("code123"));
    }

    #[test]
    fn cli_r18_job_prints_its_rows_and_id() {
        let row = ControlRow::Entry(entry("planned-file"));
        let job = ControlData::Job {
            id: "job-1".into(),
            rows: 1,
            more: false,
        };
        let text = result_text("v", None, &job, &[row]);
        assert!(text.contains("planned-file"));
        assert!(text.contains("job-1"));
    }

    #[test]
    fn cli_r10_east_asian_signs_take_two_cells() {
        assert_eq!((width("ab"), width("电影"), width("e\u{301}")), (2, 4, 1));
        let rows = [
            vec!["电影".to_owned(), "x".to_owned()],
            vec!["a".to_owned(), "y".to_owned()],
        ];
        assert_eq!(grid(&rows), "电影  x\na     y\n");
        assert_eq!(
            (size(Some(7)), size(Some(1_536))),
            ("7 B".into(), "1.5 KB".into())
        );
    }

    #[test]
    fn cli_r10_every_row_has_a_table() {
        let rows = [
            ControlRow::Entry(entry("a.mkv")),
            ControlRow::Transfer(TransferRow {
                id: "t1".into(),
                name: "a.mkv".into(),
                kind: TransferKind::Upload,
                state: TransferState::Running,
                done_bytes: 1,
                total_bytes: Some(2),
                error_code: None,
                entry_id: Some("e1".into()),
            }),
            ControlRow::Task(TaskRow {
                id: "c1".into(),
                name: "a.mkv".into(),
                state: CloudTaskState::Running,
                size_bytes: Some(2),
                progress_permille: 500,
                error_code: None,
                entry_id: None,
            }),
            ControlRow::Item(ItemRow {
                item: "/a".into(),
                code: None,
                message: None,
            }),
            ControlRow::Duplicate(DuplicateRow {
                group: 1,
                keep: true,
                verified: Some(true),
                entry: entry("a.mkv"),
            }),
            ControlRow::Archive(ArchiveRow {
                path: "a/b".into(),
                folder: false,
                size_bytes: Some(3),
                modified_at: None,
            }),
            ControlRow::History(HistoryRow {
                entry: entry("a.mkv"),
                position_ms: Some(1),
                duration_ms: Some(2),
                played_at: None,
            }),
            ControlRow::Work(WorkRow {
                id: "w1".into(),
                path: Some("/A".into()),
                code: Some("A-1".into()),
                title: Some("T".into()),
                release_date: None,
                state: "scraped".into(),
                actors: vec![],
                tags: vec![],
                studio: None,
                series: None,
                more: None,
            }),
            ControlRow::Name(NameRow {
                id: 1,
                name: "A".into(),
                count: 2,
            }),
            ControlRow::Root(RootRow {
                id: "r1".into(),
                path: Some("/A".into()),
                kind: "folder".into(),
            }),
            ControlRow::Scrape(ScrapeRow {
                work: "/A".into(),
                code: None,
                state: "matched".into(),
                candidates: vec![],
                chosen: None,
            }),
            ControlRow::Organize(OrganizeRow {
                id: "o1".into(),
                work: "/A".into(),
                from: "/A".into(),
                to: "/B".into(),
                state: "planned".into(),
                reason: None,
            }),
            ControlRow::Collection(CollectionRow {
                id: "c1".into(),
                path: "Films".into(),
                items: 2,
            }),
            ControlRow::Share(ShareRow {
                id: "s1".into(),
                name: "a".into(),
                link: Some("https://example.test/s".into()),
                passcode: None,
                status: "ok".into(),
                expires: None,
                created_at: None,
                files: Some(1),
            }),
        ];
        for row in rows {
            let text = rows_text(std::slice::from_ref(&row));
            assert!(text.lines().count() >= 2, "{text}");
            assert!(!header(&row).is_empty());
        }
    }

    #[test]
    fn cli_trash_list_tells_when_an_item_is_removed() {
        let mut row = entry("gone.mkv");
        row.purge_at = Some("2027-02-01T00:00:00Z".into());
        let text = rows_text(&[ControlRow::Entry(row)]);
        let lines: Vec<_> = text.lines().collect();
        assert!(lines[0].contains("REMOVED ON"), "{text}");
        assert!(!lines[0].contains("MODIFIED"), "{text}");
        assert!(lines[1].contains("2027-02-01T00:00:00Z"), "{text}");

        // Normal entry keeps MODIFIED.
        let normal = rows_text(&[ControlRow::Entry(entry("live.mkv"))]);
        assert!(
            normal.lines().next().unwrap().contains("MODIFIED"),
            "{normal}"
        );

        // Empty list prints Nothing found.
        let empty = result_text(
            "v",
            None,
            &ControlData::Listed {
                rows: 0,
                more: false,
            },
            &[],
        );
        assert_eq!(empty, "Nothing found.\n");
    }
}
