use crate::http::allowed;
use mypikpak_core::library::ports::Site;
use mypikpak_domain::{error::DomainError, library::*};
use serde::Deserialize;
use serde_json::{Value, json};

pub fn search(word: &str) -> Value {
    json!({"query":"query Search($queryWord: String!) { legacySearchPPV(limit: 5, floor: AV, queryWord: $queryWord, sort: RELEASE_DATE) { result { contents { id } } } }","variables":{"queryWord":word}})
}
pub fn detail(id: &str) -> Value {
    json!({"query":"query ContentPageData($id: ID!) { ppvContent(id: $id) { id title description makerContentId duration makerReleasedAt deliveryStartDate packageImage { largeUrl mediumUrl } maker { id name } label { id name } series { id name } directors { id name } actresses { id name imageUrl } genres { id name } } }","variables":{"id":id}})
}
pub fn ids(data: &Value) -> Result<Vec<String>, DomainError> {
    data.pointer("/data/legacySearchPPV/result/contents")
        .and_then(Value::as_array)
        .ok_or(DomainError::DriveInvalidResponse)?
        .iter()
        .take(5)
        .map(|v| {
            v["id"]
                .as_str()
                .filter(|s| s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_'))
                .map(str::to_owned)
                .ok_or(DomainError::DriveInvalidResponse)
        })
        .collect()
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Detail {
    id: String,
    title: String,
    maker_content_id: Option<String>,
    duration: Option<u32>,
    description: Option<String>,
    maker_released_at: Option<String>,
    delivery_start_date: Option<String>,
}
fn name(v: &Value) -> String {
    v["name"].as_str().unwrap_or_default().trim().to_owned()
}
fn names(v: &Value) -> Vec<String> {
    v.as_array()
        .into_iter()
        .flatten()
        .map(name)
        .filter(|s| !s.is_empty())
        .collect()
}
pub fn parse(data: &Value, code: &str) -> Result<Option<ScrapeCandidate>, DomainError> {
    let v = data
        .pointer("/data/ppvContent")
        .ok_or(DomainError::DriveInvalidResponse)?;
    if v.is_null() {
        return Ok(None);
    }
    let d: Detail =
        serde_json::from_value(v.clone()).map_err(|_| DomainError::DriveInvalidResponse)?;
    if d.maker_content_id
        .as_deref()
        .is_some_and(|c| !c.is_empty() && !c.eq_ignore_ascii_case(code))
    {
        return Ok(None);
    }
    let fanart = v["packageImage"]["largeUrl"]
        .as_str()
        .filter(|s| {
            allowed(Site::Dmm, s)
                && s.starts_with("https://awsimgsrc.dmm.co.jp/")
                && s.ends_with("pl.jpg")
        })
        .unwrap_or_default()
        .to_owned();
    let actor_thumbs = v["actresses"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|a| {
            let url = a["imageUrl"].as_str()?;
            allowed(Site::Dmm, url).then(|| (name(a), url.to_owned()))
        })
        .collect();
    let cover = if fanart.is_empty() {
        CoverSource::NoOfficialCover
    } else {
        CoverSource::DmmOfficialHd
    };
    let metadata = NfoMetadata {
        code: code.into(),
        title: d.title,
        plot: d.description.unwrap_or_default(),
        runtime_min: d.duration.map(|s| s / 60),
        release_date: d
            .maker_released_at
            .or(d.delivery_start_date)
            .unwrap_or_default()
            .chars()
            .take(10)
            .collect(),
        studio: name(&v["maker"]),
        label: name(&v["label"]),
        series: name(&v["series"]),
        directors: names(&v["directors"]),
        actors: names(&v["actresses"]),
        tags: names(&v["genres"]),
        actor_thumbs,
        fanart,
        website: format!("https://video.dmm.co.jp/av/content/?id={}", d.id),
        ..Default::default()
    };
    Ok(Some(ScrapeCandidate {
        candidate_id: d.id,
        metadata,
        cover,
        source: ScrapeSourceKind::Dmm,
        diff: Default::default(),
    }))
}
