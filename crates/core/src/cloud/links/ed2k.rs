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
    if parts.len() < 5 {
        return Some(None);
    }
    let name = parts[2];
    let size = parts[3].parse::<u64>().ok();
    let hash = parts[4];
    if name.is_empty() || hash.is_empty() || size.is_none() {
        return Some(None);
    }
    Some(Some(Ed2kLink {
        name: name.to_string(),
        size: size.unwrap(),
        hash: hash.to_string(),
    }))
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
