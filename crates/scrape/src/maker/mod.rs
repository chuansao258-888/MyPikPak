//! SRC-M1: the sites of makers, for the data and the cover of the labels in the
//! table. A maker is asked once per address: no retry, no redirect, and the app
//! never confirms an age or human check.
mod knights_visual;
mod picture;
use crate::http::allowed;
use mypikpak_core::library::{cover::cid, ports::*};
use mypikpak_domain::{error::DomainError, library::ScrapeCandidate};
pub(crate) use picture::{is_picture, usable};

#[derive(Clone, Copy)]
enum Maker {
    KnightsVisual,
}

const MAKERS: [(&str, Maker); 1] = [("kv", Maker::KnightsVisual)];

fn maker(code: &str) -> Option<Maker> {
    let (label, _) = cid::parts(code)?;
    let (_, maker) = MAKERS.iter().find(|(known, _)| *known == label)?;
    Some(*maker)
}

/// Whether the label of `code` has a maker's site.
pub(crate) fn has_maker(code: &str) -> bool {
    maker(code).is_some()
}

/// The work of `code` on the site of its maker.
async fn work(http: &dyn ScrapeHttp, code: &str) -> Result<Option<ScrapeCandidate>, DomainError> {
    match maker(code) {
        Some(Maker::KnightsVisual) => knights_visual::work(http, code).await,
        None => Ok(None),
    }
}

/// One request to the site of a maker.
async fn ask(http: &dyn ScrapeHttp, url: &str) -> Result<HttpResponse, DomainError> {
    if !allowed(Site::KnightsVisual, url) {
        return Err(DomainError::InvalidInput);
    }
    http.send(HttpRequest {
        site: Site::KnightsVisual,
        url: url.into(),
        json: None,
        no_redirect: true,
        retry: false,
        max_bytes: None,
    })
    .await
}

/// The address of the jacket of `code`, not yet asked for (R6-7). `known` is the
/// address that the data of the maker brought; without one the page is asked for
/// it. COV-2 d: a page that refuses or fails names none.
pub(crate) async fn jacket(http: &dyn ScrapeHttp, code: &str, known: &str) -> Option<String> {
    if is_picture(known) {
        return Some(known.to_owned());
    }
    let found = work(http, code).await.ok()??;
    is_picture(&found.metadata.fanart).then_some(found.metadata.fanart)
}

/// SRC-M1 a: the makers as one source of data. Labels outside the table have none.
pub struct Makers;

impl ScrapeSource for Makers {
    fn lookup<'a>(
        &'a self,
        http: &'a dyn ScrapeHttp,
        code: &'a str,
    ) -> LibraryFuture<'a, Vec<ScrapeCandidate>> {
        Box::pin(async move { Ok(work(http, code).await?.into_iter().collect()) })
    }

    fn serves(&self, code: &str) -> bool {
        has_maker(code)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mypikpak_domain::library::{CoverSource, ScrapeSourceKind};
    use std::sync::Mutex;

    const SEARCH: &str = "https://www.knights-visual.com/?s=kv-116";
    const WORK: &str = "https://www.knights-visual.com/works/series/kind/kv-116/";
    const JACKET: &str = "https://www.knights-visual.com/wp-content/uploads/2014/11/kv-116-00.jpg";
    const FRONT: &str = "https://www.knights-visual.com/wp-content/uploads/2014/11/kv-116.jpg";

    fn jpeg(height: u32) -> Vec<u8> {
        let mut bytes = Vec::new();
        image::codecs::jpeg::JpegEncoder::new(&mut bytes)
            .encode(
                &vec![90; (350 * height) as usize],
                350,
                height,
                image::ExtendedColorType::L8,
            )
            .unwrap();
        bytes
    }

    fn search_page(link: &str) -> String {
        format!(
            r#"<article><a href="{link}#respond">0</a>
        <h2 class="post-title entry-title"> <a href="{link}" rel="bookmark">Title</a></h2></article>"#
        )
    }

    fn row(name: &str, value: &str) -> String {
        format!(r#"<tr><td class="label">{name}</td><td class="data">{value}</td></tr>"#)
    }

    fn work_page(rows: &[(&str, &str)], pictures: &str) -> String {
        let rows: String = rows.iter().map(|(name, value)| row(name, value)).collect();
        format!(
            r#"<h1 class="post-title entry-title">KV-116 作品の名前</h1>{pictures}
        <div class="kvp_goods_info_table"><table class="line"><tbody>{rows}</tbody></table></div>
        <p>sales text</p>
        <ol class="comments"><li>出演者 reader 発売日 1999年1月1日</li></ol>"#
        )
    }

    const PICTURES: &str = r#"<a href="/wp-content/uploads/2014/11/kv-116-00.jpg"><img
    src="/wp-content/uploads/2014/11/kv-116.jpg"></a>"#;

    /// The jacket when it is named and usable; `Err` when it did not come.
    async fn cover(
        http: &dyn ScrapeHttp,
        code: &str,
        known: &str,
    ) -> Result<Option<String>, DomainError> {
        let Some(url) = jacket(http, code, known).await else {
            return Ok(None);
        };
        match usable(http, &url).await {
            Ok(()) => Ok(Some(url)),
            Err(DomainError::SourceUnreadable) => Ok(None),
            Err(error) => Err(error),
        }
    }

    /// Answers the search, the page of the work and every picture; keeps the requests.
    struct MakerSite {
        search: (u16, String),
        work: (u16, String),
        picture: (u16, Vec<u8>),
        urls: Mutex<Vec<String>>,
    }

    impl MakerSite {
        fn new(work: String) -> Self {
            Self {
                search: (200, search_page(WORK)),
                work: (200, work),
                picture: (200, jpeg(495)),
                urls: Mutex::new(vec![]),
            }
        }
        fn with_pictures(pictures: &str) -> Self {
            Self::new(work_page(&[("商品番号", "KV-116")], pictures))
        }
        fn urls(&self) -> Vec<String> {
            self.urls.lock().unwrap().clone()
        }
        async fn data(&self) -> Result<Vec<ScrapeCandidate>, DomainError> {
            Makers.lookup(self, "KV-116").await
        }
    }

    impl ScrapeHttp for MakerSite {
        fn send(&self, r: HttpRequest) -> LibraryFuture<'_, HttpResponse> {
            assert_eq!(r.site, Site::KnightsVisual);
            assert!(r.no_redirect && !r.retry, "COV-2 d: one try, no redirect");
            let (status, body) = if r.url == SEARCH {
                (self.search.0, self.search.1.clone().into_bytes())
            } else if r.url.ends_with(".jpg") {
                self.picture.clone()
            } else {
                (self.work.0, self.work.1.clone().into_bytes())
            };
            self.urls.lock().unwrap().push(r.url);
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
    async fn src_m1_c_the_table_of_the_page_gives_the_data() {
        let site = MakerSite::new(work_page(
            &[
                ("商品番号", "KV-116"),
                ("レーベル", "Label A"),
                ("出演者", "山田 花子、佐藤・エミ/ 鈴木，A,B"),
                ("監督", "Director"),
                ("収録時間", "128分"),
                ("発売日", "2017年10月1日"),
            ],
            PICTURES,
        ));
        let hits = site.data().await.unwrap();
        let [hit] = hits.as_slice() else {
            panic!("one hit")
        };
        assert_eq!(site.urls(), [SEARCH, WORK]);
        assert_eq!(hit.source, ScrapeSourceKind::KnightsVisual);
        assert_eq!(hit.cover, CoverSource::OfficialSite);
        let m = &hit.metadata;
        assert_eq!(
            [
                &m.code,
                &m.title,
                &m.studio,
                &m.label,
                &m.release_date,
                &m.fanart
            ],
            [
                "KV-116",
                "作品の名前",
                "Knights Visual",
                "Label A",
                "2017-10-01",
                JACKET
            ]
        );
        assert_eq!(m.actors, ["山田 花子", "佐藤・エミ", "鈴木", "A", "B"]);
        assert_eq!(m.runtime_min, Some(128));
        assert!(m.tags.is_empty() && m.plot.is_empty() && m.directors.is_empty());
    }

    #[tokio::test]
    async fn src_m1_c_missing_fields_stay_empty_and_links_name_the_performers() {
        let linked = r#"<a href="/a">Name, One</a> <a href="/b">Two</a>"#;
        let rows = [
            ("商品番号", "kv-116"),
            ("出演者", linked),
            ("収録時間", "未定"),
            ("発売日", "近日"),
        ];
        let hits = MakerSite::new(work_page(&rows, "")).data().await.unwrap();
        let m = &hits[0].metadata;
        assert_eq!(m.actors, ["Name, One", "Two"]);
        assert_eq!(m.runtime_min, None);
        assert!(m.release_date.is_empty() && m.label.is_empty() && m.fanart.is_empty());
        assert_eq!(hits[0].cover, CoverSource::NoOfficialCover);
    }

    #[tokio::test]
    async fn src_m1_b_only_the_own_page_that_states_the_number_is_a_hit() {
        // The search page names no page of exactly this number: nothing more is asked.
        for link in [
            "https://www.knights-visual.com/works/series/kind/kv-1160/",
            "https://www.knights-visual.com/works/series/kv-116/kind/",
            "https://www.knights-visual.com/news/kv-116/",
            "https://www.knights-visual.com/works/kind/kv-116/?replytocom=1",
            "https://evil.example/works/series/kind/kv-116/",
        ] {
            let mut site = MakerSite::with_pictures(PICTURES);
            site.search.1 = search_page(link);
            assert!(site.data().await.unwrap().is_empty(), "{link}");
            assert_eq!(site.urls(), [SEARCH], "{link}");
        }
        // The page has another number, or none.
        for rows in [&[("商品番号", "KV-117")][..], &[("レーベル", "KV-116")][..]] {
            let site = MakerSite::new(work_page(rows, PICTURES));
            assert!(site.data().await.unwrap().is_empty());
            assert_eq!(site.urls(), [SEARCH, WORK]);
        }
    }

    #[tokio::test]
    async fn src_m1_a_a_refusing_maker_has_no_hit() {
        for status in [301, 403, 404, 429, 503] {
            let mut site = MakerSite::with_pictures(PICTURES);
            site.search.0 = status;
            assert!(site.data().await.unwrap_or_default().is_empty());
            assert_eq!(site.urls(), [SEARCH], "status {status}");
            let mut site = MakerSite::with_pictures(PICTURES);
            site.work.0 = status;
            assert!(site.data().await.unwrap_or_default().is_empty());
            assert_eq!(site.urls(), [SEARCH, WORK], "status {status}");
        }
    }

    #[tokio::test]
    async fn src_m1_e_a_label_outside_the_table_asks_no_maker() {
        let site = MakerSite::with_pictures(PICTURES);
        assert!(Makers.serves("KV-116"));
        for code in ["SSIS-001", "DV-1234", "AKV-179", "KV"] {
            assert!(!Makers.serves(code));
            assert!(Makers.lookup(&site, code).await.unwrap().is_empty());
            assert_eq!(cover(&site, code, "").await, Ok(None));
        }
        assert!(site.urls().is_empty());
    }

    #[tokio::test]
    async fn src_m1_b_the_linked_jacket_comes_before_the_front() {
        let front = r#"<img src="/wp-content/uploads/2014/11/kv-116.jpg">"#;
        let jacket_text = r#"<a href="/wp-content/uploads/2014/11/kv-116-00.jpg">text</a>"#;
        for (pictures, want) in [
            (PICTURES.to_owned(), JACKET),
            (format!("{front}{PICTURES}"), JACKET),
            (front.to_owned(), FRONT),
            // Only the link around the picture is the jacket.
            (format!("{front}{jacket_text}"), FRONT),
        ] {
            let site = MakerSite::with_pictures(&pictures);
            assert_eq!(cover(&site, "KV-116", "").await, Ok(Some(want.to_owned())));
            assert_eq!(site.urls(), [SEARCH, WORK, want]);
        }
        // The address that came with the data needs no page.
        let site = MakerSite::with_pictures("");
        assert_eq!(
            cover(&site, "KV-116", JACKET).await,
            Ok(Some(JACKET.to_owned()))
        );
        assert_eq!(site.urls(), [JACKET]);
    }

    #[tokio::test]
    async fn cov2_c_a_page_without_exactly_that_picture_has_no_cover() {
        for src in [
            "",
            "https://www.knights-visual.com/wp-content/uploads/2020/01/kv-116-01.jpg",
            "https://www.knights-visual.com/wp-content/uploads/2020/01/kv-1160.jpg",
            "https://www.knights-visual.com/wp-content/uploads/2020/01/akv-116.jpg",
            "https://www.knights-visual.com/wp-content/uploads/2020/01/kv-117-00.jpg",
            "https://www.knights-visual.com/wp-content/uploads/kv-116.jpg",
            "https://www.knights-visual.com/wp-content/themes/2020/01/kv-116.jpg",
            "https://evil.example/wp-content/uploads/2020/01/kv-116.jpg",
            "//evil.example/wp-content/uploads/2020/01/kv-116.jpg",
            "http://www.knights-visual.com/wp-content/uploads/2020/01/kv-116.jpg",
        ] {
            let site =
                MakerSite::with_pictures(&format!(r#"<a href="{src}"><img src="{src}"></a>"#));
            assert_eq!(cover(&site, "KV-116", "").await, Ok(None), "{src}");
            assert_eq!(site.urls(), [SEARCH, WORK], "{src}");
        }
    }

    #[tokio::test]
    async fn cov2_c_the_picture_is_a_jpeg_of_300_px_or_more() {
        for (body, want) in [
            (jpeg(299), None),
            (jpeg(300), Some(JACKET.to_owned())),
            (b"<html></html>".to_vec(), None),
        ] {
            let mut site = MakerSite::with_pictures(PICTURES);
            site.picture = (200, body);
            assert_eq!(cover(&site, "KV-116", "").await, Ok(want));
        }
    }

    #[tokio::test]
    async fn cov2_d_a_page_that_refuses_is_no_cover_and_a_refused_picture_is_told_apart() {
        for status in [301, 403, 404, 429, 503] {
            let mut site = MakerSite::with_pictures(PICTURES);
            site.search.0 = status;
            assert_eq!(cover(&site, "KV-116", "").await, Ok(None), "page {status}");
            let mut site = MakerSite::with_pictures(PICTURES);
            site.picture.0 = status;
            let answer = cover(&site, "KV-116", "").await;
            assert_eq!(answer == Ok(None), status == 404, "picture {status}");
            assert_eq!(answer.is_err(), status != 404, "picture {status}");
            assert_eq!(site.urls(), [SEARCH, WORK, JACKET]);
        }
    }

    #[test]
    fn src_m1_b_the_write_step_takes_exactly_the_two_addresses() {
        assert!(is_picture(JACKET) && is_picture(FRONT));
        for url in [
            SEARCH,
            WORK,
            "https://www.knights-visual.com/?s=kv-116.jpg",
            "https://www.knights-visual.com/wp-content/uploads/2014/11/kv-116-01.jpg",
            "https://www.knights-visual.com/wp-content/uploads/2014/11/kv-116-00-00.jpg",
            "https://www.knights-visual.com/wp-content/uploads/2014/11/banner.jpg",
            "https://www.knights-visual.com/wp-content/uploads/2014/11/ssis-001-00.jpg",
            "https://www.knights-visual.com/wp-content/uploads/14/11/kv-116-00.jpg",
            "https://www.knights-visual.com/wp-content/uploads/2014/11/x/kv-116-00.jpg",
            "https://www.knights-visual.com/wp-content/uploads/2014/11/kv-116-00.jpg?x=1",
            "https://evil.example/wp-content/uploads/2014/11/kv-116-00.jpg",
        ] {
            assert!(!is_picture(url), "{url}");
        }
    }
}
