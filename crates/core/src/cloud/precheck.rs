//! Pure, offline precheck for cloud download input lines.

use std::collections::HashSet;

use mypikpak_domain::cloud::CloudTaskKind;

pub const MAX_PRECHECK_LINES: usize = 128;
const MAX_LINE_CHARS: usize = 2048;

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
        });
    }
    checks
}

fn check_line(line: &LinkInput, seen: &mut HashSet<String>) -> LineCheck {
    let text = line.text.trim();
    if text.is_empty() {
        return empty(line.index, LineStatus::Empty);
    }
    if text.chars().count() > MAX_LINE_CHARS || text.chars().any(char::is_control) {
        return empty(line.index, LineStatus::InvalidFormat);
    }
    if text.len() >= 8 && text[..8].eq_ignore_ascii_case("magnet:?") {
        let hint = "磁力链接".to_string();
        if !seen.insert(format!("magnet\u{1f}{}", text.to_ascii_lowercase())) {
            return LineCheck {
                index: line.index,
                status: LineStatus::Duplicate,
                kind: Some(CloudTaskKind::Magnet),
                display_hint: hint,
            };
        }
        return LineCheck {
            index: line.index,
            status: LineStatus::ValidMagnet,
            kind: Some(CloudTaskKind::Magnet),
            display_hint: hint,
        };
    }
    let lower = text.to_ascii_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") {
        let Some(host) = url_host(text) else {
            return empty(line.index, LineStatus::InvalidFormat);
        };
        let hint = sanitize_hint(host);
        if !seen.insert(format!("url\u{1f}{}", lower)) {
            return LineCheck {
                index: line.index,
                status: LineStatus::Duplicate,
                kind: Some(CloudTaskKind::Url),
                display_hint: hint,
            };
        }
        return LineCheck {
            index: line.index,
            status: LineStatus::ValidUrl,
            kind: Some(CloudTaskKind::Url),
            display_hint: hint,
        };
    }
    if text.contains("://") {
        return empty(line.index, LineStatus::Unsupported);
    }
    empty(line.index, LineStatus::InvalidFormat)
}

fn empty(index: u32, status: LineStatus) -> LineCheck {
    LineCheck {
        index,
        status,
        kind: None,
        display_hint: String::new(),
    }
}

fn url_host(text: &str) -> Option<&str> {
    let rest = text.split_once("://")?.1;
    let rest = rest.split(['/', '?', '#']).next()?;
    let host = rest.split('@').next_back()?.split(':').next()?;
    if host.is_empty()
        || !host
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
    {
        return None;
    }
    Some(host)
}

fn sanitize_hint(value: &str) -> String {
    let hint: String = value
        .chars()
        .filter(|c| !c.is_control() && *c != '/' && *c != '\\')
        .take(64)
        .collect();
    if hint.trim().is_empty() {
        "未命名".into()
    } else {
        hint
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
                LineStatus::Unsupported,
                LineStatus::InvalidFormat,
                LineStatus::Duplicate,
                LineStatus::TorrentPath,
            ]
        );
        assert_eq!(checks[0].display_hint, "example.com");
        assert_eq!(checks[6].display_hint, "sample.torrent");
        assert!(!checks[0].display_hint.contains('/'));
    }
}
