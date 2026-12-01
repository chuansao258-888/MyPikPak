use std::time::{Duration, Instant};

use regex::Regex;

const LOGIN_URL: &str = "https://mypikpak.com/drive/login";
const BUDGET: Duration = Duration::from_secs(8);

// Called from both synchronous startup and async contexts; reqwest's blocking
// runtime must be created and dropped on its own thread.
pub(super) fn fetch() -> Option<String> {
    std::thread::spawn(fetch_inner).join().ok().flatten()
}

fn fetch_inner() -> Option<String> {
    let deadline = Instant::now() + BUDGET;
    let client = reqwest::blocking::Client::builder()
        .timeout(BUDGET)
        .build()
        .ok()?;
    let get = |url: &str| -> Option<String> {
        let remaining = deadline.checked_duration_since(Instant::now())?;
        client
            .get(url)
            .timeout(remaining)
            .send()
            .ok()?
            .error_for_status()
            .ok()?
            .text()
            .ok()
    };
    let html = get(LOGIN_URL)?;
    let scripts = Regex::new(r#"["'](/drive/[A-Za-z0-9._-]+\.js)["']"#).ok()?;
    let mut chunks = Vec::new();
    for path in scripts.captures_iter(&html).filter_map(|c| c.get(1)) {
        if let Some(chunk) = get(&format!("https://mypikpak.com{}", path.as_str())) {
            chunks.push(chunk);
        }
    }
    resolve_chunks(&chunks)
}

// Webpack may reuse a one-letter name in other modules. Only consider
// assignments after the options anchor and before the next webpack module.
fn parse_chunk(chunk: &str) -> Option<Vec<String>> {
    let tail = chunk.split_once("loginInitOptions:{")?.1;
    let options = tail.split_once('}')?.0;
    let property =
        Regex::new(r"(?:^|,)\s*clientId\s*:\s*([A-Za-z_$][A-Za-z0-9_$]*)\s*(?:,|$)").ok()?;
    let name = property.captures(options)?.get(1)?.as_str();
    let module_boundary = Regex::new(r"\}\s*,\s*\d+\s*:").ok()?;
    let scope = module_boundary
        .find(tail)
        .map_or(tail, |m| &tail[..m.start()]);
    let assignment = Regex::new(&format!(
        r#"(?:^|[^A-Za-z0-9_$\.]){}\s*=\s*["']([^"'\\]+)["']"#,
        regex::escape(name)
    ))
    .ok()?;
    let values: Vec<String> = assignment
        .captures_iter(scope)
        .filter_map(|c| c.get(1))
        .map(|m| m.as_str().to_owned())
        .collect();
    (!values.is_empty()).then_some(values)
}

fn resolve_chunks(chunks: &[String]) -> Option<String> {
    let (login_index, candidates) = chunks
        .iter()
        .enumerate()
        .find_map(|(i, chunk)| parse_chunk(chunk).map(|values| (i, values)))?;
    // The same literal can also occur in a separately delivered constants
    // chunk. Use it to disambiguate reused names when that evidence exists.
    let corroborated: Vec<&String> = candidates
        .iter()
        .filter(|candidate| {
            chunks.iter().enumerate().any(|(i, chunk)| {
                i != login_index
                    && chunk.to_ascii_lowercase().contains("client")
                    && (chunk.contains(&format!("\"{candidate}\""))
                        || chunk.contains(&format!("'{candidate}'")))
            })
        })
        .collect();
    if let Some(first) = corroborated.first() {
        if corroborated.iter().any(|value| *value != *first) {
            return None;
        }
        return Some((*first).clone());
    }
    // Without corroboration, conflicting bindings are ambiguous.
    let first = candidates.first()?;
    if candidates.iter().any(|value| value != first) {
        return None;
    }
    Some(first.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn r11g_web_config_parse_resolves_login_init_options_client_id() {
        let chunk = r#"(self.webpackChunk=self.webpackChunk||[]).push([[1],{1:(e,t)=>{var a="before-unrelated"},2:(e,t,n)=>{const o={loginInitOptions:{isLoginFlow:!0,apiOrigins:[x],clientId:a,redirectUri:y}};var a="synthetic-web-id";function f(){var a="later-unrelated"}},3:(e)=>{var a="other-module"}}])"#;
        let constants = r#"3:(e)=>{const clientConstants={x:"synthetic-web-id",y:"other"}}"#;
        assert_eq!(
            resolve_chunks(&[chunk.into(), constants.into()]).as_deref(),
            Some("synthetic-web-id")
        );
        assert_eq!(resolve_chunks(&[chunk.into()]), None);
        let single = r#"1:(e)=>{const o={loginInitOptions:{clientId:a}};var a="synthetic-web-id"},2:(e)=>{var a="other"}"#;
        assert_eq!(
            resolve_chunks(&[single.into()]).as_deref(),
            Some("synthetic-web-id")
        );
        assert_eq!(
            parse_chunk("loginInitOptions:{clientId:a};},3:(e)=>{var a='wrong'}"),
            None
        );
        assert_eq!(parse_chunk("loginInitOptions:{clientId:a};var a=''"), None);
    }
}
