use mypikpak_core::library::ports::*;
use mypikpak_domain::library::{CoverSource, ScrapeSourceKind};
use mypikpak_scrape::{
    dmm::{Dmm, graphql},
    javdb,
    uncensored::{carib, d2pass, tokyohot},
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
fn d2pass_parses_fixture() {
    let hit = d2pass::parse(
        include_bytes!("fixtures/d2pass_movie_details.json"),
        "010121_001",
        ScrapeSourceKind::OnePondo,
    )
    .unwrap()
    .unwrap();
    assert_eq!(hit.metadata.title, "示例标题 A");
    assert_eq!(hit.metadata.original_title, "Sample Title A");
    assert_eq!(hit.metadata.release_date, "2021-01-01");
    assert_eq!(hit.metadata.runtime_min, Some(60));
    assert_eq!(hit.metadata.actors, ["演员 甲"]);
    assert_eq!(hit.metadata.tags, ["标签一", "标签二", "1080p"]);
    assert_eq!(hit.source, ScrapeSourceKind::OnePondo);
    assert_eq!(hit.cover, CoverSource::OfficialSite);
    assert!(
        hit.metadata
            .fanart
            .starts_with("https://www.1pondo.tv/moviepages/010121_001/images/")
    );
}

#[test]
fn carib_parses_euc_jp_fixture() {
    let hit = carib::parse(
        include_bytes!("fixtures/carib_moviepage.euc-jp.html"),
        "010121-001",
    )
    .unwrap();
    assert_eq!(hit.metadata.title, "示例タイトル Vol.32");
    assert_eq!(hit.metadata.release_date, "2021-01-01");
    assert_eq!(hit.metadata.runtime_min, Some(61));
    assert_eq!(hit.metadata.actors, ["出演者 甲"]);
    assert_eq!(hit.metadata.tags, ["タグ一", "タグ二"]);
    assert_eq!(hit.source, ScrapeSourceKind::Carib);
    assert_eq!(hit.cover, CoverSource::OfficialSite);
    assert_eq!(
        hit.metadata.fanart,
        "https://www.caribbeancom.com/moviepages/010121-001/images/l_l.jpg"
    );
}

#[test]
fn tokyohot_search_and_detail_fixture() {
    assert_eq!(
        tokyohot::search(include_str!("fixtures/tokyohot_search.html"), "N1500").as_deref(),
        Some("n1500")
    );
    let hit = tokyohot::detail(
        include_str!("fixtures/tokyohot_detail.html"),
        "N1500",
        "n1500",
    )
    .unwrap();
    assert_eq!(hit.metadata.title, "Sample Title B");
    assert_eq!(hit.metadata.release_date, "2020-10-06");
    assert_eq!(hit.metadata.runtime_min, Some(34));
    assert_eq!(hit.metadata.actors, ["Performer A", "Performer B"]);
    assert_eq!(hit.metadata.tags, ["Tag One", "Theme One"]);
    assert_eq!(hit.metadata.label, "Tokyo-Hot");
    assert_eq!(hit.source, ScrapeSourceKind::TokyoHot);
    assert_eq!(hit.cover, CoverSource::OfficialSite);
    assert_eq!(
        hit.metadata.fanart,
        "https://my.cdn.tokyo-hot.com/media/n1500/vcap/20200923104836/640x480_default.jpg"
    );
}

#[test]
fn tokyohot_cover_is_detail_vcap() {
    // CR-2: the detail page's 640x480 vcap is the cover, not the 220x124 list
    // thumbnail the size gate would reject.
    let hit = tokyohot::detail(
        include_str!("fixtures/tokyohot_detail.html"),
        "N1500",
        "n1500",
    )
    .unwrap();
    assert!(hit.metadata.fanart.contains("/vcap/"));
    assert!(hit.metadata.fanart.ends_with("/640x480_default.jpg"));
    assert!(!hit.metadata.fanart.contains("/list_image/"));
    assert_eq!(hit.cover, CoverSource::OfficialSite);
}
