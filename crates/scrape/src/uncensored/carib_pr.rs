//! Caribbeancom Premium official movie page (EUC-JP).
use super::shared::{clock_minutes, decode_euc_jp, names, one_work, own_site, spec_rows};
use crate::dom::{first_text, selector, text};
use mypikpak_core::library::ports::*;
use mypikpak_core::library::{CodeKind, D2PassVariant, extract_code};
use mypikpak_domain::{error::DomainError, library::*};
use scraper::Html;

pub const HOST: &str = "www.caribbeancompr.com";

own_site!(CaribPr);

pub fn parse(body: &[u8], code: &str) -> Result<ScrapeCandidate, DomainError> {
    let html = decode_euc_jp(body);
    parse_html(&html, code)
}

// reuse-ignore: the page of a work of this site; NfoMetadata is what it fills.
pub fn parse_html(html: &str, code: &str) -> Result<ScrapeCandidate, DomainError> {
    let id = normalize_id(code).ok_or(DomainError::InvalidInput)?;
    let doc = Html::parse_document(html);
    let title = first_text(&doc, ".movie-info h1")?;
    if title.is_empty() {
        return Err(DomainError::DriveInvalidResponse);
    }
    let item_selector = selector("a.spec-item")?;
    let link_selector = selector("a")?;
    let mut actors = vec![];
    let mut tags = vec![];
    let mut studio = String::new();
    let mut series = String::new();
    let mut runtime_min = None;
    for (key, content) in spec_rows(&doc)? {
        match key.as_str() {
            "出演" => actors.extend(names(content, &item_selector)),
            "再生時間" => {
                runtime_min = content.and_then(|content| clock_minutes(&text(content)));
            }
            "スタジオ" => {
                studio = content
                    .and_then(|content| {
                        (content.value().name() == "a")
                            .then_some(content)
                            .or_else(|| content.select(&link_selector).next())
                    })
                    .map(text)
                    .unwrap_or_default();
            }
            "シリーズ" => series = content.map(text).unwrap_or_default(),
            "タグ" => tags.extend(names(content, &item_selector)),
            _ => {}
        }
    }
    let fanart = format!("https://{HOST}/moviepages/{id}/images/l_l.jpg");
    Ok(ScrapeCandidate {
        candidate_id: id.clone(),
        metadata: NfoMetadata {
            code: id.clone(),
            title,
            plot: plot_after_title(&doc)?,
            release_date: date_from_id(&id),
            runtime_min,
            studio,
            series,
            actors,
            tags,
            fanart,
            ..Default::default()
        },
        source: ScrapeSourceKind::CaribPr,
        cover: CoverSource::OfficialSite,
        diff: Default::default(),
    })
}

fn plot_after_title(doc: &Html) -> Result<String, DomainError> {
    let info_selector = selector(".movie-info")?;
    let heading_selector = selector("h1")?;
    for info in doc.select(&info_selector) {
        let Some(heading) = info.select(&heading_selector).next() else {
            continue;
        };
        let mut after_heading = false;
        for element in info.descendent_elements() {
            if element.id() == heading.id() {
                after_heading = true;
                continue;
            }
            if after_heading && element.value().name() == "p" {
                return Ok(text(element));
            }
        }
    }
    Ok(String::new())
}

fn date_from_id(id: &str) -> String {
    format!("20{}-{}-{}", &id[4..6], &id[..2], &id[2..4])
}

fn normalize_id(code: &str) -> Option<String> {
    let extracted = extract_code(code.trim(), &[])?;
    matches!(
        extracted.kind,
        CodeKind::D2Pass(D2PassVariant::CaribPr | D2PassVariant::Ambiguous)
    )
    .then_some(extracted.value)
}

async fn lookup(http: &dyn ScrapeHttp, code: &str) -> Result<Vec<ScrapeCandidate>, DomainError> {
    one_work(http, Site::CaribPr, HOST, normalize_id(code), parse).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sbr_r15_carib_pr_reads_every_field() {
        let html = r##"
            <div class="movie-info">
                <h1>見本作品</h1>
                <div class="lead"></div>
                <p>見本のあらすじ</p>
                <p>Second paragraph</p>
            </div>
            <ul>
                <li class="movie-spec">
                    <span class="spec-title">出演</span>
                    <span class="spec-content">
                        <a class="spec-item" href="#">見本 出演者甲</a>
                        <a class="spec-item" href="#">見本 出演者乙</a>
                    </span>
                </li>
                <li class="movie-spec">
                    <span class="spec-title">再生時間</span>
                    <span class="spec-content">00:55:03</span>
                </li>
                <li class="movie-spec">
                    <span class="spec-title">スタジオ</span>
                    <span class="spec-content"><a href="#">見本スタジオ</a></span>
                </li>
                <li class="movie-spec">
                    <span class="spec-title">シリーズ</span>
                    <span class="spec-content">見本シリーズ</span>
                </li>
                <li class="movie-spec">
                    <span class="spec-title">タグ</span>
                    <span class="spec-content">
                        <a class="spec-item" href="#">見本タグ一</a>
                        <a class="spec-item" href="#">見本タグ二</a>
                    </span>
                </li>
            </ul>
        "##;
        let (body, _, _) = encoding_rs::EUC_JP.encode(html);
        let hit = parse(body.as_ref(), "010121_001").unwrap();
        assert_eq!(hit.metadata.code, "010121_001");
        assert_eq!(hit.metadata.title, "見本作品");
        assert_eq!(hit.metadata.plot, "見本のあらすじ");
        assert_eq!(hit.metadata.release_date, "2021-01-01");
        assert_eq!(hit.metadata.runtime_min, Some(55));
        assert_eq!(hit.metadata.studio, "見本スタジオ");
        assert_eq!(hit.metadata.series, "見本シリーズ");
        assert_eq!(hit.metadata.actors, ["見本 出演者甲", "見本 出演者乙"]);
        assert_eq!(hit.metadata.tags, ["見本タグ一", "見本タグ二"]);
        assert_eq!(
            hit.metadata.fanart,
            "https://www.caribbeancompr.com/moviepages/010121_001/images/l_l.jpg"
        );
        assert_eq!(hit.source, ScrapeSourceKind::CaribPr);
        assert_eq!(hit.cover, CoverSource::OfficialSite);
    }
}
