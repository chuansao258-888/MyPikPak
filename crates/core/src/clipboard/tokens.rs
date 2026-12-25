//! Finds link candidates in free text; what counts as a link is decided by the callers.

const TOKEN_BREAK_CHARS: [char; 6] = ['"', '\'', '<', '>', '`', '\u{3000}'];

/// Every place where `scheme` (lower case) occurs, with the text from there up
/// to the next space or break character.
pub(super) fn link_tokens(text: &str, scheme: &str) -> Vec<(usize, String)> {
    let ends_token = |c: &char| c.is_whitespace() || TOKEN_BREAK_CHARS.contains(c);
    text.to_ascii_lowercase()
        .match_indices(scheme)
        .map(|(start, _)| {
            let token = text[start..].chars().take_while(|c| !ends_token(c));
            (start, token.collect())
        })
        .collect()
}

/// LC-52 (user 2026-12-25): an http or https address is never detected, so a
/// link that is only a part of one (`https://…?url=magnet:?…`) is not either.
/// `start` is where that link begins.
pub(super) fn inside_web_address(text: &str, start: usize) -> bool {
    let ends_word = |c: char| {
        c.is_whitespace() || TOKEN_BREAK_CHARS.contains(&c) || "，。；、：（）【】".contains(c)
    };
    let head = &text[..start];
    let word = head[head.rfind(ends_word).unwrap_or(0)..].to_ascii_lowercase();
    word.contains("http://") || word.contains("https://")
}
