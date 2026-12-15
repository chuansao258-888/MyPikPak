//! Parsing and classification for cloud download links.

mod ed2k;
mod thunder;

use mypikpak_domain::cloud::CloudTaskKind;

use super::precheck::LineStatus;

pub(super) struct ParsedLink {
    pub status: LineStatus,
    pub kind: CloudTaskKind,
    pub hint: String,
    pub dedup_key: String,
}

pub(super) enum ParseResult {
    Parsed(ParsedLink),
    Invalid,
    Unsupported,
}

/// Parses one clipboard candidate through the same CLD-LINK classifier used
/// by cloud precheck and returns only a safe label plus the eventual URL.
pub(crate) fn clipboard_target(text: &str) -> Option<(&'static str, String, String)> {
    let (kind, target) = if text
        .get(..10)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("thunder://"))
    {
        ("thunder", thunder::decode(text).ok()?)
    } else if text
        .get(..7)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("ed2k://"))
    {
        ("ed2k", text.to_owned())
    } else if text
        .get(..6)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("ftp://"))
    {
        ("ftp", text.to_owned())
    } else {
        return None;
    };
    let ParseResult::Parsed(parsed) = classify(&target) else {
        return None;
    };
    Some((kind, target, parsed.hint))
}

pub(crate) fn thunder_target(text: &str) -> Result<Option<String>, ()> {
    if !text
        .get(..10)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("thunder://"))
    {
        return Ok(None);
    }
    thunder::decode(text).map(Some)
}

pub(super) fn classify(text: &str) -> ParseResult {
    if text
        .get(..8)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("magnet:?"))
    {
        return ParseResult::Parsed(ParsedLink {
            status: LineStatus::ValidMagnet,
            kind: CloudTaskKind::Magnet,
            hint: "磁力链接".into(),
            dedup_key: format!("magnet\u{1f}{}", text.to_ascii_lowercase()),
        });
    }
    if let Some(ed2k) = ed2k::parse(text) {
        return match ed2k {
            Some(parsed) => ParseResult::Parsed(ParsedLink {
                status: LineStatus::ValidUrl,
                kind: CloudTaskKind::Url,
                hint: format!(
                    "{} · {}",
                    sanitize_hint(&parsed.name),
                    human_size(parsed.size)
                ),
                dedup_key: format!("ed2k\u{1f}{}", parsed.hash.to_ascii_lowercase()),
            }),
            None => ParseResult::Invalid,
        };
    }
    if text
        .get(..10)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("thunder://"))
    {
        let Ok(inner) = thunder::decode(text) else {
            return ParseResult::Invalid;
        };
        let lower = inner.to_ascii_lowercase();
        if !lower.starts_with("http://")
            && !lower.starts_with("https://")
            && !lower.starts_with("ftp://")
            && !lower.starts_with("ed2k://")
            && !lower.starts_with("magnet:?")
        {
            return ParseResult::Invalid;
        }
        return classify(&inner);
    }
    let lower = text.to_ascii_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") || lower.starts_with("ftp://")
    {
        let Some(host) = url_host(text) else {
            return ParseResult::Invalid;
        };
        return ParseResult::Parsed(ParsedLink {
            status: LineStatus::ValidUrl,
            kind: CloudTaskKind::Url,
            hint: sanitize_hint(host),
            dedup_key: format!("url\u{1f}{lower}"),
        });
    }
    if text.contains("://") {
        ParseResult::Unsupported
    } else {
        ParseResult::Invalid
    }
}

/// Display size in the UI's own style (`42 B`, `12.1 KB`, `1.0 GB`).
fn human_size(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["KB", "MB", "GB", "TB"];
    if bytes < 1024 {
        return format!("{bytes} B");
    }
    let (mut value, mut unit) = (bytes as f64 / 1024.0, 0);
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        (value, unit) = (value / 1024.0, unit + 1);
    }
    format!("{value:.1} {}", UNITS[unit])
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

pub(super) fn sanitize_hint(value: &str) -> String {
    let hint = sanitize_display(value, 64);
    if hint.trim().is_empty() {
        "未命名".into()
    } else {
        hint
    }
}

/// R3/CLD-PV: one display-string cleaner for hints and third-party preview
/// names — control characters and path separators never survive, and the
/// length is capped before it crosses a boundary.
pub(super) fn sanitize_display(value: &str, max_chars: usize) -> String {
    value
        .chars()
        .filter(|c| !c.is_control() && !is_spoofing_format(*c) && *c != '/' && *c != '\\')
        .take(max_chars)
        .collect()
}

/// PV-CR-8: bidi overrides/isolates and zero-width marks can visually reorder
/// or hide third-party text, so they are dropped like control characters.
fn is_spoofing_format(c: char) -> bool {
    matches!(
        c as u32,
        0x200B..=0x200F | 0x202A..=0x202E | 0x2066..=0x2069 | 0xFEFF
    )
}

#[cfg(test)]
mod tests {
    use super::sanitize_display;

    #[test]
    fn sanitize_display_drops_bidi_and_zero_width() {
        let dirty = "a\u{200B}b\u{200F}c\u{202E}d\u{202C}e\u{2066}f\u{2069}g\u{FEFF}h";
        assert_eq!(sanitize_display(dirty, 160), "abcdefgh");
        // Ordinary text (including spaces) keeps its behaviour on the 64 hint path.
        assert_eq!(sanitize_display("示例 视频.mkv", 64), "示例 视频.mkv");
    }
}
