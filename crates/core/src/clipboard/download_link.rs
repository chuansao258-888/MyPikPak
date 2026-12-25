use super::tokens::inside_web_address;
use crate::cloud::links;

// CLD-LINK-R3: cloud download links share the unified 16_384-char cap.
use crate::limits::CLOUD_LINK_MAX_CHARS;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClipboardLinkKind {
    Magnet,
    Ed2k,
    Thunder,
    Ftp,
}

/// Safe clipboard detection result. The URL remains inside the core and is
/// exchanged with the UI only through a one-shot cloud grant.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClipboardDownloadLink {
    pub kind: ClipboardLinkKind,
    pub uri: String,
    pub fingerprint: String,
    pub display_name: String,
}

pub fn parse_clipboard_download_link(text: &str) -> Option<ClipboardDownloadLink> {
    if text.chars().count() > CLOUD_LINK_MAX_CHARS {
        return None;
    }
    if let Some(link) = super::parse_magnet_link(text) {
        return Some(ClipboardDownloadLink {
            kind: ClipboardLinkKind::Magnet,
            uri: link.uri,
            fingerprint: link.fingerprint,
            display_name: link.display_name,
        });
    }

    let lowered = text.to_ascii_lowercase();
    let mut offset = 0;
    while offset < text.len() {
        let candidate = ["ed2k://", "thunder://", "ftp://"]
            .into_iter()
            .filter_map(|scheme| {
                lowered[offset..]
                    .find(scheme)
                    .map(|position| (offset + position, scheme))
            })
            .min_by_key(|(position, _)| *position);
        let (start, scheme) = candidate?;
        if inside_web_address(text, start)
            || text[..start].chars().next_back().is_some_and(|previous| {
                previous.is_ascii_alphanumeric() || matches!(previous, '+' | '-' | '.')
            })
        {
            offset = start + scheme.len();
            continue;
        }
        let raw: String = text[start..]
            .chars()
            .take_while(|ch| {
                !ch.is_whitespace() && !matches!(ch, '"' | '\'' | '<' | '>' | '`' | '\u{3000}')
            })
            .collect();
        let token = raw.trim_end_matches(['.', ',', ';', '!', '?', ')', ']', '}']);
        if let Some((kind, uri, display_name)) = links::clipboard_target(token) {
            let fingerprint =
                opaque_fingerprint(&format!("{scheme}\u{1f}{}", token.to_ascii_lowercase()));
            return Some(ClipboardDownloadLink {
                kind: match kind {
                    "ed2k" => ClipboardLinkKind::Ed2k,
                    "thunder" => ClipboardLinkKind::Thunder,
                    "ftp" => ClipboardLinkKind::Ftp,
                    _ => return None,
                },
                uri,
                fingerprint,
                display_name,
            });
        }
        offset = start + scheme.len();
    }
    None
}

/// R-CLD2: every supported download link in the text, in order of appearance,
/// deduped by fingerprint and capped at 20. Each entry reuses the single-link
/// parser, so the URI stays in the core and only safe display data leaves.
pub fn parse_clipboard_download_links(text: &str) -> Vec<ClipboardDownloadLink> {
    let mut links = Vec::new();
    if text.chars().count() > CLOUD_LINK_MAX_CHARS {
        return links;
    }
    let lowered = text.to_ascii_lowercase();
    let mut seen = std::collections::HashSet::new();
    let mut search_from = 0usize;
    while search_from < text.len() && links.len() < MAX_CLIPBOARD_LINKS {
        let Some((start, scheme_len, kind)) = next_scheme(&lowered, search_from) else {
            break;
        };
        if inside_web_address(text, start)
            || (kind != ClipboardLinkKind::Magnet
                && text[..start].chars().next_back().is_some_and(|previous| {
                    previous.is_ascii_alphanumeric() || matches!(previous, '+' | '-' | '.')
                }))
        {
            search_from = start + scheme_len;
            continue;
        }
        let token: String = text[start..]
            .chars()
            .take_while(|ch| {
                !ch.is_whitespace() && !matches!(ch, '"' | '\'' | '<' | '>' | '`' | '\u{3000}')
            })
            .collect();
        let candidate = token.trim_end_matches(['.', ',', ';', '!', '?', ')', ']', '}']);
        if let Some(link) = parse_clipboard_download_link(candidate)
            && seen.insert(link.fingerprint.clone())
        {
            links.push(link);
        }
        search_from = start + token.len().max(scheme_len);
    }
    links
}

/// R-CLD2: order-independent group identity for the 12 h de-dupe. Two
/// clipboard hits are the same group when their sorted fingerprints match.
pub fn clipboard_group_digest(links: &[ClipboardDownloadLink]) -> String {
    let mut fingerprints: Vec<&str> = links.iter().map(|link| link.fingerprint.as_str()).collect();
    fingerprints.sort_unstable();
    opaque_fingerprint(&fingerprints.join("\u{1f}"))
}

use crate::limits::MAX_CLIPBOARD_LINKS;

fn next_scheme(lowered: &str, from: usize) -> Option<(usize, usize, ClipboardLinkKind)> {
    [
        ("magnet:?", ClipboardLinkKind::Magnet),
        ("ed2k://", ClipboardLinkKind::Ed2k),
        ("thunder://", ClipboardLinkKind::Thunder),
        ("ftp://", ClipboardLinkKind::Ftp),
    ]
    .into_iter()
    .filter_map(|(scheme, kind)| {
        lowered
            .get(from..)?
            .find(scheme)
            .map(|position| (from + position, scheme.len(), kind))
    })
    .min_by_key(|(position, _, _)| *position)
}

fn opaque_fingerprint(value: &str) -> String {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for byte in value.bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{hash:016x}")
}
