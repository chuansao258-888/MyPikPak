use mypikpak_domain::transfers::TransferState;

pub const MAX_ACTIVE_DOWNLOADS: usize = 3;
pub const SEGMENT_THRESHOLD_BYTES: u64 = 64 * 1024 * 1024;
pub const SEGMENTS_PER_FILE: usize = 4;
pub const MAX_GLOBAL_DOWNLOAD_CONNECTIONS: usize = 12;
pub const WRITE_BUFFER_BYTES: usize = 2 * 1024 * 1024;
pub const MAX_SEGMENT_RETRIES: u32 = 3;
pub const MAX_FOLDER_FILES: usize = 5_000;
pub const MAX_FOLDER_DEPTH: usize = 32;
pub const MAX_CHUNK_BYTES: u64 = 64 * 1024;
pub const MIN_BURST_BYTES: u64 = 64 * 1024;
pub const MAX_BURST_BYTES: u64 = 8 * 1024 * 1024;
pub const PROGRESS_TICK_MS: u64 = 250;
pub const CHECKPOINT_INTERVAL_MS: u64 = 5_000;
pub const CHECKPOINT_BYTES: u64 = 16 * 1024 * 1024;
pub const SUBSCRIPTION_BUFFER: usize = 256;
pub const MAX_CANDIDATE_ATTEMPTS: u32 = 100;
pub const MAX_NAME_CHARS: usize = 200;

pub fn transition_allowed(from: TransferState, to: TransferState) -> bool {
    use TransferState::{Completed, Failed, Paused, Pausing, Queued, Removed, Running};
    matches!(
        (from, to),
        (Queued, Running)
            | (Queued, Paused)
            | (Queued, Removed)
            | (Running, Pausing)
            | (Running, Completed)
            | (Running, Failed)
            | (Pausing, Paused)
            | (Pausing, Completed)
            | (Pausing, Failed)
            | (Pausing, Removed)
            | (Paused, Queued)
            | (Paused, Removed)
            | (Failed, Queued)
            | (Failed, Removed)
            | (Completed, Removed)
    )
}

/// Produces the on-disk segment for a cloud display name, or `None` when the
/// name cannot be represented safely on Windows.
pub fn sanitize_segment(name: &str) -> Option<String> {
    if name
        .chars()
        .any(|c| c.is_control() || matches!(c, '/' | '\\'))
    {
        return None;
    }
    let replaced: String = name
        .chars()
        .map(|c| {
            if matches!(c, '<' | '>' | ':' | '"' | '|' | '?' | '*') {
                '_'
            } else {
                c
            }
        })
        .collect();
    let trimmed = replaced.trim_end_matches(['.', ' ']);
    if trimmed.is_empty() || trimmed == "." || trimmed == ".." {
        return None;
    }
    if trimmed.encode_utf16().count() > MAX_NAME_CHARS {
        return None;
    }
    let stem = trimmed.split('.').next().unwrap_or(trimmed);
    let upper = stem.trim_end().to_ascii_uppercase();
    let reserved = matches!(
        upper.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) || upper
        .strip_prefix("COM")
        .or_else(|| upper.strip_prefix("LPT"))
        .is_some_and(|suffix| {
            matches!(
                suffix,
                "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
            )
        });
    if reserved {
        return None;
    }
    Some(trimmed.to_string())
}

/// `name(1).ext` numbering; a leading dot (`.env`) is not an extension.
pub fn candidate_name(disk_name: &str, attempt: u32) -> String {
    if attempt == 0 {
        return disk_name.to_string();
    }
    match disk_name.rfind('.') {
        Some(pos) if pos > 0 => {
            format!("{}({}){}", &disk_name[..pos], attempt, &disk_name[pos..])
        }
        _ => format!("{disk_name}({attempt})"),
    }
}

pub fn item_key(source_entry_id: &str, relative_dir: &str) -> String {
    format!("{source_entry_id}\u{1f}{relative_dir}")
}
