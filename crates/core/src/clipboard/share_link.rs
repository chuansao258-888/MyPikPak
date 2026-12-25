/// CLIP-1: pure PikPak share-link recognition over clipboard text.
///
/// URL shape is OFFICIAL evidence (PikPak 2.16.1, read-only bundle audit
/// 2026-12-02): host whitelist `^https://((www|dev|stg)\.)?mypikpak\.[a-z]+`
/// (main.1469fcd0.js openExternal guard) and share path `${origin}/s/<id>`.
/// Passcode labels follow the official template `…\n密码: <code>\n…` with
/// 4–10 alphanumerics (`update-shared-passcode-placeholder`); the bare-line
/// form matches this app's own `clipboard_payload` (url "\n" passcode).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShareLink {
    pub url: String,
    pub passcode: Option<String>,
}

pub use crate::limits::MAX_CLIPBOARD_CHARS;

const SCHEME: &str = "https://";
use crate::limits::PASSCODE_MAX;
use crate::limits::PASSCODE_MIN;
const PASSCODE_SEPARATORS: [char; 6] = [' ', '\t', ':', '：', '=', '\u{3000}'];
const URL_BREAK_CHARS: [char; 6] = ['"', '\'', '<', '>', '`', '\u{3000}'];
const TRAILING_PUNCT: [char; 7] = ['.', ',', ';', ':', '!', '?', '：'];

pub fn parse_share_link(text: &str) -> Option<ShareLink> {
    if text.chars().count() > MAX_CLIPBOARD_CHARS {
        return None;
    }
    let url = extract_share_url(text)?;
    Some(ShareLink {
        url,
        passcode: extract_passcode(text),
    })
}

/// LC-25: extracts the bare share code from a bare code, a whitelisted PikPak
/// share link (with optional query/fragment), or text containing such a link.
/// Foreign hosts and invalid inputs return `None`.
pub fn normalize_share_code(input: &str) -> Option<String> {
    if input.chars().count() > MAX_CLIPBOARD_CHARS
        || input
            .chars()
            .any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t'))
    {
        return None;
    }
    let trimmed = input.trim();
    if is_share_code(trimmed) {
        return Some(trimmed.to_owned());
    }
    let url = extract_share_url(input)?;
    let (_, code) = url.rsplit_once("/s/")?;
    Some(code.to_owned())
}

fn is_share_host(host: &str) -> bool {
    let lowered = host.to_ascii_lowercase();
    let base = lowered
        .strip_prefix("www.")
        .or_else(|| lowered.strip_prefix("dev."))
        .or_else(|| lowered.strip_prefix("stg."))
        .unwrap_or(&lowered);
    let Some(tld) = base.strip_prefix("mypikpak.") else {
        return false;
    };
    !tld.is_empty() && tld.bytes().all(|b| b.is_ascii_alphabetic())
}

fn is_share_code(code: &str) -> bool {
    !code.is_empty()
        && code.len() <= 128
        && code
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

fn is_passcode(value: &str) -> bool {
    let count = value.chars().count();
    (PASSCODE_MIN..=PASSCODE_MAX).contains(&count)
        && value.bytes().all(|b| b.is_ascii_alphanumeric())
}

/// Returns the first normalized `https://<whitelisted host>/s/<code>` in the
/// text (query and fragment stripped), or `None`.
fn extract_share_url(text: &str) -> Option<String> {
    let lowered = text.to_ascii_lowercase();
    let mut search_from = 0usize;
    while let Some(position) = lowered[search_from..].find(SCHEME) {
        let absolute = search_from + position;
        search_from = absolute + SCHEME.len();
        let token: String = text[absolute..]
            .chars()
            .take_while(|c| !c.is_whitespace() && !URL_BREAK_CHARS.contains(c))
            .collect();
        if let Some(url) = normalize_share_url(&token) {
            return Some(url);
        }
    }
    None
}

fn normalize_share_url(token: &str) -> Option<String> {
    let without_scheme = if token[..SCHEME.len()].eq_ignore_ascii_case(SCHEME) {
        &token[SCHEME.len()..]
    } else {
        return None;
    };
    let host_end = without_scheme.find('/').unwrap_or(without_scheme.len());
    let host = &without_scheme[..host_end];
    if host.is_empty() || host.contains('@') || host.contains(':') {
        return None;
    }
    if !is_share_host(host) {
        return None;
    }
    let path = &without_scheme[host_end..];
    let after_marker = path.strip_prefix("/s/")?;
    let code_end = after_marker
        .find(['/', '?', '#'])
        .unwrap_or(after_marker.len());
    let code = after_marker[..code_end].trim_end_matches(TRAILING_PUNCT);
    if !is_share_code(code) {
        return None;
    }
    Some(format!("https://{}/s/{}", host.to_ascii_lowercase(), code))
}

const PASSCODE_LABELS: [&str; 8] = [
    "提取码",
    "访问码",
    "访问密码",
    "提取密码",
    "口令",
    "密码",
    "passcode",
    "password",
];

fn extract_passcode(text: &str) -> Option<String> {
    let lowered = text.to_ascii_lowercase();
    for label in PASSCODE_LABELS {
        let haystack = if label.is_ascii() { &lowered } else { text };
        let mut search_from = 0usize;
        while let Some(position) = haystack[search_from..].find(label) {
            let absolute = search_from + position + label.len();
            search_from = absolute;
            // ASCII lowercasing preserves byte offsets, and non-ASCII labels
            // are searched in the original text, so `absolute` is always a
            // char boundary of `text`.
            let after = &text[absolute..];
            let separator_len = after
                .char_indices()
                .take_while(|(_, c)| PASSCODE_SEPARATORS.contains(c))
                .map(|(index, c)| index + c.len_utf8())
                .last()
                .unwrap_or(0);
            let value: String = after[separator_len..]
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric())
                .collect();
            if is_passcode(&value) {
                return Some(value);
            }
        }
    }
    // Bare-line form: this app's share copy writes `url\npasscode`.
    text.lines()
        .map(str::trim)
        .find(|line| !line.contains(SCHEME) && !line.contains('/') && is_passcode(line))
        .map(str::to_owned)
}
