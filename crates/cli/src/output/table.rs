//! Short tables for a terminal. Control characters in names are shown as `\u…`.

use mypikpak_domain::{
    control::{ControlData, ControlError, ControlRow, EntryRow},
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
        if amount < 1024.0 {
            break;
        }
        amount /= 1024.0;
        unit = next;
    }
    if unit == "B" {
        format!("{bytes} B")
    } else {
        format!("{amount:.1} {unit}")
    }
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
        safe(entry.modified_at.as_deref().unwrap_or("-")),
        safe(&entry.id),
        safe(entry.path.as_deref().unwrap_or(&entry.name)),
    ]
}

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
            ]
        }
    }
}

fn header(row: &ControlRow) -> Vec<String> {
    let names: &[&str] = match row {
        ControlRow::Entry(_) => &["TYPE", "SIZE", "MODIFIED", "ID", "NAME"],
        ControlRow::Transfer(_) => &["ID", "KIND", "STATE", "DONE", "NAME"],
        ControlRow::Task(_) => &["ID", "STATE", "DONE", "SIZE", "NAME"],
    };
    names.iter().map(|name| (*name).to_owned()).collect()
}

pub(super) fn rows_text(rows: &[ControlRow]) -> String {
    let Some(first) = rows.first() else {
        return String::new();
    };
    let mut table = vec![header(first)];
    table.extend(rows.iter().map(cells));
    grid(&table)
}

pub(super) fn change_line(row: &ControlRow) -> String {
    format!("{}\n", cells(row).join("  "))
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
    if let ControlData::Status {
        index,
        indexed_entries,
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
            ("Path", safe(entry.path.as_deref().unwrap_or("-"))),
            ("Id", safe(&entry.id)),
            ("Type", wire!(entry.category)),
            ("Size", size(entry.size_bytes)),
            (
                "Modified",
                safe(entry.modified_at.as_deref().unwrap_or("-")),
            ),
        ]),
        ControlData::Listed { .. } => rows_text(rows),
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
        _ => String::new(),
    }
}

/// Said beside the answer.
pub(super) fn note(data: &ControlData) -> Option<&'static str> {
    match data {
        ControlData::Listed { more: true, .. } => Some("There is more; see --limit.\n"),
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
    use mypikpak_domain::drive::EntryCategory;

    use super::*;

    fn entry(name: &str) -> ControlRow {
        ControlRow::Entry(EntryRow {
            id: "1".into(),
            name: name.into(),
            category: EntryCategory::Video,
            path: None,
            size_bytes: Some(1_536),
            modified_at: None,
        })
    }

    #[test]
    fn cli_r10_control_characters_in_names_are_shown_not_obeyed() {
        let text = rows_text(&[entry("a\u{1b}[2J\u{202e}b\nc")]);
        assert!(text.contains(r"a\u001b[2J\u202eb\u000ac"), "{text}");
        assert_eq!(text.lines().count(), 2);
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
}
