//! SCRX R8: uncensored factory covers are the factory's own image. Unlike the
//! DMM probe, there is no reverse lookup — only https host allow-listing, a
//! decodable JPEG and a minimum size. Censored candidates fall through to the
//! existing DMM probe.
use crate::{dmm_cover::OfficialCover, http::allowed};
use image::{ImageFormat, ImageReader};
use mypikpak_core::library::{LibraryStore, ports::*};
use mypikpak_domain::{error::DomainError, library::*};

const OFFICIAL: [Site; 5] = [
    Site::OnePondo,
    Site::TenMusume,
    Site::Pacopacomama,
    Site::Carib,
    Site::TokyoHot,
];

fn official_source(kind: ScrapeSourceKind) -> bool {
    matches!(
        kind,
        ScrapeSourceKind::OnePondo
            | ScrapeSourceKind::TenMusume
            | ScrapeSourceKind::Pacopacomama
            | ScrapeSourceKind::Carib
            | ScrapeSourceKind::TokyoHot
    )
}

fn official_site(url: &str) -> Option<Site> {
    OFFICIAL.into_iter().find(|site| allowed(*site, url))
}

/// A cover is usable when it decodes as JPEG at ≥ 400×225 (R8).
fn acceptable(bytes: &[u8]) -> bool {
    let mut reader = ImageReader::with_format(std::io::Cursor::new(bytes), ImageFormat::Jpeg);
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(8192);
    limits.max_image_height = Some(8192);
    limits.max_alloc = Some(96 * 1024 * 1024);
    reader.limits(limits);
    reader
        .decode()
        .map(|img| img.width() >= 400 && img.height() >= 225)
        .unwrap_or(false)
}

async fn fetch(
    http: &dyn ScrapeHttp,
    site: Site,
    url: &str,
) -> Result<Option<Vec<u8>>, DomainError> {
    let response = http
        .send(HttpRequest {
            site,
            url: url.into(),
            json: None,
            no_redirect: true,
        })
        .await?;
    Ok((response.status == 200).then_some(response.body))
}

pub struct OfficialSiteCover {
    inner: OfficialCover,
}
impl Default for OfficialSiteCover {
    fn default() -> Self {
        Self {
            inner: OfficialCover,
        }
    }
}

/// Validate and (on success) keep the factory's own cover; on any failure drop
/// it so the write step skips the cover. Censored candidates never reach here.
async fn resolve_official(
    http: &dyn ScrapeHttp,
    c: &mut ScrapeCandidate,
) -> Result<(), DomainError> {
    let url = std::mem::take(&mut c.metadata.fanart);
    let mut accepted = false;
    if let Some(site) = official_site(&url)
        && let Some(bytes) = fetch(http, site, &url).await?
    {
        accepted = acceptable(&bytes);
    }
    if accepted {
        c.cover = CoverSource::OfficialSite;
        c.metadata.fanart = url;
    } else {
        c.cover = CoverSource::NoOfficialCover;
        c.metadata.fanart.clear();
    }
    Ok(())
}

impl CoverResolver for OfficialSiteCover {
    fn resolve<'a>(
        &'a self,
        http: &'a dyn ScrapeHttp,
        store: &'a dyn LibraryStore,
        c: &'a mut ScrapeCandidate,
    ) -> LibraryFuture<'a, ()> {
        Box::pin(async move {
            if official_source(c.source) {
                return resolve_official(http, c).await;
            }
            self.inner.resolve(http, store, c).await
        })
    }
    fn image<'a>(&'a self, http: &'a dyn ScrapeHttp, url: &'a str) -> LibraryFuture<'a, Vec<u8>> {
        Box::pin(async move {
            let Some(site) = official_site(url) else {
                return self.inner.image(http, url).await;
            };
            if !url.ends_with(".jpg") {
                return Err(DomainError::InvalidInput);
            }
            let bytes = fetch(http, site, url)
                .await?
                .ok_or(DomainError::SourceUnreadable)?;
            if !acceptable(&bytes) {
                return Err(DomainError::SourceUnreadable);
            }
            Ok(bytes)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::ImageEncoder;

    struct Jpeg(Vec<u8>);
    impl ScrapeHttp for Jpeg {
        fn send(&self, r: HttpRequest) -> LibraryFuture<'_, HttpResponse> {
            assert_eq!(r.site, Site::OnePondo);
            let body = self.0.clone();
            Box::pin(async move { Ok(HttpResponse { status: 200, body }) })
        }
    }

    struct NoHttp;
    impl ScrapeHttp for NoHttp {
        fn send(&self, _: HttpRequest) -> LibraryFuture<'_, HttpResponse> {
            Box::pin(async { Err(DomainError::NetworkFailed) })
        }
    }

    fn jpeg_400x225() -> Vec<u8> {
        let mut bytes = Vec::new();
        let image = image::RgbImage::from_pixel(400, 225, image::Rgb([10, 20, 30]));
        image::codecs::jpeg::JpegEncoder::new(&mut bytes)
            .write_image(image.as_raw(), 400, 225, image::ExtendedColorType::Rgb8)
            .unwrap();
        bytes
    }

    fn candidate(fanart: &str) -> ScrapeCandidate {
        ScrapeCandidate {
            candidate_id: "010121_001".into(),
            source: ScrapeSourceKind::OnePondo,
            metadata: NfoMetadata {
                fanart: fanart.into(),
                ..Default::default()
            },
            cover: CoverSource::OfficialSite,
            diff: ScrapeDiff::default(),
        }
    }

    #[tokio::test]
    async fn official_site_cover_accepts_d2pass_thumb() {
        let http = Jpeg(jpeg_400x225());
        let url = "https://www.1pondo.tv/moviepages/010121_001/images/str.jpg";
        let mut c = candidate(url);
        resolve_official(&http, &mut c).await.unwrap();
        assert_eq!(c.cover, CoverSource::OfficialSite);
        assert_eq!(c.metadata.fanart, url);
    }

    #[tokio::test]
    async fn official_site_cover_rejects_other_hosts() {
        let mut c = candidate("https://evil.example/moviepages/010121_001/images/str.jpg");
        resolve_official(&NoHttp, &mut c).await.unwrap();
        assert_eq!(c.cover, CoverSource::NoOfficialCover);
        assert!(c.metadata.fanart.is_empty());
    }
}
