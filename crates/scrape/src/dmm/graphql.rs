use crate::http::allowed;
use mypikpak_core::library::ports::{PhotoActor, Site};
use mypikpak_domain::{error::DomainError, library::*};
use serde::Deserialize;
use serde_json::{Value, json};

pub fn search(word: &str) -> Value {
    json!({"query":"query Search($queryWord: String!) { legacySearchPPV(limit: 5, floor: AV, queryWord: $queryWord, sort: RELEASE_DATE) { result { contents { id } } } }","variables":{"queryWord":word}})
}
pub fn detail(id: &str) -> Value {
    json!({"query":"query ContentPageData($id: ID!) { ppvContent(id: $id) { id title description makerContentId duration makerReleasedAt deliveryStartDate packageImage { largeUrl mediumUrl } maker { id name } label { id name } series { id name } directors { id name } actresses { id name imageUrl } genres { id name } } }","variables":{"id":id}})
}
/// LC-98 R1: the performers of every work in one request, one alias per id.
pub fn performers_of(ids: &[String]) -> Value {
    aliased("Performers", ids, "id actresses { name imageUrl }")
}
/// The actors of a `performers_of` answer, in work and cast order.
pub fn performers(data: &Value, asked: usize) -> Result<Vec<PhotoActor>, DomainError> {
    let answers = data
        .pointer("/data")
        .and_then(Value::as_object)
        .ok_or(DomainError::DriveInvalidResponse)?;
    let mut actors = Vec::new();
    for i in 0..asked {
        let v = answers
            .get(&format!("a{i}"))
            .ok_or(DomainError::DriveInvalidResponse)?;
        if v.is_null() {
            continue;
        }
        content_id(v)?;
        let Some(actresses) = v.get("actresses") else {
            continue;
        };
        if actresses.is_null() {
            continue;
        }
        let actresses = actresses
            .as_array()
            .ok_or(DomainError::DriveInvalidResponse)?;
        for actress in actresses {
            let Some(object) = actress.as_object() else {
                return Err(DomainError::DriveInvalidResponse);
            };
            let name = match object.get("name") {
                Some(Value::String(value)) => value.trim(),
                None | Some(Value::Null) => continue,
                _ => return Err(DomainError::DriveInvalidResponse),
            };
            let photo = match object.get("imageUrl") {
                Some(Value::String(value)) if !value.is_empty() => value,
                None | Some(Value::Null) => continue,
                Some(Value::String(_)) => continue,
                _ => return Err(DomainError::DriveInvalidResponse),
            };
            if !name.is_empty() {
                actors.push(PhotoActor {
                    name: name.to_owned(),
                    photo: photo.to_owned(),
                });
            }
        }
    }
    Ok(actors)
}
/// SCR-R3: asks for every id at once, one alias `a{i}` per id.
pub fn known_ids(ids: &[String]) -> Value {
    aliased("Ids", ids, "id makerContentId")
}
/// One request for many works: the alias `a{i}` answers for the id at `i`.
fn aliased(operation: &str, ids: &[String], fields: &str) -> Value {
    let declared: Vec<String> = (0..ids.len()).map(|i| format!("$i{i}: ID!")).collect();
    let works: Vec<String> = (0..ids.len())
        .map(|i| format!("a{i}: ppvContent(id: $i{i}) {{ {fields} }}"))
        .collect();
    let variables: serde_json::Map<String, Value> = ids
        .iter()
        .enumerate()
        .map(|(i, id)| (format!("i{i}"), Value::from(id.as_str())))
        .collect();
    let query = format!(
        "query {operation}({}) {{ {} }}",
        declared.join(", "),
        works.join(" ")
    );
    json!({"query":query,"variables":variables})
}
/// The ids of a `known_ids` answer whose maker number is `code`, in the order asked.
pub fn known_hits(data: &Value, code: &str, asked: usize) -> Result<Vec<String>, DomainError> {
    let answers = data
        .pointer("/data")
        .and_then(Value::as_object)
        .ok_or(DomainError::DriveInvalidResponse)?;
    let mut hits = vec![];
    for i in 0..asked {
        let v = answers
            .get(&format!("a{i}"))
            .ok_or(DomainError::DriveInvalidResponse)?;
        if v.is_null() {
            continue;
        }
        let id = content_id(v)?;
        let number = match &v["makerContentId"] {
            Value::Null => "",
            Value::String(number) => number,
            _ => return Err(DomainError::DriveInvalidResponse),
        };
        if number.eq_ignore_ascii_case(code) {
            hits.push(id);
        }
    }
    Ok(hits)
}
fn content_id(v: &Value) -> Result<String, DomainError> {
    v["id"]
        .as_str()
        .filter(|s| s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_'))
        .map(str::to_owned)
        .ok_or(DomainError::DriveInvalidResponse)
}
pub fn ids(data: &Value) -> Result<Vec<String>, DomainError> {
    data.pointer("/data/legacySearchPPV/result/contents")
        .and_then(Value::as_array)
        .ok_or(DomainError::DriveInvalidResponse)?
        .iter()
        .take(5)
        .map(content_id)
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
