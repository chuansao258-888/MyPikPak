//! APH-R4: actor anchors of the first exact JavDB work page.

use crate::dom::{selector, text};
use crate::javdb::{self, door::JavDbDoor};
use mypikpak_core::library::fold_facet_query;
use mypikpak_core::library::ports::{PhotoActor, ScrapeHttp};
use mypikpak_domain::error::DomainError;
use std::collections::HashSet;

pub(super) fn avatar_url(id: &str) -> Option<String> {
    if !(3..=8).contains(&id.len()) || !id.bytes().all(|byte| byte.is_ascii_alphanumeric()) {
        return None;
    }
    let prefix = id.get(..2)?.to_ascii_lowercase();
    Some(format!(
        "https://c0.jdbstatic.com/avatars/{prefix}/{id}.jpg"
    ))
}

/// Read performer anchors, preferring explicitly marked women when present.
// reuse-ignore: JavDB actor-anchor HTML parser (APH-R4); unrelated to the ED2K link parser's parse
pub fn parse(html: &str) -> Vec<PhotoActor> {
    let Ok(anchor) = selector("a[href^=\"/actors/\"]") else {
        return Vec::new();
    };
    let doc = scraper::Html::parse_document(html);
    let marked = doc
        .select(&anchor)
        .any(|link| link.value().classes().any(|class| class == "actor-female"));
    let mut seen = HashSet::new();
    let mut actors = Vec::new();
    for link in doc.select(&anchor) {
        if marked && !link.value().classes().any(|class| class == "actor-female") {
            continue;
        }
        let Some(href) = link.attr("href") else {
            continue;
        };
        let Some(id) = href.strip_prefix("/actors/") else {
            continue;
        };
        if id.contains('/') {
            continue;
        }
        let Some(photo) = avatar_url(id) else {
            continue;
        };
        let name = text(link);
        if name.is_empty() {
            continue;
        }
        let folded = fold_facet_query(&name);
        if !seen.insert(folded) {
            continue;
        }
        actors.push(PhotoActor { name, photo });
    }
    actors
}

/// Two requests per code: search, then the first exact match's detail page.
pub async fn work_actors(
    http: &dyn ScrapeHttp,
    door: &JavDbDoor,
    code: &str,
) -> Result<Vec<PhotoActor>, DomainError> {
    javdb::validate_code(code)?;
    let search_html = javdb::get_once(door, http, &format!("/search?q={code}&f=all")).await?;
    let Some(id) = super::search::parse(&search_html, code).into_iter().next() else {
        return Ok(Vec::new());
    };
    let detail_html = javdb::get_once(door, http, &format!("/v/{id}")).await?;
    Ok(parse(&detail_html))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lc88_r1_actors_page_prefers_marked_women() {
        let html = include_str!("../../tests/fixtures/javdb_detail_ssis001.html");
        let actors = parse(html);
        let names: Vec<&str> = actors.iter().map(|actor| actor.name.as_str()).collect();
        assert_eq!(names, ["葵つかさ", "乙白さやか"]);
        assert_eq!(
            actors[0].photo,
            "https://c0.jdbstatic.com/avatars/a5/A5yq.jpg"
        );
    }

    #[test]
    fn aph_r4_duplicate_names_keep_the_first_anchor() {
        let html = r#"<a class="actor-female" href="/actors/A5yq">葵つかさ</a>
            <a class="actor-female" href="/actors/AGR0">葵つかさ</a>
            <a href="/actors/8VNb9">平田司</a>"#;
        let actors = parse(html);
        assert_eq!(actors.len(), 1);
        assert_eq!(
            actors[0].photo,
            "https://c0.jdbstatic.com/avatars/a5/A5yq.jpg"
        );
    }
    #[test]
    fn lc88_r1_unmarked_page_keeps_all_performers() {
        let html = r#"<a href="/actors/A5yq">One</a><a href="/actors/8VNb9">Two</a>"#;
        assert_eq!(parse(html).len(), 2);
    }
}
