//! 1pondo / 10musume / Pacopacomama share one JSON detail shape (SCRX-U2, R9).
use mypikpak_core::library::ports::*;
use mypikpak_domain::{error::DomainError, library::*};
use serde_json::Value;

pub const ONE_PONDO_HOST: &str = "www.1pondo.tv";
pub const TEN_MUSUME_HOST: &str = "www.10musume.com";
pub const PACOPACOMAMA_HOST: &str = "www.pacopacomama.com";

pub struct OnePondo;
pub struct TenMusume;
pub struct Pacopacomama;

async fn get(
    http: &dyn ScrapeHttp,
    site: Site,
    host: &str,
    code: &str,
) -> Result<Vec<u8>, DomainError> {
    let url = format!("https://{host}/dyn/phpauto/movie_details/movie_id/{code}.json");
    let response = http
        .send(HttpRequest {
            site,
            url,
            json: None,
            no_redirect: true,
        })
        .await?;
    if response.status != 200 {
        return Err(DomainError::NetworkFailed);
    }
    Ok(response.body)
}

fn strings(value: &Value, key: &str) -> Vec<String> {
    value[key]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect()
}

fn normalize_id(id: &str) -> String {
    id.trim().to_ascii_lowercase().replace('-', "_")
}

/// Parse the shared `movie_details` JSON into a candidate (R8: the factory's
/// own `ThumbUltra` is the cover, validated later by `OfficialSiteCover`).
pub fn parse(
    body: &[u8],
    code: &str,
    source: ScrapeSourceKind,
) -> Result<Option<ScrapeCandidate>, DomainError> {
    let v: Value = serde_json::from_slice(body).map_err(|_| DomainError::DriveInvalidResponse)?;
    let movie_id = v["MovieID"]
        .as_str()
        .filter(|s| !s.is_empty())
        .ok_or(DomainError::DriveInvalidResponse)?;
    if normalize_id(movie_id) != normalize_id(code) {
        return Ok(None);
    }
    let fanart = v["ThumbUltra"].as_str().unwrap_or_default().to_owned();
    let runtime_min = v["Duration"].as_u64().map(|seconds| (seconds / 60) as u32);
    let metadata = NfoMetadata {
        code: code.into(),
        title: v["Title"].as_str().unwrap_or_default().to_owned(),
        original_title: v["TitleEn"].as_str().unwrap_or_default().to_owned(),
        release_date: v["Release"]
            .as_str()
            .unwrap_or_default()
            .chars()
            .take(10)
            .collect(),
        runtime_min,
        plot: v["Desc"].as_str().unwrap_or_default().to_owned(),
        series: v["Series"].as_str().unwrap_or_default().to_owned(),
        actors: strings(&v, "ActressesJa"),
        tags: strings(&v, "UCNAME"),
        fanart: fanart.clone(),
        ..Default::default()
    };
    let cover = if fanart.is_empty() {
        CoverSource::NoOfficialCover
    } else {
        CoverSource::OfficialSite
    };
    Ok(Some(ScrapeCandidate {
        candidate_id: movie_id.into(),
        metadata,
        source,
        cover,
        diff: Default::default(),
    }))
}

async fn lookup(
    http: &dyn ScrapeHttp,
    site: Site,
    host: &str,
    source: ScrapeSourceKind,
    code: &str,
) -> Result<Vec<ScrapeCandidate>, DomainError> {
    let body = get(http, site, host, code).await?;
    Ok(parse(&body, code, source)?.into_iter().collect())
}

impl ScrapeSource for OnePondo {
    fn lookup<'a>(
        &'a self,
        http: &'a dyn ScrapeHttp,
        code: &'a str,
    ) -> LibraryFuture<'a, Vec<ScrapeCandidate>> {
        Box::pin(lookup(
            http,
            Site::OnePondo,
            ONE_PONDO_HOST,
            ScrapeSourceKind::OnePondo,
            code,
        ))
    }
}

impl ScrapeSource for TenMusume {
    fn lookup<'a>(
        &'a self,
        http: &'a dyn ScrapeHttp,
        code: &'a str,
    ) -> LibraryFuture<'a, Vec<ScrapeCandidate>> {
        Box::pin(lookup(
            http,
            Site::TenMusume,
            TEN_MUSUME_HOST,
            ScrapeSourceKind::TenMusume,
            code,
        ))
    }
}

impl ScrapeSource for Pacopacomama {
    fn lookup<'a>(
        &'a self,
        http: &'a dyn ScrapeHttp,
        code: &'a str,
    ) -> LibraryFuture<'a, Vec<ScrapeCandidate>> {
        Box::pin(lookup(
            http,
            Site::Pacopacomama,
            PACOPACOMAMA_HOST,
            ScrapeSourceKind::Pacopacomama,
            code,
        ))
    }
}
