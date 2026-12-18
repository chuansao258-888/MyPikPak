use crate::http::allowed;
use image::{ImageFormat, ImageReader, imageops::FilterType};
use mypikpak_core::library::{
    LibraryStore,
    cover::{cid, verify},
    ports::*,
};
use mypikpak_domain::{error::DomainError, library::*};
pub struct OfficialCover;

fn thumbnail(bytes: &[u8]) -> Option<Vec<u8>> {
    let mut reader = ImageReader::with_format(std::io::Cursor::new(bytes), ImageFormat::Jpeg);
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(8192);
    limits.max_image_height = Some(8192);
    limits.max_alloc = Some(96 * 1024 * 1024);
    reader.limits(limits);
    let img = reader.decode().ok()?;
    if img.width() < 160 || img.height() < 100 {
        return None;
    }
    Some(
        img.resize_exact(200, 135, FilterType::Triangle)
            .to_luma8()
            .into_raw(),
    )
}
async fn fetch(
    http: &dyn ScrapeHttp,
    site: Site,
    url: &str,
) -> Result<Option<Vec<u8>>, DomainError> {
    if !allowed(site, url) {
        return Err(DomainError::InvalidInput);
    }
    let r = http
        .send(HttpRequest {
            site,
            url: url.into(),
            json: None,
            no_redirect: true,
        })
        .await?;
    Ok((crate::http::status_outcome(r.status) == crate::http::ScrapeStatus::Ok).then_some(r.body))
}
async fn probe(
    http: &dyn ScrapeHttp,
    site: Site,
    url: &str,
    reference: &[u8],
) -> Result<bool, DomainError> {
    let Some(bytes) = fetch(http, site, url).await? else {
        return Ok(false);
    };
    Ok(thumbnail(&bytes).is_some_and(|gray| verify::matches(reference, &gray, 200, 135)))
}
impl CoverResolver for OfficialCover {
    fn resolve<'a>(
        &'a self,
        http: &'a dyn ScrapeHttp,
        store: &'a dyn LibraryStore,
        c: &'a mut ScrapeCandidate,
    ) -> LibraryFuture<'a, ()> {
        Box::pin(async move {
            let m = &mut c.metadata;
            let reference = std::mem::take(&mut m.landscape);
            if c.source == ScrapeSourceKind::Dmm
                && c.cover == CoverSource::DmmOfficialHd
                && allowed(Site::Dmm, &m.fanart)
            {
                return Ok(());
            }
            c.cover = CoverSource::NoOfficialCover;
            m.fanart.clear();
            let Some((label, _)) = cid::parts(&m.code) else {
                return Ok(());
            };
            if reference.is_empty() || label.starts_with("fc2") || label == "heyzo" {
                return Ok(());
            }
            let Some(gray) = fetch(http, Site::JavDb, &reference)
                .await?
                .and_then(|b| thumbnail(&b))
            else {
                return Ok(());
            };
            if let Some(url) = cid::mgstage(&m.code)
                && probe(http, Site::Mgstage, &url, &gray).await?
            {
                c.cover = CoverSource::MgstageOfficial;
                m.fanart = url;
                return Ok(());
            }
            let learned = store.get_dmm_prefix(&label)?;
            for (prefix, url) in cid::candidates(&m.code, learned.as_deref()) {
                if probe(http, Site::Dmm, &url, &gray).await? {
                    store.put_dmm_prefix(&label, &prefix, store.now_ms())?;
                    m.fanart = url;
                    c.cover = CoverSource::DmmProbed;
                    break;
                }
            }
            Ok(())
        })
    }
    fn image<'a>(&'a self, http: &'a dyn ScrapeHttp, url: &'a str) -> LibraryFuture<'a, Vec<u8>> {
        Box::pin(async move {
            let site = if allowed(Site::Mgstage, url) {
                Site::Mgstage
            } else {
                Site::Dmm
            };
            if !url.ends_with(".jpg") {
                return Err(DomainError::InvalidInput);
            }
            let bytes = fetch(http, site, url)
                .await?
                .ok_or(DomainError::SourceUnreadable)?;
            if !bytes.starts_with(&[255, 216, 255]) {
                return Err(DomainError::SourceUnreadable);
            }
            Ok(bytes)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    struct Redirect;
    impl ScrapeHttp for Redirect {
        fn send(&self, r: HttpRequest) -> LibraryFuture<'_, HttpResponse> {
            assert!(r.no_redirect);
            Box::pin(async {
                Ok(HttpResponse {
                    status: 302,
                    body: b"now_printing".to_vec(),
                    location: None,
                })
            })
        }
    }
    #[tokio::test]
    async fn lib_b19_now_printing_redirect_is_miss() {
        assert!(
            !probe(&Redirect, Site::Dmm, "https://pics.dmm.co.jp/a.jpg", &[1])
                .await
                .unwrap()
        );
    }
    #[tokio::test]
    async fn lib_b19_never_writes_source_watermarked_image() {
        assert_eq!(
            OfficialCover
                .image(&Redirect, "https://c0.jdbstatic.com/covers/x.jpg")
                .await
                .unwrap_err(),
            DomainError::InvalidInput
        );
    }
}
