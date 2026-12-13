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
