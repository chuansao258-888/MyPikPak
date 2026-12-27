use crate::dom::{first_text, selector, text};
use mypikpak_core::library::ports::Site;
use mypikpak_domain::{error::DomainError, library::*};
pub fn parse(html: &str, code: &str, id: &str) -> Result<ScrapeCandidate, DomainError> {
    let doc = scraper::Html::parse_document(html);
    if !first_text(&doc, "h2.title strong")?.eq_ignore_ascii_case(code) {
        return Err(DomainError::DriveInvalidResponse);
    }
    let mut m = NfoMetadata {
        code: code.into(),
        title: first_text(&doc, ".current-title")?,
        original_title: first_text(&doc, ".origin-title")?,
        javdb_id: id.into(),
        website: crate::javdb::work_url(id),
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
            "演員" => {
                let actors: Vec<_> = v.select(&link_selector).collect();
                let marked = actors
                    .iter()
                    .any(|a| a.value().classes().any(|c| c == "actor-female"));
                for actor in actors
                    .into_iter()
                    .filter(|a| !marked || a.value().classes().any(|c| c == "actor-female"))
                {
                    let name = text(actor);
                    if marked
                        && let Some(id) = actor
                            .attr("href")
                            .and_then(|href| href.strip_prefix("/actors/"))
                        && let Some(url) = super::actors::avatar_url(id)
                    {
                        m.actor_thumbs.insert(name.clone(), url);
                    }
                    m.actors.push(name);
                }
            }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lc88_r1_detail_prefers_women_and_falls_back_without_marks() {
        let html = include_str!("../../tests/fixtures/javdb_detail_ssis001.html");
        let candidate = parse(html, "SSIS-001", "ZY5eq").unwrap();
        assert_eq!(candidate.metadata.actors, ["葵つかさ", "乙白さやか"]);
        let unmarked = html.replace("class=\"actor-female\"", "");
        let candidate = parse(&unmarked, "SSIS-001", "ZY5eq").unwrap();
        assert_eq!(
            candidate.metadata.actors,
            ["葵つかさ", "乙白さやか", "平田司"]
        );
    }
    #[test]
    fn lc88_r5_javdb_women_have_photos() {
        let html = include_str!("../../tests/fixtures/javdb_detail_ssis001.html");
        let hit = parse(html, "SSIS-001", "ZY5eq").unwrap();
        assert_eq!(hit.metadata.actor_thumbs.len(), 2);
        assert_eq!(
            hit.metadata.actor_thumbs["葵つかさ"],
            "https://c0.jdbstatic.com/avatars/a5/A5yq.jpg"
        );
        assert!(!hit.metadata.actor_thumbs.contains_key("平田司"));
        let unmarked = html.replace("class=\"actor-female\"", "");
        assert!(
            parse(&unmarked, "SSIS-001", "ZY5eq")
                .unwrap()
                .metadata
                .actor_thumbs
                .is_empty()
        );
    }
}
