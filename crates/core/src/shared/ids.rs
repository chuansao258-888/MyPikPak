//! Core id/tag generation entry point (BE-R7). Callers inject the clock/entropy
//! bytes; core never reads a wall clock or a CSPRNG here. Every generated id
//! also mixes a per-process monotonic sequence so two ids issued in the same
//! millisecond stay distinct.

use std::sync::atomic::{AtomicU64, Ordering};

use mypikpak_domain::{ids as domain_ids, transfers::OperationId};

static SEQUENCE: AtomicU64 = AtomicU64::new(0);

fn next_tag(bytes: &[u8], parts: &[&str]) -> String {
    let sequence = SEQUENCE.fetch_add(1, Ordering::Relaxed).to_le_bytes();
    let mut mixed = Vec::with_capacity(bytes.len() + sequence.len());
    mixed.extend_from_slice(bytes);
    mixed.extend_from_slice(&sequence);
    domain_ids::random_tag(&mixed, parts)
}

/// 16 lowercase hex digits derived from the injected bytes and a fresh
/// per-process sequence value.
pub fn new_id(bytes: &[u8]) -> String {
    next_tag(bytes, &[])
}

/// 16 lowercase hex digits derived from the injected bytes, parts and a fresh
/// per-process sequence value (unique per call).
pub fn random_tag(bytes: &[u8], parts: &[&str]) -> String {
    next_tag(bytes, parts)
}

/// Deterministic 16-hex content digest (same input, same output; not an id).
pub fn stable_tag(bytes: &[u8], parts: &[&str]) -> String {
    domain_ids::random_tag(bytes, parts)
}

/// Operation id shaped as `"<prefix>-<tag>"` from injected bytes and parts;
/// unique per call.
pub fn new_operation_id(bytes: &[u8], prefix: &str, parts: &[&str]) -> OperationId {
    OperationId(format!("{prefix}-{}", next_tag(bytes, parts)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn is_tag(value: &str) -> bool {
        value.len() == 16
            && value
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
    }

    // The legacy writers used RandomState, so their exact value was not
    // reproducible; this pins the legacy 16-lowercase-hex shape and the new
    // per-call uniqueness without claiming a legacy value match.
    #[test]
    fn ids_random_tag_has_legacy_hex_format_and_unique_calls() {
        for parts in [&["a", "b"][..], &[], &["account", "request", "key"]] {
            let tag = random_tag(b"seed-0001", parts);
            assert!(is_tag(&tag));
            assert_ne!(tag, random_tag(b"seed-0001", parts));
            assert_ne!(tag, random_tag(b"seed-0002", parts));
        }
        assert_eq!(stable_tag(&[1, 2, 3], &["a", "b"]), "de5b85871df39a93");
        assert_eq!(
            stable_tag(&[1, 2, 3], &["a", "b"]),
            stable_tag(&[1, 2, 3], &["a", "b"])
        );
        let id = new_id(b"entropy");
        assert!(is_tag(&id));
        assert_ne!(id, new_id(b"entropy"));
        let operation = new_operation_id(b"entropy", "upload", &["part"]).0;
        assert!(operation.starts_with("upload-"));
        assert!(is_tag(operation.strip_prefix("upload-").unwrap()));
        assert_ne!(
            operation,
            new_operation_id(b"entropy", "upload", &["part"]).0
        );
    }

    #[test]
    fn ids_unique_within_same_ms() {
        let clock = 1_700_000_000_000_u64.to_le_bytes();
        let mut seen = std::collections::HashSet::new();
        for _ in 0..64 {
            assert!(seen.insert(new_id(&clock)));
            assert!(seen.insert(random_tag(&clock, &["account", "upload", "key"])));
            assert!(seen.insert(new_operation_id(&clock, "extract", &["archive"]).0));
        }
        assert_eq!(seen.len(), 64 * 3);
    }
}
