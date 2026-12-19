/// CLIP-2a / MAG-1a: pure `magnet:` recognition over clipboard text and argv.
///
/// Shape follows BEP 9 (`magnet:?xt=urn:btih:<hash>&dn=<encoded name>`); the
/// official client hands the whole URI to `cloud.task.create` unchanged, so the
/// extracted token keeps its original case except for the scheme. Only the
/// derived `fingerprint` and the safe `display_name` are fit for display.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MagnetLink {
    pub uri: String,
    pub fingerprint: String,
    pub display_name: String,
}

const SCHEME: &str = "magnet:?";
const TOKEN_BREAK_CHARS: [char; 6] = ['"', '\'', '<', '>', '`', '\u{3000}'];
use crate::limits::DISPLAY_NAME_MAX_CHARS;
const DISPLAY_NAME_PREFIX_CHARS: usize = 8;

/// CLIP-2c label fallback (also the `dn`-less form prefix).
const MAGNET_FALLBACK: &str = "磁力链接";

pub fn parse_magnet_link(text: &str) -> Option<MagnetLink> {
    magnet_in_text(text)
}

/// MAG-1a: first command-line argument that carries a `magnet:` URI (argv[0]
/// is excluded by the caller). Arguments that merely look like flags, and
/// quoted or padded forms of the same URI, are handled by the text finder.
pub fn extract_magnet_from_args<I, S>(args: I) -> Option<MagnetLink>
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    args.into_iter().find_map(|arg| {
        let trimmed = arg.as_ref().trim();
        if trimmed.is_empty() {
            return None;
        }
        magnet_in_text(trimmed)
    })
}

/// First plausible `magnet:?…` token in the text, or `None`. Oversized input is
/// rejected before scanning so a huge clipboard dump costs nothing.
fn magnet_in_text(text: &str) -> Option<MagnetLink> {
    if text.chars().count() > crate::limits::CLOUD_LINK_MAX_CHARS {
        return None;
    }
    let lowered = text.to_ascii_lowercase();
    let mut search_from = 0usize;
    while let Some(position) = lowered[search_from..].find(SCHEME) {
        let absolute = search_from + position;
        search_from = absolute + SCHEME.len();
        let token: String = text[absolute..]
            .chars()
            .take_while(|c| !c.is_whitespace() && !TOKEN_BREAK_CHARS.contains(c))
            .collect();
        if let Some(link) = normalize_magnet(&token) {
            return Some(link);
        }
    }
    None
}

fn normalize_magnet(token: &str) -> Option<MagnetLink> {
    if !token[..token.len().min(SCHEME.len())].eq_ignore_ascii_case(SCHEME) {
        return None;
    }
    if token.chars().any(char::is_control) {
        return None;
    }
    let query = &token[SCHEME.len()..];
    let has_key = query.split('&').any(|pair| {
        pair.find('=')
            .is_some_and(|equals| equals > 0 && !pair[..equals].is_empty())
    });
    if !has_key && query.is_empty() {
        return None;
    }
    let uri = format!("{SCHEME}{query}");
    let infohash = infohash_of(query);
    let fingerprint = match &infohash {
        Some(hash) => hash.to_ascii_lowercase(),
        None => uri.to_ascii_lowercase(),
    };
    let display_name = match query_value(query, "dn").map(decode_display_name) {
        Some(name) if !name.is_empty() => name,
        _ => match &infohash {
            Some(hash) => {
                let prefix: String = hash.chars().take(DISPLAY_NAME_PREFIX_CHARS).collect();
                format!("{MAGNET_FALLBACK} ({prefix}…)")
            }
            None => MAGNET_FALLBACK.to_owned(),
        },
    };
    Some(MagnetLink {
        uri,
        fingerprint,
        display_name,
    })
}

/// Value of the first `key=` pair in a magnet query (case-insensitive key).
fn query_value<'a>(query: &'a str, key: &str) -> Option<&'a str> {
    query.split('&').find_map(|pair| {
        let (name, value) = pair.split_once('=')?;
        name.eq_ignore_ascii_case(key).then_some(value)
    })
}

/// BEP 9 carries the infohash as `xt=urn:btih:<base16|base32>`; the legacy
/// `btih=` shorthand is accepted too. Anything else (`ed2k`, malformed padding)
/// has no infohash, so the fingerprint falls back to the whole URI.
fn infohash_of(query: &str) -> Option<String> {
    for pair in query.split('&') {
        let Some((name, value)) = pair.split_once('=') else {
            continue;
        };
        let candidate = if name.eq_ignore_ascii_case("xt") {
            split_ascii_prefix(value, "urn:btih:")?
        } else if name.eq_ignore_ascii_case("btih") {
            value
        } else {
            continue;
        };
        if !candidate.is_empty() && candidate.bytes().all(|byte| byte.is_ascii_alphanumeric()) {
            return Some(candidate.to_ascii_lowercase());
        }
    }
    None
}

fn split_ascii_prefix<'a>(value: &'a str, prefix: &str) -> Option<&'a str> {
    let head = value.get(..prefix.len())?;
    head.eq_ignore_ascii_case(prefix)
        .then(|| value.get(prefix.len()..))
        .flatten()
}

fn decode_display_name(raw: &str) -> String {
    let decoded = percent_decode(raw);
    let cleaned: String = decoded
        .chars()
        .filter(|c| !c.is_control())
        .collect::<String>()
        .trim()
        .chars()
        .take(DISPLAY_NAME_MAX_CHARS)
        .collect();
    cleaned.trim().to_owned()
}

/// Percent-decodes `+` as a space (BEP 9 allows both forms); malformed escapes
/// stay literal and invalid UTF-8 becomes the replacement character, so the
/// result is always display-safe text.
fn percent_decode(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut index = 0usize;
    while index < bytes.len() {
        match bytes[index] {
            b'%' if index + 2 < bytes.len() => {
                let hi = (bytes[index + 1] as char).to_digit(16);
                let lo = (bytes[index + 2] as char).to_digit(16);
                match (hi, lo) {
                    (Some(hi), Some(lo)) => {
                        out.push((hi * 16 + lo) as u8);
                        index += 3;
                    }
                    _ => {
                        out.push(b'%');
                        index += 1;
                    }
                }
            }
            b'+' => {
                out.push(b' ');
                index += 1;
            }
            byte => {
                out.push(byte);
                index += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}
