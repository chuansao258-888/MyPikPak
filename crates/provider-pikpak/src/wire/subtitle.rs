//! MED-01 `/oracle/subtitle` response: `{code:0, data:[...], result:"ok"}`.

use mypikpak_domain::playback::ServerSubtitleMatch;
use serde::{Deserialize, Deserializer};
use serde_json::Value;

use super::WireDecodeError;
use super::flex::{float_opt, number_opt, text_opt};
use super::links::is_downloadable;

/// One `data[]` element. `fingerprintf_score` is the server's misspelling and
/// must stay verbatim. Numbers also accept numeric strings (API-I13).
#[derive(Deserialize)]
struct SubtitleWire {
    #[serde(default, deserialize_with = "text_opt")]
    gcid: Option<String>,
    #[serde(default, deserialize_with = "text_opt")]
    cid: Option<String>,
    #[serde(default, deserialize_with = "text_opt")]
    url: Option<String>,
    #[serde(default, deserialize_with = "text_opt")]
    ext: Option<String>,
    #[serde(default, deserialize_with = "text_opt")]
    name: Option<String>,
    #[serde(default)]
    duration: Value,
    #[serde(default, deserialize_with = "strings")]
    languages: Vec<String>,
    #[serde(default)]
    source: Value,
    #[serde(default)]
    score: Value,
    #[serde(default)]
    fingerprintf_score: Value,
}

fn strings<'de, D>(deserializer: D) -> Result<Vec<String>, D::Error>
where
    D: Deserializer<'de>,
{
    let value = Value::deserialize(deserializer)?;
    Ok(value
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|item| item.as_str().map(str::to_owned))
        .collect())
}

impl SubtitleWire {
    /// A row without a usable https link, name or extension cannot be offered.
    fn into_match(self) -> Option<ServerSubtitleMatch> {
        let present = |value: Option<String>| value.filter(|text| !text.trim().is_empty());
        Some(ServerSubtitleMatch {
            url: present(self.url).filter(|url| is_downloadable(url))?,
            name: present(self.name)?,
            ext: present(self.ext)?,
            gcid: self.gcid.unwrap_or_default(),
            cid: self.cid.unwrap_or_default(),
            duration: number_opt(&self.duration),
            languages: self.languages,
            source: number_opt(&self.source).and_then(|value| i64::try_from(value).ok()),
            score: float_opt(&self.score),
            fingerprintf_score: float_opt(&self.fingerprintf_score),
        })
    }
}

/// `Err` when the body is not a success envelope. An empty `data` array is a
/// success; one unusable row is skipped instead of failing the list (PV-02).
pub fn decode_subtitles(body: &Value) -> Result<Vec<ServerSubtitleMatch>, WireDecodeError> {
    if body.get("code").and_then(number_opt) != Some(0) {
        return Err(WireDecodeError::Invalid);
    }
    let rows = body
        .get("data")
        .and_then(Value::as_array)
        .ok_or(WireDecodeError::Invalid)?;
    Ok(rows
        .iter()
        .filter_map(|row| SubtitleWire::deserialize(row).ok()?.into_match())
        .collect())
}
