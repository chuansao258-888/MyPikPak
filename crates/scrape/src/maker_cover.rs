//! COV-2 c: the site of a maker shows the cover of a work that DMM, MGStage and
//! JavDB cannot give without a mark. Only the picture is taken, never texts.
use crate::{
    dom::selector,
    http::{ScrapeStatus, allowed, status_outcome},
};
use mypikpak_core::library::{cover::cid, ports::*};
use mypikpak_domain::limits;
use reqwest::Url;
use scraper::Html;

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

/// The address of a cover on a maker's site, for the write step.
pub(crate) fn is_picture(url: &str) -> bool {
    allowed(Site::KnightsVisual, url) && !url.contains('?')
}

/// The cover of `code` on the site of its maker. COV-2 d: a refusal, an error or
/// a missing picture is `None` and never fails the work.
pub(crate) async fn find(http: &dyn ScrapeHttp, code: &str) -> Option<String> {
    match maker(code)? {
        Maker::KnightsVisual => knights_visual(http, &code.to_ascii_lowercase()).await,
    }
}

async fn knights_visual(http: &dyn ScrapeHttp, number: &str) -> Option<String> {
    let page = format!("https://www.knights-visual.com/?s={number}");
    let html = get(http, &page).await?;
    let url = cover_address(&String::from_utf8_lossy(&html), &page, number)?;
    acceptable(&get(http, &url).await?).then_some(url)
}

async fn get(http: &dyn ScrapeHttp, url: &str) -> Option<Vec<u8>> {
    if !allowed(Site::KnightsVisual, url) {
        return None;
    }
    let response = http
        .send(HttpRequest {
            site: Site::KnightsVisual,
            url: url.into(),
            json: None,
            no_redirect: true,
            retry: false,
            max_bytes: None,
        })
        .await
        .ok()?;
    (status_outcome(response.status) == ScrapeStatus::Ok).then_some(response.body)
}

/// The uploaded picture whose file name is exactly the number.
fn cover_address(html: &str, page: &str, number: &str) -> Option<String> {
    let base = Url::parse(page).ok()?;
    let links = selector("img[src], a[href]").ok()?;
    let file = format!("{number}.jpg");
    Html::parse_document(html)
        .select(&links)
        .filter_map(|node| {
            let link = node.value().attr("src");
            base.join(link.or_else(|| node.value().attr("href"))?).ok()
        })
        .find(|url| is_upload(url, &file))
        .map(String::from)
}

/// `/wp-content/uploads/<year>/<month>/<file>` on the maker's own host.
fn is_upload(url: &Url, file: &str) -> bool {
    let digits =
        |part: &str, len: usize| part.len() == len && part.bytes().all(|b| b.is_ascii_digit());
    let parts: Vec<&str> = url.path().split('/').collect();
    is_picture(url.as_str())
        && matches!(
            parts.as_slice(),
            ["", "wp-content", "uploads", year, month, name]
                if digits(year, 4) && digits(month, 2) && *name == file
        )
}

fn acceptable(bytes: &[u8]) -> bool {
    crate::image_decode::decode_jpeg(
        bytes,
        limits::SCRAPE_IMAGE_MAX_SIDE,
        limits::SCRAPE_IMAGE_MAX_ALLOC_BYTES,
    )
    .is_some_and(|img| img.height() >= limits::SCRAPE_MAKER_COVER_MIN_HEIGHT)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    const PAGE: &str = "https://www.knights-visual.com/?s=kv-179";
    const COVER: &str = "https://www.knights-visual.com/wp-content/uploads/2020/01/kv-179.jpg";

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

    fn html(src: &str) -> String {
        format!(r#"<html><body><article><img src="{src}" alt=""></article></body></html>"#)
    }

    /// Answers the page and the picture; keeps the requests.
    struct MakerSite {
        page: (u16, String),
        picture: (u16, Vec<u8>),
        urls: Mutex<Vec<String>>,
    }

    impl MakerSite {
        fn new(src: &str) -> Self {
            Self {
                page: (200, html(src)),
                picture: (200, jpeg(495)),
                urls: Mutex::new(vec![]),
            }
        }
        fn urls(&self) -> Vec<String> {
            self.urls.lock().unwrap().clone()
        }
    }

    impl ScrapeHttp for MakerSite {
        fn send(&self, r: HttpRequest) -> LibraryFuture<'_, HttpResponse> {
            assert_eq!(r.site, Site::KnightsVisual);
            assert!(r.no_redirect && !r.retry, "COV-2 d: one try, no redirect");
            let (status, body) = if r.url == PAGE {
                (self.page.0, self.page.1.clone().into_bytes())
            } else {
                self.picture.clone()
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
    async fn cov2_c_the_picture_named_by_the_number_is_the_cover() {
        for src in [COVER, "/wp-content/uploads/2020/01/kv-179.jpg"] {
            let site = MakerSite::new(src);
            assert_eq!(find(&site, "KV-179").await.as_deref(), Some(COVER));
            assert_eq!(site.urls(), [PAGE, COVER]);
        }
    }

    #[tokio::test]
    async fn cov2_c_a_page_without_exactly_that_picture_has_no_cover() {
        for src in [
            "",
            "https://www.knights-visual.com/wp-content/uploads/2020/01/kv-179-01.jpg",
            "https://www.knights-visual.com/wp-content/uploads/2020/01/kv-1790.jpg",
            "https://www.knights-visual.com/wp-content/uploads/2020/01/akv-179.jpg",
            "https://www.knights-visual.com/wp-content/uploads/kv-179.jpg",
            "https://www.knights-visual.com/wp-content/themes/2020/01/kv-179.jpg",
            "https://evil.example/wp-content/uploads/2020/01/kv-179.jpg",
            "//evil.example/wp-content/uploads/2020/01/kv-179.jpg",
            "http://www.knights-visual.com/wp-content/uploads/2020/01/kv-179.jpg",
        ] {
            let site = MakerSite::new(src);
            assert_eq!(find(&site, "KV-179").await, None, "{src}");
            assert_eq!(site.urls(), [PAGE], "{src}");
        }
    }

    #[tokio::test]
    async fn cov2_c_the_picture_is_a_jpeg_of_300_px_or_more() {
        for (body, want) in [
            (jpeg(299), false),
            (jpeg(300), true),
            (b"<html></html>".to_vec(), false),
        ] {
            let mut site = MakerSite::new(COVER);
            site.picture = (200, body);
            assert_eq!(find(&site, "KV-179").await.is_some(), want);
        }
    }

    #[tokio::test]
    async fn cov2_d_a_refusal_of_the_maker_is_no_cover() {
        for status in [301, 403, 404, 429, 503] {
            let mut site = MakerSite::new(COVER);
            site.page.0 = status;
            assert_eq!(find(&site, "KV-179").await, None, "page {status}");
            assert_eq!(site.urls(), [PAGE]);
            let mut site = MakerSite::new(COVER);
            site.picture.0 = status;
            assert_eq!(find(&site, "KV-179").await, None, "picture {status}");
            assert_eq!(site.urls(), [PAGE, COVER]);
        }
        struct Silent;
        impl ScrapeHttp for Silent {
            fn send(&self, _: HttpRequest) -> LibraryFuture<'_, HttpResponse> {
                Box::pin(async { Err(mypikpak_domain::error::DomainError::DriveTimeout) })
            }
        }
        assert_eq!(find(&Silent, "KV-179").await, None);
    }

    #[tokio::test]
    async fn cov2_c_a_label_outside_the_table_asks_no_maker() {
        let site = MakerSite::new(COVER);
        for code in ["SSIS-001", "DV-1234", "AKV-179", "KV"] {
            assert_eq!(find(&site, code).await, None);
        }
        assert!(site.urls().is_empty());
    }
}
