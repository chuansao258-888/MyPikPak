use std::{
    collections::hash_map::RandomState,
    hash::{BuildHasher, Hasher},
};

pub const MAX_CLOUD_LINES: usize = 64;
pub const MAX_LIST_PAGES: usize = 8;
pub const MAX_ARCHIVE_PATHS: usize = 4096;
pub const MAX_ARCHIVE_PATH_CHARS: usize = 1024;
pub const POLL_INTERVAL_MS: u64 = 2_500;
pub const SUBSCRIPTION_BUFFER: usize = 4;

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
