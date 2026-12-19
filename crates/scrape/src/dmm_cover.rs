use crate::http::{ScrapeStatus, allowed, is_redirect_status, status_outcome};
use image::{ImageFormat, ImageReader, imageops::FilterType};
use mypikpak_core::library::{
    LibraryStore, SCRAPE_COVER_PROBE_BUDGET_MS, SCRAPE_DMM_FALLBACK_PROBES,
    cover::{cid, verify},
    ports::*,
};
use mypikpak_domain::{error::DomainError, library::*};
use std::{
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};

#[derive(Default)]
pub struct OfficialCover {
    /// FB-05: per-run breaker; a DMM image 3xx that is not the `now_printing`
    /// placeholder means every further `pics.dmm.co.jp` probe is pointless.
    dmm_image_tripped: AtomicBool,
}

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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ProbeOutcome {
    Matched,
    Miss,
    BreakDmm,
}

async fn send_probe(
    http: &dyn ScrapeHttp,
    site: Site,
    url: &str,
) -> Result<HttpResponse, DomainError> {
    if !allowed(site, url) {
        return Err(DomainError::InvalidInput);
    }
    http.send(HttpRequest {
        site,
        url: url.into(),
        json: None,
        no_redirect: true,
    })
    .await
}

async fn fetch(
    http: &dyn ScrapeHttp,
    site: Site,
    url: &str,
) -> Result<Option<Vec<u8>>, DomainError> {
    let r = send_probe(http, site, url).await?;
    Ok((status_outcome(r.status) == ScrapeStatus::Ok).then_some(r.body))
}

fn is_dmm_break(r: &HttpResponse) -> bool {
    if !is_redirect_status(r.status) {
        return false;
    }
    let location = r.location.as_deref().unwrap_or("");
    let placeholder = location.contains("now_printing")
        || String::from_utf8_lossy(&r.body).contains("now_printing");
    !placeholder
}

async fn probe_detailed(
    http: &dyn ScrapeHttp,
    site: Site,
    url: &str,
    reference: &[u8],
) -> Result<ProbeOutcome, DomainError> {
    let r = send_probe(http, site, url).await?;
    if status_outcome(r.status) == ScrapeStatus::Ok {
        return Ok(
            if thumbnail(&r.body).is_some_and(|gray| verify::matches(reference, &gray, 200, 135)) {
                ProbeOutcome::Matched
            } else {
                ProbeOutcome::Miss
            },
        );
    }
    if site == Site::Dmm && is_dmm_break(&r) {
        return Ok(ProbeOutcome::BreakDmm);
    }
    Ok(ProbeOutcome::Miss)
}

async fn probe(
    http: &dyn ScrapeHttp,
    site: Site,
    url: &str,
    reference: &[u8],
) -> Result<bool, DomainError> {
    Ok(probe_detailed(http, site, url, reference).await? == ProbeOutcome::Matched)
}

impl OfficialCover {
    /// FB-05: probe DMM image prefixes with a hard cap on unlearned fallback
    /// probes and an immediate stop on a non-placeholder DMM image redirect.
    // reuse-ignore: breaker/cap wrapper around cid::candidates (the pure prefix table stays in core)
    async fn probe_dmm_fallback(
        &self,
        http: &dyn ScrapeHttp,
        code: &str,
        reference: &[u8],
        learned: Option<&str>,
    ) -> Result<Option<(String, String)>, DomainError> {
        if self.dmm_image_tripped.load(Ordering::SeqCst) {
            return Ok(None);
        }
        let learned = learned.filter(|prefix| cid::known_prefix(prefix));
        let mut fallback_probes = 0_usize;
        for (prefix, url) in cid::candidates(code, learned) {
            let is_learned = Some(prefix.as_str()) == learned;
            if !is_learned {
                if fallback_probes >= SCRAPE_DMM_FALLBACK_PROBES {
                    break;
                }
                fallback_probes += 1;
            }
            match probe_detailed(http, Site::Dmm, &url, reference).await? {
                ProbeOutcome::Matched => return Ok(Some((prefix, url))),
                ProbeOutcome::BreakDmm => {
                    self.dmm_image_tripped.store(true, Ordering::SeqCst);
                    return Ok(None);
                }
                ProbeOutcome::Miss => {}
            }
        }
        Ok(None)
    }

    // reuse-ignore: private helper separating the cover-probe budget from CoverResolver::resolve
    async fn resolve_cover(
        &self,
        http: &dyn ScrapeHttp,
        store: &dyn LibraryStore,
        c: &mut ScrapeCandidate,
    ) -> Result<(), DomainError> {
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
        if let Some((prefix, url)) = self
            .probe_dmm_fallback(http, &m.code, &gray, learned.as_deref())
            .await?
        {
            store.put_dmm_prefix(&label, &prefix, store.now_ms())?;
            m.fanart = url;
            c.cover = CoverSource::DmmProbed;
        }
        Ok(())
    }
}

impl CoverResolver for OfficialCover {
    fn resolve<'a>(
        &'a self,
        http: &'a dyn ScrapeHttp,
        store: &'a dyn LibraryStore,
        c: &'a mut ScrapeCandidate,
    ) -> LibraryFuture<'a, ()> {
        Box::pin(async move {
            let budget = Duration::from_millis(SCRAPE_COVER_PROBE_BUDGET_MS);
            match tokio::time::timeout(budget, self.resolve_cover(http, store, c)).await {
                Ok(result) => result,
                Err(_) => Ok(()),
            }
        })
    }
    fn begin_run(&self) {
        self.dmm_image_tripped.store(false, Ordering::SeqCst);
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
    use std::sync::{Arc, Mutex};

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
            OfficialCover::default()
                .image(&Redirect, "https://c0.jdbstatic.com/covers/x.jpg")
                .await
                .unwrap_err(),
            DomainError::InvalidInput
        );
    }

    struct GeoRedirect(Mutex<usize>);
    impl ScrapeHttp for GeoRedirect {
        fn send(&self, r: HttpRequest) -> LibraryFuture<'_, HttpResponse> {
            Box::pin(async move {
                *self.0.lock().unwrap() += 1;
                assert_eq!(r.site, Site::Dmm);
                Ok(HttpResponse {
                    status: 302,
                    body: vec![],
                    location: Some("https://pics.dmm.co.jp/service/-/exchange/".into()),
                })
            })
        }
    }

    struct MissingImages(Mutex<Vec<String>>);
    impl ScrapeHttp for MissingImages {
        fn send(&self, r: HttpRequest) -> LibraryFuture<'_, HttpResponse> {
            Box::pin(async move {
                self.0.lock().unwrap().push(r.url);
                Ok(HttpResponse {
                    status: 404,
                    body: vec![],
                    location: None,
                })
            })
        }
    }

    #[tokio::test]
    async fn dmm_302_circuit_breaker_and_probe_cap() {
        let geo = Arc::new(GeoRedirect(Mutex::new(0)));
        let cover = OfficialCover::default();
        assert!(
            cover
                .probe_dmm_fallback(geo.as_ref(), "XYZ-123", &[1], None)
                .await
                .unwrap()
                .is_none()
        );
        assert_eq!(*geo.0.lock().unwrap(), 1, "geo 302 trips after one probe");
        // Same run: the breaker blocks every further pics.dmm.co.jp probe.
        assert!(
            cover
                .probe_dmm_fallback(geo.as_ref(), "XYZ-124", &[1], None)
                .await
                .unwrap()
                .is_none()
        );
        assert_eq!(*geo.0.lock().unwrap(), 1, "breaker stays tripped this run");
        cover.begin_run();
        let _ = cover
            .probe_dmm_fallback(geo.as_ref(), "XYZ-125", &[1], None)
            .await
            .unwrap();
        assert_eq!(*geo.0.lock().unwrap(), 2, "a new run resets the breaker");

        let miss = Arc::new(MissingImages(Mutex::new(vec![])));
        let cover = OfficialCover::default();
        assert!(
            cover
                .probe_dmm_fallback(miss.as_ref(), "XYZ-123", &[1], None)
                .await
                .unwrap()
                .is_none()
        );
        let urls = miss.0.lock().unwrap();
        assert_eq!(urls.len(), SCRAPE_DMM_FALLBACK_PROBES);
        assert!(
            urls.iter()
                .all(|url| url.starts_with("https://pics.dmm.co.jp/"))
        );
    }
}
