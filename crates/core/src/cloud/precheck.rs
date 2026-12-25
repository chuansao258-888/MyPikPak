//! Pure, offline precheck for cloud download input lines.

use std::collections::HashSet;

use mypikpak_domain::cloud::CloudTaskKind;

use super::links::{self, ParseResult, sanitize_hint};

pub use crate::limits::{CLOUD_LINK_MAX_CHARS, MAX_PRECHECK_LINES};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LinkInput {
    pub index: u32,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TorrentInput {
    pub index: u32,
    pub display_name: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineStatus {
    ValidUrl,
    ValidMagnet,
    TorrentPath,
    Empty,
    Duplicate,
    InvalidFormat,
    Unsupported,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LineCheck {
    pub index: u32,
    pub status: LineStatus,
    pub kind: Option<CloudTaskKind>,
    pub display_hint: String,
    /// SPC-B05: the size the link itself states, when it states one.
    pub size_bytes: Option<u64>,
}

/// Classifies every line without any network or provider call. Raw text is only
/// used transiently and never appears in the returned checks.
pub fn precheck_lines(links: &[LinkInput], torrents: &[TorrentInput]) -> Vec<LineCheck> {
    let mut seen = HashSet::new();
    let mut checks = Vec::with_capacity(links.len() + torrents.len());
    for line in links {
        checks.push(check_line(line, &mut seen));
    }
    for torrent in torrents {
        checks.push(LineCheck {
            index: torrent.index,
            status: LineStatus::TorrentPath,
            kind: Some(CloudTaskKind::Torrent),
            display_hint: sanitize_hint(&torrent.display_name),
            size_bytes: None,
        });
    }
    checks
}

fn check_line(line: &LinkInput, seen: &mut HashSet<String>) -> LineCheck {
    let text = line.text.trim();
    if text.is_empty() {
        return empty(line.index, LineStatus::Empty);
    }
    if text.chars().count() > CLOUD_LINK_MAX_CHARS || text.chars().any(char::is_control) {
        return empty(line.index, LineStatus::InvalidFormat);
    }
    match links::classify(text) {
        ParseResult::Invalid => empty(line.index, LineStatus::InvalidFormat),
        ParseResult::Unsupported => empty(line.index, LineStatus::Unsupported),
        ParseResult::Parsed(parsed) => {
            let duplicate = !seen.insert(parsed.dedup_key);
            LineCheck {
                index: line.index,
                status: if duplicate {
                    LineStatus::Duplicate
                } else {
                    parsed.status
                },
                kind: Some(parsed.kind),
                display_hint: parsed.hint,
                size_bytes: parsed.size,
            }
        }
    }
}

fn empty(index: u32, status: LineStatus) -> LineCheck {
    LineCheck {
        index,
        status,
        kind: None,
        display_hint: String::new(),
        size_bytes: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn link(index: u32, text: &str) -> LinkInput {
        LinkInput {
            index,
            text: text.into(),
        }
    }

    #[test]
    fn classifies_each_line() {
        let checks = precheck_lines(
            &[
                link(0, "https://example.com/file.bin"),
                link(1, "magnet:?xt=urn:btih:abc"),
                link(2, "  "),
                link(3, "ftp://example.com/file.bin"),
                link(4, "not a link"),
                link(5, "https://example.com/file.bin"),
                link(7, "sftp://example.com/file.bin"),
            ],
            &[TorrentInput {
                index: 6,
                display_name: "sample.torrent".into(),
            }],
        );
        let statuses: Vec<_> = checks.iter().map(|check| check.status).collect();
        assert_eq!(
            statuses,
            vec![
                LineStatus::ValidUrl,
                LineStatus::ValidMagnet,
                LineStatus::Empty,
                LineStatus::ValidUrl,
                LineStatus::InvalidFormat,
                LineStatus::Duplicate,
                LineStatus::Unsupported,
                LineStatus::TorrentPath,
            ]
        );
        assert_eq!(checks[0].display_hint, "example.com");
        assert_eq!(checks[3].kind, Some(CloudTaskKind::Url));
        assert_eq!(checks[3].display_hint, "example.com");
        assert_eq!(checks[7].display_hint, "sample.torrent");
        assert!(!checks[0].display_hint.contains('/'));
    }

    #[test]
    fn link_length_cap_is_unified_16384() {
        let base = "https://example.com/";
        let at_cap = format!("{base}{}", "a".repeat(CLOUD_LINK_MAX_CHARS - base.len()));
        let over_cap = format!(
            "{base}{}",
            "a".repeat(CLOUD_LINK_MAX_CHARS - base.len() + 1)
        );
        assert_eq!(at_cap.chars().count(), CLOUD_LINK_MAX_CHARS);
        assert_eq!(
            precheck_lines(&[link(0, &at_cap)], &[])[0].status,
            LineStatus::ValidUrl
        );
        assert_eq!(
            precheck_lines(&[link(0, &over_cap)], &[])[0].status,
            LineStatus::InvalidFormat
        );
    }
}
