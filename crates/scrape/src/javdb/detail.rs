use super::{selector, text};
use mypikpak_core::library::ports::Site;
use mypikpak_domain::{error::DomainError, library::*};
pub fn parse(html: &str, code: &str, id: &str) -> Result<ScrapeCandidate, DomainError> {
    let doc = scraper::Html::parse_document(html);
    let first = |css: &str| -> Result<String, DomainError> {
        Ok(doc
            .select(&selector(css)?)
            .next()
            .map(text)
            .unwrap_or_default())
    };
    if !first("h2.title strong")?.eq_ignore_ascii_case(code) {
        return Err(DomainError::DriveInvalidResponse);
    }
    let mut m = NfoMetadata {
        code: code.into(),
        title: first(".current-title")?,
        original_title: first(".origin-title")?,
        javdb_id: id.into(),
        website: format!("https://javdb.com/v/{id}"),
        ..Default::default()
    };
    // Reference only. Never use this URL for the output artwork.
    m.landscape = doc
        .select(&selector("img.video-cover")?)
        .next()
        .and_then(|e| e.attr("src"))
        .filter(|s| crate::http::allowed(Site::JavDb, s))
        .unwrap_or_default()
        .into();
    let panel_selector = selector(".panel-block")?;
    let value_selector = selector(".value")?;
    let key_selector = selector("strong")?;
    let link_selector = selector("a")?;
    for row in doc.select(&panel_selector) {
        let Some(v) = row.select(&value_selector).next() else {
            continue;
        };
        let Some(key) = row.select(&key_selector).next() else {
            continue;
        };
        let links = || v.select(&link_selector).map(text).collect::<Vec<_>>();
        let value = text(v);
        match text(key).trim_end_matches([':', '：']) {
            "日期" => m.release_date = value,
            "時長" => {
                m.runtime_min = value.split_whitespace().next().and_then(|s| s.parse().ok())
            }
            "導演" => m.directors = links(),
            "片商" => m.studio = value,
            "發行" | "發行商" => m.label = value,
            "系列" => m.series = value,
            "評分" => m.rating = value.split('分').next().and_then(|s| s.trim().parse().ok()),
            "類別" => m.tags = links(),
            "演員" => m.actors = links(),
            _ => {}
        }
    }
    Ok(ScrapeCandidate {
        candidate_id: id.into(),
        metadata: m,
        source: ScrapeSourceKind::JavDb,
        cover: CoverSource::NoOfficialCover,
        diff: Default::default(),
    })
}
