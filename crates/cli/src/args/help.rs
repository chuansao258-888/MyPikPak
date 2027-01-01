//! The help texts, as words and as a tree for `--json`.

use mypikpak_domain::limits;
use serde_json::{Value, json};

use super::commands::{COMMANDS, Flag, GLOBAL_FLAGS, Kind, Spec, find};

fn item_limit(kind: Kind) -> Option<usize> {
    match kind {
        Kind::Star | Kind::Unstar => Some(mypikpak_core::drive::WRITE_BATCH_MAX),
        Kind::SharesCreate => Some(mypikpak_core::share::SHARE_BATCH_MAX),
        Kind::LibraryAdd => Some(mypikpak_core::library::LIBRARY_ROOT_BATCH_MAX),
        Kind::LibraryTag => Some(mypikpak_core::library::LIBRARY_TAG_WORKS_MAX),
        Kind::LibraryOrganize => Some(mypikpak_core::library::LIBRARY_ORGANIZE_MAX_PICKED),
        _ => None,
    }
}

fn flag_form(flag: &Flag) -> String {
    match flag.value {
        Some(value) => format!("{} <{value}>", flag.name),
        None => flag.name.to_owned(),
    }
}

fn form(spec: &Spec) -> String {
    format!("{} {}", spec.name, spec.synopsis)
        .trim_end()
        .to_owned()
}

fn columns(rows: Vec<(String, &str)>) -> String {
    let width = rows.iter().map(|(left, _)| left.len()).max().unwrap_or(0);
    rows.iter()
        .map(|(left, right)| format!("  {left:<width$}  {right}\n"))
        .collect()
}

fn flag_lines(flags: &[Flag]) -> String {
    columns(
        flags
            .iter()
            .map(|flag| (flag_form(flag), flag.help))
            .collect(),
    )
}

pub(crate) fn overview() -> String {
    let commands = columns(
        COMMANDS
            .iter()
            .map(|spec| (form(spec), spec.purpose))
            .collect(),
    );
    format!(
        "Usage: mypikpak <command>\n\n\
         Controls MyPikPak from a terminal or a script.\n\
         An item of the drive is /A/B or id:<id>.\n\
         Git Bash changes a leading /: write //A/B or set MSYS_NO_PATHCONV=1.\n\n\
         Commands:\n{commands}\nOptions:\n{}\n\
         Help of one command: mypikpak <command> --help\n",
        flag_lines(GLOBAL_FLAGS)
    )
}

/// The help of one command, or the overview.
pub(crate) fn text_of(command: Option<&str>) -> String {
    let Some(spec) = command.and_then(find) else {
        return overview();
    };
    let mut text = format!("{}.\n\nUsage: mypikpak {}\n", spec.purpose, form(spec));
    if let Some(max) = item_limit(spec.kind) {
        text.push_str(&format!("\nAt most {max} items.\n"));
    }
    if !spec.flags.is_empty() {
        text.push_str(&format!("\nFlags:\n{}", flag_lines(spec.flags)));
    }
    text.push_str(&format!("\nExample:\n  {}\n", spec.example));
    text
}

fn flags_tree(flags: &[Flag]) -> Value {
    flags
        .iter()
        .map(|flag| json!({ "name": flag.name, "value": flag.value, "help": flag.help }))
        .collect()
}

// reuse-ignore: the help as JSON, from the table of commands; fixed_message holds the texts of the errors
pub(crate) fn help_tree(command: Option<&str>) -> Value {
    let commands: Value = COMMANDS
        .iter()
        .filter(|spec| command.is_none_or(|name| spec.name == name))
        .map(|spec| {
            json!({
                "name": spec.name,
                "usage": format!("mypikpak {}", form(spec)),
                "operands": spec.synopsis,
                "purpose": spec.purpose,
                "flags": flags_tree(spec.flags),
                "example": spec.example,
                "changes": spec.changes,
                "asks": spec.asks,
                "maxItems": item_limit(spec.kind),
            })
        })
        .collect();
    json!({
        "commands": commands,
        "options": flags_tree(GLOBAL_FLAGS),
        "gitBashHint": "Git Bash changes a leading /: write //A/B or set MSYS_NO_PATHCONV=1.",
        "limits": {
            "writeItems": limits::CONTROL_WRITE_MAX_ITEMS,
            "listRows": limits::CONTROL_LIST_DEFAULT_ROWS,
            "fromItems": limits::CONTROL_WRITE_MAX_ITEMS,
            "starItems": mypikpak_core::drive::WRITE_BATCH_MAX,
            "shareCreateItems": mypikpak_core::share::SHARE_BATCH_MAX,
            "libraryRootAddItems": mypikpak_core::library::LIBRARY_ROOT_BATCH_MAX,
            "organizeWorks": mypikpak_core::library::LIBRARY_ORGANIZE_MAX_PICKED,
            "libraryTagWorks": mypikpak_core::library::LIBRARY_TAG_WORKS_MAX,
        },
        "exitCodes": {
            "0": "ok",
            "1": "failed",
            "2": "usage",
            "3": "not signed in or human check",
            "4": "not found or ambiguous",
            "5": "switched off or not confirmed",
            "6": "no space or quota",
            "7": "network or PikPak",
            "8": "app not reachable or other version",
            "9": "--wait ran out of time, the work goes on",
            "10": "a part failed",
        },
    })
}
