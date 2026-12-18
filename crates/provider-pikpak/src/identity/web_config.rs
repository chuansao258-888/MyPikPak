use futures_util::{StreamExt, stream};
use mypikpak_core::session::PortResult;
use mypikpak_domain::error::DomainError;

use crate::transport::{classify, tuning};

pub trait WebConfigSource: Send + Sync {
    fn resolve_client_id<'a>(&'a self, login_page_url: &'a str) -> PortResult<'a, String>;
}

pub struct ReqwestWebConfigSource {
    planes: std::sync::Arc<crate::transport::planes::Planes>,
}

impl std::fmt::Debug for ReqwestWebConfigSource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ReqwestWebConfigSource")
    }
}

impl ReqwestWebConfigSource {
    pub fn new() -> Result<Self, crate::transport::TransportError> {
        Ok(Self {
            planes: crate::transport::planes::Planes::system()
                .map_err(|_| crate::transport::TransportError)?,
        })
    }
    pub fn with_planes(planes: std::sync::Arc<crate::transport::planes::Planes>) -> Self {
        Self { planes }
    }
}

impl WebConfigSource for ReqwestWebConfigSource {
    fn resolve_client_id<'a>(&'a self, login_page_url: &'a str) -> PortResult<'a, String> {
        Box::pin(async move {
            let fetch = async {
                let url = reqwest::Url::parse(login_page_url).ok()?;
                if url.scheme() != "https" || url.host_str().is_none() {
                    return None;
                }
                let origin = url.origin().ascii_serialization();
                let client = self
                    .planes
                    .client(crate::transport::planes::Plane::WebConfig);
                let response = client.get(url).send().await.ok()?;
                if !classify::is_success(&classify::signal_from_status(response.status().as_u16()))
                {
                    return None;
                }
                let html = response.text().await.ok()?;
                let paths = extract_script_paths(&html);
                let mut chunks: Vec<_> = stream::iter(paths.into_iter().enumerate())
                    .map(|(index, path)| {
                        let client = self
                            .planes
                            .client(crate::transport::planes::Plane::WebConfig);
                        let url = format!("{origin}{path}");
                        async move {
                            let response = client.get(url).send().await.ok()?;
                            if !classify::is_success(&classify::signal_from_status(
                                response.status().as_u16(),
                            )) {
                                return None;
                            }
                            Some((index, response.text().await.ok()?))
                        }
                    })
                    .buffer_unordered(8)
                    .filter_map(async |item| item)
                    .collect()
                    .await;
                chunks.sort_by_key(|(index, _)| *index);
                resolve_chunks(&chunks.into_iter().map(|(_, text)| text).collect::<Vec<_>>())
            };
            tokio::time::timeout(tuning::WEB_CONFIG_TIMEOUT, fetch)
                .await
                .ok()
                .flatten()
                .filter(|id| !id.is_empty())
                .ok_or(DomainError::AppleWebConfigUnavailable)
        })
    }
}

fn skip_space(bytes: &[u8], mut i: usize) -> usize {
    while i < bytes.len() && bytes[i].is_ascii_whitespace() {
        i += 1;
    }
    i
}
fn ident_start(b: u8) -> bool {
    b.is_ascii_alphabetic() || b == b'_' || b == b'$'
}
fn ident(b: u8) -> bool {
    ident_start(b) || b.is_ascii_digit()
}

pub fn extract_script_paths(html: &str) -> Vec<String> {
    let mut paths = Vec::new();
    let bytes = html.as_bytes();
    for (i, &quote) in bytes.iter().enumerate() {
        if quote != b'\'' && quote != b'"' {
            continue;
        }
        let tail = &html[i + 1..];
        let Some(rest) = tail.strip_prefix("/drive/") else {
            continue;
        };
        let len = rest
            .bytes()
            .take_while(|b| b.is_ascii_alphanumeric() || b"._-".contains(b))
            .count();
        let name = &rest[..len];
        if name.len() <= 3 || !name.ends_with(".js") || rest.as_bytes().get(len) != Some(&quote) {
            continue;
        }
        let path = format!("/drive/{name}");
        if !paths.contains(&path) {
            paths.push(path);
        }
        if paths.len() == 64 {
            break;
        }
    }
    paths
}

fn is_module_header_at(chunk: &str, mut j: usize) -> bool {
    let bytes = chunk.as_bytes();
    j = skip_space(bytes, j);
    let start = j;
    while bytes.get(j).is_some_and(u8::is_ascii_digit) {
        j += 1;
    }
    if j == start {
        return false;
    }
    j = skip_space(bytes, j);
    if bytes.get(j) != Some(&b':') {
        return false;
    }
    j = skip_space(bytes, j + 1);
    chunk[j..].starts_with("function") || bytes.get(j) == Some(&b'(')
}

pub fn parse_chunk(chunk: &str) -> Option<Vec<String>> {
    let anchor = chunk.find("loginInitOptions:{")?;
    let tail = &chunk[anchor + "loginInitOptions:{".len()..];
    let options = tail.split_once('}')?.0;
    let name = options.split(',').find_map(|property| {
        let property = property.trim_start();
        let rest = property
            .strip_prefix("clientId")?
            .trim_start()
            .strip_prefix(':')?
            .trim_start();
        let bytes = rest.as_bytes();
        if !bytes.first().copied().is_some_and(ident_start) {
            return None;
        }
        let len = bytes.iter().take_while(|&&b| ident(b)).count();
        rest[len..].trim().is_empty().then_some(&rest[..len])
    })?;
    let all = chunk.as_bytes();
    let module_start = (0..anchor)
        .rev()
        .find(|&i| (all[i] == b'{' || all[i] == b',') && is_module_header_at(chunk, i + 1))
        .map_or(0, |i| i + 1);
    let mut module_end = all.len();
    for i in anchor..all.len() {
        if all[i] != b'}' {
            continue;
        }
        let j = skip_space(all, i + 1);
        if all.get(j) == Some(&b',') && is_module_header_at(chunk, j + 1) {
            module_end = i;
            break;
        }
    }
    let scope = &chunk[module_start..module_end];
    let bytes = scope.as_bytes();
    let mut values = Vec::new();
    for (i, _) in scope.match_indices(name) {
        if i > 0 && (ident(bytes[i - 1]) || bytes[i - 1] == b'.') {
            continue;
        }
        let mut j = skip_space(bytes, i + name.len());
        if bytes.get(j) != Some(&b'=') || bytes.get(j + 1) == Some(&b'=') {
            continue;
        }
        j = skip_space(bytes, j + 1);
        let Some(&quote @ (b'\'' | b'"')) = bytes.get(j) else {
            continue;
        };
        let start = j + 1;
        j = start;
        while j < bytes.len() && !b"\"'\\".contains(&bytes[j]) {
            j += 1;
        }
        if j > start && bytes.get(j) == Some(&quote) {
            values.push(scope[start..j].to_owned());
        }
    }
    (!values.is_empty()).then_some(values)
}

pub fn resolve_chunks(chunks: &[String]) -> Option<String> {
    let (login_index, candidates) = chunks
        .iter()
        .enumerate()
        .find_map(|(i, chunk)| parse_chunk(chunk).map(|values| (i, values)))?;
    let corroborated: Vec<_> = candidates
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
        return corroborated
            .iter()
            .all(|value| *value == *first)
            .then(|| (*first).clone());
    }
    let first = candidates.first()?;
    candidates
        .iter()
        .all(|value| value == first)
        .then(|| first.clone())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn r11g_web_config_parse_resolves_login_init_options_client_id() {
        assert_eq!(
            extract_script_paths(
                "<script src='/drive/a.js'></script><script src=\"/drive/a.js\"></script><script src=\"/drive/b-1.js\"></script>"
            ),
            vec!["/drive/a.js", "/drive/b-1.js"]
        );
        let chunk = "loginInitOptions:{x:1, clientId : a};var a='good';var a='bad'}, 3 : (e)=>{var a='other'}";
        assert_eq!(
            resolve_chunks(&[chunk.into(), "client={id:'good'}".into()]).as_deref(),
            Some("good")
        );
        assert_eq!(resolve_chunks(&[chunk.into()]), None);
        let pre_decl = "{24975:function(e){var p='wrong-prev'},53456:function(e,r,n){var l='x',p='live-shape-id',m={loginInitOptions:{isLoginFlow:!0,clientId:p}}},99999:function(e){var p='wrong-next'}}";
        assert_eq!(
            resolve_chunks(&[pre_decl.into()]).as_deref(),
            Some("live-shape-id")
        );
        assert_eq!(
            parse_chunk("1:(e)=>{loginInitOptions:{clientId:a}};},3:(e)=>{var a='wrong'}"),
            None
        );
        assert_eq!(parse_chunk("loginInitOptions:{clientId:a};var a=''"), None);
    }
}
