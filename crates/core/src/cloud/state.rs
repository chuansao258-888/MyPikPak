use std::{
    collections::hash_map::RandomState,
    hash::{BuildHasher, Hasher},
};

use mypikpak_domain::{
    cloud::{CloudTaskRecord, CloudTaskState},
    error::DomainError,
};

use crate::cloud::views::CloudTaskView;

pub const MAX_CLOUD_LINES: usize = 64;
pub const MAX_LIST_PAGES: usize = 8;
pub const MAX_ARCHIVE_PATHS: usize = 4096;
pub const MAX_ARCHIVE_PATH_CHARS: usize = 1024;
pub const POLL_INTERVAL_MS: u64 = 15_000;
pub const TAR_STATUS_CONCURRENCY: usize = 4;
pub const SUBSCRIPTION_BUFFER: usize = 4;
pub const MAX_TAR_ENTRIES: usize = 1000;

pub fn valid_request_id(value: &str) -> bool {
    let bytes = value.as_bytes();
    bytes.len() == 36
        && bytes[8] == b'-'
        && bytes[13] == b'-'
        && bytes[18] == b'-'
        && bytes[23] == b'-'
        && bytes[14] == b'4'
        && matches!(bytes[19], b'8' | b'9' | b'a' | b'b')
        && bytes.iter().enumerate().all(|(i, b)| {
            matches!(i, 8 | 13 | 18 | 23) || b.is_ascii_digit() || (b'a'..=b'f').contains(b)
        })
}

pub fn tar_file_name(value: &str) -> Option<String> {
    let value = value.trim();
    if value.is_empty()
        || value == "."
        || value == ".."
        || value.chars().any(|c| {
            c.is_control() || matches!(c, '/' | '\\' | '<' | '>' | ':' | '"' | '|' | '?' | '*')
        })
        || value.ends_with(['.', ' '])
    {
        return None;
    }
    let name = if value.to_ascii_lowercase().ends_with(".tar") {
        value.to_owned()
    } else {
        format!("{value}.tar")
    };
    (name.encode_utf16().count() <= 200).then_some(name)
}

pub fn display_label(value: &str) -> Option<String> {
    let value = value.trim();
    if value.is_empty()
        || value.encode_utf16().count() > 200
        || value.chars().any(char::is_control)
        || value.contains(['/', '\\', '?', '&', '='])
        || value.get(1..2) == Some(":")
    {
        return None;
    }
    let scheme = value.find(':').is_some_and(|at| {
        at > 0
            && value.as_bytes()[..at]
                .iter()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.'))
    });
    (!scheme).then(|| value.to_owned())
}

pub fn valid_token(value: &str) -> bool {
    !value.trim().is_empty() && value.len() <= 1024 && !value.chars().any(char::is_control)
}

pub fn random_tag(parts: &[&str]) -> String {
    let mut hasher = RandomState::new().build_hasher();
    for part in parts {
        hasher.write(part.as_bytes());
        hasher.write_u8(0x1f);
    }
    format!("{:016x}", hasher.finish())
}

pub fn digest(parts: &[&str]) -> String {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for part in parts {
        for byte in part.as_bytes() {
            hash ^= u64::from(*byte);
            hash = hash.wrapping_mul(0x0100_0000_01b3);
        }
        hash ^= 0x1f;
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    format!("{hash:016x}")
}

/// Rejects absolute, parent-traversing and control-character archive paths.
pub fn safe_entry_path(path: &str) -> Option<String> {
    if path.starts_with('/') {
        return None;
    }
    let trimmed = path.trim_end_matches('/');
    if trimmed.is_empty() || trimmed.chars().count() > MAX_ARCHIVE_PATH_CHARS {
        return None;
    }
    if trimmed
        .chars()
        .any(|c| c.is_control() || c == '\\' || c == '\0')
    {
        return None;
    }
    let mut out = String::new();
    for segment in trimmed.split('/') {
        if segment.is_empty() || segment == "." || segment == ".." || segment.contains(':') {
            return None;
        }
        if !out.is_empty() {
            out.push('/');
        }
        out.push_str(segment);
    }
    Some(out)
}

pub fn view_of(record: CloudTaskRecord) -> CloudTaskView {
    CloudTaskView {
        task_id: record.task_id,
        kind: record.kind,
        state: record.state,
        file_name: record.file_name,
        size_bytes: record.size_bytes,
        progress_permille: record.progress_permille.min(1000),
        error_code: record.error_code,
    }
}

pub fn count_resolved(state: &CloudTaskState, completed: &mut u32, failed: &mut u32) {
    match state {
        CloudTaskState::Completed => *completed = completed.saturating_add(1),
        CloudTaskState::Failed | CloudTaskState::Removed => {
            *failed = failed.saturating_add(1);
        }
        _ => {}
    }
}

pub fn stable_code(error: DomainError) -> &'static str {
    match error {
        DomainError::NetworkFailed => "network_failed",
        DomainError::DriveTimeout => "network_failed",
        DomainError::UnsupportedCapability => "unsupported_capability",
        DomainError::TaskNotFound => "task_not_found",
        DomainError::PaginationLimit => "pagination_limit",
        _ => "cloud_poll_failed",
    }
}

#[cfg(test)]
mod tar_tests {
    use super::{display_label, tar_file_name, valid_request_id};

    #[test]
    fn tar_file_name_enforces_final_utf16_limit_and_tar_extension() {
        assert_eq!(tar_file_name("包.TAR").as_deref(), Some("包.TAR"));
        assert!(tar_file_name(&"a".repeat(196)).is_some());
        assert!(tar_file_name(&"a".repeat(197)).is_none());
    }

    #[test]
    fn tar_display_label_rejects_full_scheme_length_not_regex_prefix() {
        assert!(display_label("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa:private").is_none());
        assert!(display_label("mailto:private@example.test").is_none());
        assert_eq!(display_label("安全包.tar").as_deref(), Some("安全包.tar"));
    }

    #[test]
    fn tar_request_id_requires_canonical_lowercase_v4() {
        assert!(valid_request_id("123e4567-e89b-42d3-a456-426614174000"));
        assert!(!valid_request_id("123E4567-e89b-42d3-a456-426614174000"));
    }
}
