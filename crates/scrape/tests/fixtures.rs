use mypikpak_core::library::ports::*;
use mypikpak_domain::library::CoverSource;
use mypikpak_scrape::{
    dmm::{Dmm, graphql},
    javdb,
};
use std::sync::Mutex;
const DETAIL: &str = include_str!("fixtures/dmm_ppv_ssis00001.json");
const SEARCH: &str = include_str!("fixtures/dmm_search_start00100.json");

#[test]
fn dmm_search_fixture() {
    assert_eq!(
        graphql::ids(&serde_json::from_str(SEARCH).unwrap()).unwrap(),
        ["1start00100"]
    );
}
#[test]
fn lib_b19_dmm_graphql_uses_official_hd_cover() {
    let hit = graphql::parse(&serde_json::from_str(DETAIL).unwrap(), "SSIS-001")
        .unwrap()
        .unwrap();
    assert_eq!(hit.cover, CoverSource::DmmOfficialHd);
    assert_eq!(hit.metadata.runtime_min, Some(147));
    assert_eq!(hit.metadata.actor_thumbs.len(), 2);
    assert_eq!(hit.metadata.tags.len(), 8);
    assert!(hit.metadata.fanart.ends_with("/ssis00001pl.jpg"));
}
#[test]
fn javdb_search_fixture() {
    assert_eq!(
        javdb::search::parse(
            include_str!("fixtures/javdb_search_ssis001.html"),
            "SSIS-001"
        ),
        ["ZY5eq"]
    );
}
#[test]
fn javdb_detail_fixture() {
    let hit = javdb::detail::parse(
        include_str!("fixtures/javdb_detail_ssis001.html"),
        "SSIS-001",
        "ZY5eq",
    )
    .unwrap();
    assert_eq!(hit.metadata.runtime_min, Some(150));
    assert_eq!(hit.metadata.rating, Some(4.43));
    assert_eq!(hit.metadata.actors.len(), 3);
    assert_eq!(hit.metadata.tags.len(), 6);
    assert!(hit.metadata.fanart.is_empty());
    assert_eq!(hit.cover, CoverSource::NoOfficialCover);
}
#[derive(Default)]
struct Capture(Mutex<Vec<HttpRequest>>);
impl ScrapeHttp for Capture {
    fn send(&self, r: HttpRequest) -> LibraryFuture<'_, HttpResponse> {
        let mut calls = self.0.lock().unwrap();
        calls.push(r);
        let body = if calls.len() == 1 {
            SEARCH
        } else {
            r#"{"data":{"ppvContent":null}}"#
        }
        .as_bytes()
        .to_vec();
        Box::pin(async move { Ok(HttpResponse { status: 200, body }) })
    }
}
#[tokio::test]
async fn lib_b13_outbound_contains_only_code() {
    let http = Capture::default();
    assert!(
        Dmm.lookup(&http, "folder/path/START-100.mp4")
            .await
            .is_err()
    );
    Dmm.lookup(&http, "START-100").await.unwrap();
    let calls = http.0.lock().unwrap();
    assert_eq!(calls.len(), 2);
    assert!(
        calls
            .iter()
            .all(|r| r.url == "https://api.video.dmm.co.jp/graphql")
    );
    assert_eq!(
        calls[0].json.as_ref().unwrap()["variables"],
        serde_json::json!({"queryWord":"start00100"})
    );
    assert_eq!(
        calls[1].json.as_ref().unwrap()["variables"],
        serde_json::json!({"id":"1start00100"})
    );
}

#[test]
fn xunlei_strict_match_fixture() {
    use mypikpak_core::library::subtitle::pick::{Candidate, best};
    use mypikpak_scrape::subtitle::xunlei;

    let items = xunlei::parse(include_str!("fixtures/xunlei_subtitle_search.json"));
    let candidates: Vec<Candidate> = items
        .iter()
        .map(|item| Candidate {
            name: &item.name,
            duration_ms: item.duration,
            lang: &item.lang,
            score: item.score,
        })
        .collect();
    // SSIS-001 at 2 h: 简体 beats 繁体, and SSIS-0011 is not a match.
    let index = best(&candidates, "SSIS-001", Some(7_200_000)).expect("strict match");
    let item = &items[index];
    assert_eq!(item.name, "SSIS-001.chs.srt");
    assert_eq!(item.lang, "zh-Hans");
    // Extension comes from the download URL, which ends `.srt`.
    assert_eq!(item.ext, "srt");

    let only_longer: Vec<Candidate> = items
        .iter()
        .filter(|item| item.name == "SSIS-0011.srt")
        .map(|item| Candidate {
            name: &item.name,
            duration_ms: item.duration,
            lang: &item.lang,
            score: item.score,
        })
        .collect();
    assert_eq!(only_longer.len(), 1);
    assert_eq!(best(&only_longer, "SSIS-001", Some(7_200_000)), None);
}

#[test]
fn subtitlecat_search_and_detail_fixture() {
    use mypikpak_core::library::subtitle::pick::slug_matches;
    use mypikpak_scrape::subtitle::subtitlecat;

    let hits = subtitlecat::parse_search(include_str!("fixtures/subtitlecat_search.html"));
    assert_eq!(hits.len(), 4);
    let matching: Vec<&str> = hits
        .iter()
        .filter(|hit| slug_matches(&hit.slug, "SSIS-001"))
        .map(|hit| hit.slug.as_str())
        .collect();
    assert_eq!(matching, ["ssis-001-zhTW", "SSIS-001 T", "SSIS-001"]);
    assert!(!matching.contains(&"SSIS-0011"));

    let links = subtitlecat::parse_detail(include_str!("fixtures/subtitlecat_detail.html"));
    assert!(
        links
            .zh_cn
            .as_deref()
            .is_some_and(|url| url.ends_with("-zh-CN.srt"))
    );
    assert!(
        links
            .zh_tw
            .as_deref()
            .is_some_and(|url| url.ends_with("-zh-TW.srt"))
    );
}
