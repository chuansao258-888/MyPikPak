//! The help texts, as words and as a tree for `--json`.

use serde_json::{Value, json};

use super::commands::{COMMANDS, Flag, GLOBAL_FLAGS, Spec, find};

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
         An item of the drive is /A/B or id:<id>.\n\n\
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

pub(crate) fn help_tree(command: Option<&str>) -> Value {
    let commands: Value = COMMANDS
        .iter()
        .filter(|spec| command.is_none_or(|name| spec.name == name))
        .map(|spec| {
            json!({
                "name": spec.name,
                "usage": format!("mypikpak {}", form(spec)),
                "purpose": spec.purpose,
                "flags": flags_tree(spec.flags),
                "example": spec.example,
            })
        })
        .collect();
    json!({ "commands": commands, "options": flags_tree(GLOBAL_FLAGS) })
}
