pub(super) struct Ed2kLink {
    pub name: String,
    pub size: u64,
    pub hash: String,
}

pub(super) fn parse(text: &str) -> Option<Option<Ed2kLink>> {
    if !text
        .get(..7)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("ed2k://"))
    {
        return None;
    }
    let normalized = replace_encoded_pipes(text);
    let parts: Vec<_> = normalized.split('|').collect();
    if parts.len() < 5 || !parts[1].eq_ignore_ascii_case("file") {
        return Some(None);
    }
    let name = decode_percent(parts[2]);
    let size = parts[3].parse::<u64>().ok();
    let hash = parts[4];
    if name.is_empty() || !is_hex_hash(hash) || size.is_none() {
        return Some(None);
    }
    Some(Some(Ed2kLink {
        name,
        size: size.unwrap(),
        hash: hash.to_string(),
    }))
}

fn is_hex_hash(hash: &str) -> bool {
    hash.len() == 32 && hash.bytes().all(|byte| byte.is_ascii_hexdigit())
}

/// Decodes the `%XX` escapes ed2k uses inside the file name. Falls back to the
/// raw name when the decoded bytes are not valid UTF-8.
fn decode_percent(name: &str) -> String {
    let bytes = name.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%'
            && index + 2 < bytes.len()
            && let (Some(high), Some(low)) =
                (hex_value(bytes[index + 1]), hex_value(bytes[index + 2]))
        {
            out.push((high << 4) | low);
            index += 3;
            continue;
        }
        out.push(bytes[index]);
        index += 1;
    }
    String::from_utf8(out).unwrap_or_else(|_| name.to_string())
}

fn hex_value(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

fn replace_encoded_pipes(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let mut index = 0;
    while index < bytes.len() {
        if index + 2 < bytes.len()
            && bytes[index] == b'%'
            && bytes[index + 1].eq_ignore_ascii_case(&b'7')
            && bytes[index + 2].eq_ignore_ascii_case(&b'c')
        {
            out.push('|');
            index += 3;
        } else {
            let ch = text[index..].chars().next().expect("valid UTF-8 boundary");
            out.push(ch);
            index += ch.len_utf8();
        }
    }
    out
}
