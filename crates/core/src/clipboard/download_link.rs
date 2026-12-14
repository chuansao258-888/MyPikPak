use crate::cloud::links;

use super::MAX_CLIPBOARD_CHARS;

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
    if text.chars().count() > MAX_CLIPBOARD_CHARS {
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
        if text[..start].chars().next_back().is_some_and(|previous| {
            previous.is_ascii_alphanumeric() || matches!(previous, '+' | '-' | '.')
        }) {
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

fn opaque_fingerprint(value: &str) -> String {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for byte in value.bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{hash:016x}")
}
