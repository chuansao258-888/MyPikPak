#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
use mypikpak_core::library::ports::*;
use mypikpak_domain::error::DomainError;
use mypikpak_domain::library::{CoverSource, ScrapeSourceKind};
use mypikpak_scrape::{
    dmm::{Dmm, graphql},
    javdb,
    uncensored::{carib, d2pass, tokyohot},
};
use std::{
    collections::VecDeque,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
};
const DETAIL: &str = include_str!("fixtures/dmm_ppv_ssis00001.json");
const SEARCH: &str = include_str!("fixtures/dmm_search_start00100.json");

struct TestClock(AtomicU64);

impl ScrapeClock for TestClock {
    fn now_ms(&self) -> u64 {
        self.0.load(Ordering::SeqCst)
    }
}

fn javdb_at(now: u64) -> (javdb::JavDb, Arc<TestClock>, Arc<javdb::door::JavDbDoor>) {
    let clock = Arc::new(TestClock(AtomicU64::new(now)));
    let door = Arc::new(javdb::door::JavDbDoor::new(clock.clone()));
    (javdb::JavDb::new(door.clone()), clock, door)
}

fn javdb() -> javdb::JavDb {
    javdb_at(1_000_000).0
}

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
    // LC88-R1: the page marks two women; the man it also names is left out.
    assert_eq!(hit.metadata.actors.len(), 2);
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
            SEARCH.to_owned()
        } else {
            // Nothing under the asked id, nor under any alias of the known ids.
            let mut data = serde_json::json!({"ppvContent":null});
            for i in 0..15 {
                data[format!("a{i}")] = serde_json::Value::Null;
            }
            serde_json::json!({ "data": data }).to_string()
        }
        .into_bytes();
        Box::pin(async move {
            Ok(HttpResponse {
                status: 200,
                body,
                location: None,
            })
        })
    }
}
struct Responder {
    requests: Mutex<Vec<HttpRequest>>,
    responses: Mutex<VecDeque<(u16, Vec<u8>)>>,
}

#[tokio::test]
async fn lc22_javdb_access_failures_have_a_distinct_error() {
    for status in [302, 403] {
        let http = Responder::new(vec![
            (200, br#"<div class="movie-list"><a class="box" href="/v/fixture"><span class="video-title"><strong>HEYZO-0001</strong></span></a></div>"#.to_vec()),
            (status, Vec::new()),
        ]);
        let source = javdb();
        let error = source.lookup(&http, "HEYZO-0001").await.err().unwrap();
        assert_eq!(error, DomainError::ScrapeSourceUnavailable);
        assert_eq!(source.refusing_source(), Some(ScrapeSourceKind::JavDb));
    }
}

#[tokio::test]
async fn lc22_unlisted_fc2_code_stays_unmatched() {
    let http = Responder::new(vec![(
        200,
        br#"<div class="movie-list"><a class="box" href="/v/fixture"><span class="video-title"><strong>FC2-PPV-100002</strong></span></a></div>"#.to_vec(),
    )]);
    let matches = javdb().lookup(&http, "FC2-PPV-100001").await.unwrap();
    assert!(matches.is_empty());
    assert_eq!(http.urls().len(), 1);
}

#[tokio::test]
async fn aph_r6_javdb_closing_answers_close_door_once_and_reopen_after_one_hour() {
    // SCR-R4: a login form outside the hidden dialog of the ordinary frame.
    let beside_frame = |field: &str| {
        format!(r#"{JAVDB_FRAME}<form action="/login"><input type="{field}"></form>"#).into_bytes()
    };
    let closing: [(u16, Vec<u8>); 9] = [
        (302, Vec::new()),
        (403, Vec::new()),
        (429, Vec::new()),
        (
            200,
            b"<html><title>Just a moment...</title></html>".to_vec(),
        ),
        (
            200,
            br#"<html><form action="/login"><input type="password" name="password"></form></html>"#
                .to_vec(),
        ),
        (
            200,
            b"<html><script>window._cf_chl_opt={};</script></html>".to_vec(),
        ),
        (200, beside_frame("password")),
        (200, beside_frame("email")),
        (
            503,
            b"<html><title>Just a moment...</title></html>".to_vec(),
        ),
    ];
    for (status, body) in closing {
        let (source, clock, door) = javdb_at(1_000);
        let http = Responder::new(vec![(status, body), (200, Vec::new())]);
        let error = source.lookup(&http, "SSIS-001").await.err().unwrap();
        assert_eq!(
            error,
            DomainError::ScrapeSourceUnavailable,
            "status {status}"
        );
        assert_eq!(http.urls().len(), 1, "one request only for {status}");
        assert!(door.is_closed());
        // While closed the scrape asks nothing.
        let closed = source.lookup(&http, "SSIS-001").await.err().unwrap();
        assert_eq!(closed, DomainError::ScrapeSourceUnavailable);
        assert_eq!(http.urls().len(), 1);
        // Open again after one hour on the fake clock.
        clock
            .0
            .store(1_000 + javdb::door::JAVDB_DOOR_MS, Ordering::SeqCst);
        assert!(!door.is_closed());
    }
}

/// SCR-R1: the frame of an ordinary page as the site sent it on 2026-12-26.
const JAVDB_FRAME: &str = r#"<html><head><title>JavDB</title></head><body>
<div class="modal"><div class="modal-card auth-modal-card" role="dialog" aria-modal="true">
<form class="auth-view" method="post" action="/auth/signin"><input type="text" name="email"><input type="password" name="password"></form>
</div></div>
<script>a.src='/cdn-cgi/challenge-platform/scripts/jsd/main.js?ray=0';</script>"#;

#[tokio::test]
async fn scr_r1_an_ordinary_javdb_page_keeps_the_door_open() {
    let (source, _clock, door) = javdb_at(1_000);
    let search = include_str!("fixtures/javdb_search_ssis001.html");
    let detail = include_str!("fixtures/javdb_detail_ssis001.html");
    let http = Responder::new(vec![
        (200, format!("{JAVDB_FRAME}{search}").into_bytes()),
        (200, format!("{JAVDB_FRAME}{detail}").into_bytes()),
        (200, JAVDB_FRAME.as_bytes().to_vec()),
    ]);
    assert_eq!(source.lookup(&http, "SSIS-001").await.unwrap().len(), 1);
    assert!(source.lookup(&http, "SSIS-002").await.unwrap().is_empty());
    assert_eq!(http.urls().len(), 3);
    assert!(!door.is_closed());
}

#[test]
fn lc22_official_cover_paths_use_the_same_work() {
    let carib = carib::parse_html(
        r#"<h1 itemprop="name">Sample</h1><script>"/images/l_l.jpg"</script>"#,
        "010101-001",
    )
    .unwrap();
    assert_eq!(
        carib.metadata.fanart,
        "https://www.caribbeancom.com/moviepages/010101-001/images/l_l.jpg"
    );
    let tokyo = tokyohot::detail(
        r#"<h2>Sample</h2>
        <a href="https://my.cdn.tokyo-hot.com/media/n1000/vcap/sample/640x480_small.jpg"></a>
        <a href="https://my.cdn.tokyo-hot.com/media/n1001/jacket/n1001.jpg"></a>
        <a href="https://my.cdn.tokyo-hot.com/media/n1000/jacket/n1000.jpg"></a>"#,
        "N1000",
        "n1000",
    )
    .unwrap();
    assert_eq!(
        tokyo.metadata.fanart,
        "https://my.cdn.tokyo-hot.com/media/n1000/jacket/n1000.jpg"
    );
}
impl Responder {
    fn new(responses: Vec<(u16, Vec<u8>)>) -> Self {
        Self {
            requests: Mutex::new(Vec::new()),
            responses: Mutex::new(responses.into()),
        }
    }
    fn urls(&self) -> Vec<String> {
        self.requests
            .lock()
            .unwrap()
            .iter()
            .map(|r| r.url.clone())
            .collect()
    }
}
impl ScrapeHttp for Responder {
    fn send(&self, r: HttpRequest) -> LibraryFuture<'_, HttpResponse> {
        self.requests.lock().unwrap().push(r);
        let (status, body) = self
            .responses
            .lock()
            .unwrap()
            .pop_front()
            .unwrap_or((404, Vec::new()));
        Box::pin(async move {
            Ok(HttpResponse {
                status,
                body,
                location: None,
            })
        })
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
    assert_eq!(calls.len(), 3);
    assert!(
        calls
            .iter()
            .all(|r| r.url == "https://api.video.dmm.co.jp/graphql")
    );
    let known = calls[2].json.as_ref().unwrap()["variables"]
        .as_object()
        .unwrap();
    assert!(!known.is_empty());
    assert!(
        known
            .values()
            .all(|id| id.as_str().unwrap().ends_with("start00100"))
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
    assert_eq!(hit.metadata.tags, ["Tag One"]);
    assert_eq!(hit.metadata.series, "Theme One");
    assert_eq!(hit.metadata.label, "Tokyo-Hot");
    assert_eq!(hit.source, ScrapeSourceKind::TokyoHot);
    assert_eq!(hit.cover, CoverSource::OfficialSite);
    assert_eq!(
        hit.metadata.fanart,
        "https://my.cdn.tokyo-hot.com/media/n1500/vcap/20200923104836/640x480_default.jpg"
    );
}

#[tokio::test]
async fn carib_lookup_builds_hyphen_url() {
    let http = Responder::new(vec![(
        200,
        include_bytes!("fixtures/carib_moviepage.euc-jp.html").to_vec(),
    )]);
    let hits = carib::Carib.lookup(&http, "010121_001").await.unwrap();
    assert_eq!(
        http.urls(),
        ["https://www.caribbeancom.com/moviepages/010121-001/index.html"]
    );
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].metadata.code, "010121-001");
}

#[tokio::test]
async fn d2pass_lookup_maps_not_found() {
    let one = d2pass::OnePondo;
    let ten = d2pass::TenMusume;
    let paco = d2pass::Pacopacomama;
    for (source, host) in [
        (&one as &dyn ScrapeSource, "www.1pondo.tv"),
        (&ten as &dyn ScrapeSource, "www.10musume.com"),
        (&paco as &dyn ScrapeSource, "www.pacopacomama.com"),
    ] {
        let http = Responder::new(vec![(404, Vec::new())]);
        let err = source.lookup(&http, "010121_001").await.err().unwrap();
        assert_eq!(err, DomainError::NetworkFailed);
        assert_eq!(
            http.urls(),
            [format!(
                "https://{host}/dyn/phpauto/movie_details/movie_id/010121_001.json"
            )]
        );
    }
}

#[tokio::test]
async fn tokyohot_lookup_uses_search_and_detail() {
    let http = Responder::new(vec![
        (
            200,
            include_bytes!("fixtures/tokyohot_search.html").to_vec(),
        ),
        (
            200,
            include_bytes!("fixtures/tokyohot_detail.html").to_vec(),
        ),
    ]);
    let hits = tokyohot::TokyoHot.lookup(&http, "N1500").await.unwrap();
    assert_eq!(
        http.urls(),
        [
            "https://www.tokyo-hot.com/product/?q=n1500",
            "https://www.tokyo-hot.com/product/n1500/?lang=ja",
        ]
    );
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].metadata.code, "N1500");
}

#[test]
fn d2pass_rejects_mismatched_movie_id() {
    let mut value: serde_json::Value =
        serde_json::from_str(include_str!("fixtures/d2pass_movie_details.json")).unwrap();
    value["MovieID"] = serde_json::Value::String("010121_002".into());
    let body = serde_json::to_vec(&value).unwrap();
    let hit = d2pass::parse(&body, "010121_001", ScrapeSourceKind::OnePondo).unwrap();
    assert!(hit.is_none());
}

#[test]
fn tokyohot_search_red_hyphen() {
    let html = r#"<a href="/product/red-123/">RED-123</a>"#;
    assert_eq!(
        tokyohot::search(html, "RED-123").as_deref(),
        Some("red-123")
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

const TOKYO_OLD_SEARCH: &str = r#"<ul><li class="detail"><a href="/product/6160/" class="rm">
<img src="https://my.cdn.tokyo-hot.com/media/6160/list_image/a/220x124_default.jpg" alt="n1099" title="n1099">
</a></li></ul>"#;

const TOKYO_JA_PAGE: &str = r#"<h2>見本</h2>
<a href="https://my.cdn.tokyo-hot.com/media/6160/vcap/a/640x480_default.jpg"></a>
<a href="https://my.cdn.tokyo-hot.com/media/6160/jacket/6160.jpg"></a>
<a href="https://my.cdn.tokyo-hot.com/media/6160/jacket/n1099.jpg"></a>
<dl class="info">
<dt>出演者</dt><dd><a href="/cast/1/">出演者甲</a> <a href="/cast/2/">出演者乙</a></dd>
<dt>プレイ内容</dt><dd><a href="/p/1">中出し</a> <a href="/p/2">フェチ</a></dd>
<dt>タグ</dt><dd><a href="/p/3">詳細タグ</a></dd>
<dt>シリーズ</dt><dd><a href="/p/4">AIデジタルリマスター1080p</a> <a href="/p/5">Tokyo Hot Exclusive</a> <a href="/p/6">見本シリーズ</a></dd>
<dt>レーベル</dt><dd><a href="/p/7">東熱</a></dd>
<dt>配信開始日</dt><dd>2015/03/04</dd>
<dt>収録時間</dt><dd>01:02:30</dd>
<dt>作品番号</dt><dd>n1099</dd>
</dl>"#;

#[tokio::test]
async fn lib_b77_a_old_work_is_found_under_its_inner_id() {
    let http = Responder::new(vec![
        (200, TOKYO_OLD_SEARCH.as_bytes().to_vec()),
        (200, TOKYO_JA_PAGE.as_bytes().to_vec()),
    ]);
    let hits = tokyohot::TokyoHot.lookup(&http, "N1099").await.unwrap();
    assert_eq!(
        http.urls(),
        [
            "https://www.tokyo-hot.com/product/?q=n1099",
            "https://www.tokyo-hot.com/product/6160/?lang=ja",
        ]
    );
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].candidate_id, "6160");
    assert_eq!(hits[0].metadata.code, "N1099");
}

#[test]
fn lib_b77_a_a_picture_of_another_number_is_not_taken() {
    for other in ["n10991", "n109"] {
        let html = TOKYO_OLD_SEARCH.replace("\"n1099\"", &format!("\"{other}\""));
        assert_eq!(tokyohot::search(&html, "N1099"), None, "{other}");
    }
}

#[tokio::test]
async fn lib_b77_a_a_page_of_another_number_is_no_hit() {
    let page = TOKYO_JA_PAGE.replace("<dd>n1099</dd>", "<dd>n10991</dd>");
    let http = Responder::new(vec![
        (200, TOKYO_OLD_SEARCH.as_bytes().to_vec()),
        (200, page.into_bytes()),
    ]);
    let hits = tokyohot::TokyoHot.lookup(&http, "N1099").await.unwrap();
    assert!(hits.is_empty());
}

#[test]
fn lib_b77_a_the_address_of_the_number_comes_before_a_picture_of_it() {
    let html = format!(r#"{TOKYO_OLD_SEARCH}<a href="/product/n1099/">x</a>"#);
    assert_eq!(tokyohot::search(&html, "N1099").as_deref(), Some("n1099"));
}

#[tokio::test]
async fn lib_b77_a_new_work_is_found_by_its_address() {
    // Neither a picture on the search page nor a number on the product page.
    let http = Responder::new(vec![
        (200, br#"<a href="/product/n1500/">x</a>"#.to_vec()),
        (200, "<h2>見本</h2>".as_bytes().to_vec()),
    ]);
    let hits = tokyohot::TokyoHot.lookup(&http, "N1500").await.unwrap();
    assert_eq!(hits.len(), 1);
}

#[test]
fn lib_b77_b_each_name_takes_the_value_that_follows_it() {
    let page = TOKYO_JA_PAGE.replace("<dt>出演者</dt>", "<dt>見出し</dt><dt>出演者</dt>");
    let hit = tokyohot::detail(&page, "N1099", "6160").unwrap();
    assert_eq!(hit.metadata.actors, ["出演者甲", "出演者乙"]);
    assert_eq!(hit.metadata.label, "東熱");
}

#[test]
fn lib_b77_b_the_japanese_page_is_read() {
    let hit = tokyohot::detail(TOKYO_JA_PAGE, "N1099", "6160").unwrap();
    assert_eq!(hit.metadata.title, "見本");
    assert_eq!(hit.metadata.actors, ["出演者甲", "出演者乙"]);
    assert_eq!(hit.metadata.release_date, "2015-03-04");
    assert_eq!(hit.metadata.runtime_min, Some(62));
    assert_eq!(hit.metadata.label, "東熱");
}

#[test]
fn lib_b77_c_the_jacket_named_by_the_number_wins() {
    let hit = tokyohot::detail(TOKYO_JA_PAGE, "N1099", "6160").unwrap();
    assert_eq!(
        hit.metadata.fanart,
        "https://my.cdn.tokyo-hot.com/media/6160/jacket/n1099.jpg"
    );
}

#[test]
fn lib_b77_d_play_gives_tags_and_theme_gives_the_series() {
    let hit = tokyohot::detail(TOKYO_JA_PAGE, "N1099", "6160").unwrap();
    assert_eq!(hit.metadata.tags, ["中出し", "フェチ"]);
    assert_eq!(hit.metadata.series, "見本シリーズ");
    let page = TOKYO_JA_PAGE.replace("Tokyo Hot Exclusive", "撮りおろし徹底陵辱ビデオ");
    let hit = tokyohot::detail(&page, "N1099", "6160").unwrap();
    assert_eq!(hit.metadata.series, "見本シリーズ");
    for remaster in [
        "AIデジタルリマスター2160p",
        "AI-enhanced digital remaster to 2160p",
        "AI Digitally Remastered 720p",
    ] {
        let page = format!(
            r#"<h2>x</h2><dl class="info"><dt>Theme</dt><dd><a href="/p">{remaster}</a></dd></dl>"#
        );
        let hit = tokyohot::detail(&page, "N1099", "6160").unwrap();
        assert_eq!(hit.metadata.series, "", "{remaster}");
        assert!(hit.metadata.tags.is_empty(), "{remaster}");
    }
}
