use crate::{
    http::{ScrapeStatus, allowed, is_redirect_status, photo_status, status_outcome},
    javdb::{door::JavDbDoor, mark},
};
use image::imageops::FilterType;
use mypikpak_core::library::{
    LibraryStore, SCRAPE_COVER_PROBE_BUDGET_MS, SCRAPE_DMM_FALLBACK_PROBES,
    cover::{cid, verify},
    ports::*,
};
use mypikpak_domain::{error::DomainError, library::*};
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

pub struct OfficialCover {
    /// FB-05: per-run breaker; a DMM image 3xx that is not the `now_printing`
    /// placeholder means every further `pics.dmm.co.jp` probe is pointless.
    dmm_image_tripped: AtomicBool,
    /// APH-R6 / LC-45: the shared JavDB access door.
    door: Arc<JavDbDoor>,
}

impl OfficialCover {
    pub fn new(door: Arc<JavDbDoor>) -> Self {
        Self {
            dmm_image_tripped: AtomicBool::new(false),
            door,
        }
    }
}

fn thumbnail(bytes: &[u8]) -> Option<Vec<u8>> {
    let img = crate::image_decode::decode_jpeg(
        bytes,
        mypikpak_domain::limits::SCRAPE_IMAGE_MAX_SIDE,
        mypikpak_domain::limits::SCRAPE_IMAGE_MAX_ALLOC_BYTES,
    )?;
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
        retry: true,
        max_bytes: None,
    })
    .await
}

fn is_dmm_break(r: &HttpResponse) -> bool {
    if !is_redirect_status(r.status) {
        return false;
    }
    let location = r.location.as_deref().unwrap_or("");
    let placeholder = location.contains("now_printing")
        || reqwest::Url::parse(location).is_ok_and(|url| {
            url.scheme() == "https"
                && url.host_str() == Some("pics.dmm.com")
                && url.path().starts_with("/mono/noimage/")
        })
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
        // Covers lie on the picture host; an address on the site itself is none.
        if reference.is_empty() || crate::javdb::is_site_page(&reference) {
            return Ok(());
        }
        let javdb_cover = crate::javdb::is_cover_url(&reference);
        // LC-45 order: official cover (as today, probed from the JavDB
        // reference) wins; then the JavDB cover when the mark is absent; else
        // the video frame (no fanart). A closed door counts as no JavDB cover.
        let response = match send_probe(http, Site::JavDb, &reference).await {
            Ok(response) => response,
            Err(error) => return Err(error),
        };
        if status_outcome(response.status) != ScrapeStatus::Ok {
            return Ok(());
        }
        let bytes = response.body;
        let official_probe = !label.starts_with("fc2") && label != "heyzo";
        if official_probe && let Some(gray) = thumbnail(&bytes) {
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
                return Ok(());
            }
        }
        if javdb_cover && !self.door.is_closed() && !mark::jpeg_is_marked(&bytes) {
            c.cover = CoverSource::JavDbClean;
            m.fanart = reference;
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
            // LC-45: take the site from the address; a JavDB cover is fetched
            // again and the mark test is repeated on the bytes to upload.
            let site = if allowed(Site::Mgstage, url) {
                Site::Mgstage
            } else if allowed(Site::Dmm, url) {
                Site::Dmm
            } else if crate::javdb::is_cover_url(url) {
                Site::JavDb
            } else {
                return Err(DomainError::InvalidInput);
            };
            if !url.ends_with(".jpg") {
                return Err(DomainError::InvalidInput);
            }
            if site == Site::JavDb && self.door.is_closed() {
                return Err(DomainError::SourceUnreadable);
            }
            let response = send_probe(http, site, url).await?;
            // F-06: the cover picture host answers without a session and never
            // closes the javdb.com door.
            // F-15: only a missing or unreadable picture means "no cover"; a
            // refusal or a server error fails the step, so a retry asks again.
            photo_status(response.status)?;
            let bytes = response.body;
            if !bytes.starts_with(&[255, 216, 255]) {
                return Err(DomainError::SourceUnreadable);
            }
            if site == Site::JavDb && mark::jpeg_is_marked(&bytes) {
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

    struct ManualClock(std::sync::atomic::AtomicU64);

    impl ManualClock {
        fn new(now: u64) -> Arc<Self> {
            Arc::new(Self(std::sync::atomic::AtomicU64::new(now)))
        }
    }

    impl ScrapeClock for ManualClock {
        fn now_ms(&self) -> u64 {
            self.0.load(std::sync::atomic::Ordering::SeqCst)
        }
    }

    fn door() -> Arc<JavDbDoor> {
        Arc::new(JavDbDoor::new(ManualClock::new(0)))
    }

    fn official_cover() -> OfficialCover {
        OfficialCover::new(door())
    }

    fn jpeg_bytes(width: u32, height: u32, pixels: &[u8]) -> Vec<u8> {
        let mut bytes = Vec::new();
        image::codecs::jpeg::JpegEncoder::new(&mut bytes)
            .encode(pixels, width, height, image::ExtendedColorType::L8)
            .unwrap();
        bytes
    }

    fn marked_strip_jpeg(width: u32, height: u32) -> Vec<u8> {
        let template = mark::template_strip();
        let mut pixels = vec![30_u8; (width * height) as usize];
        let top = height as usize - mark::STRIP_TOP_ABOVE;
        for y in 0..mark::STRIP_HEIGHT {
            for x in 0..mark::STRIP_WIDTH {
                let mark = template[y * mark::STRIP_WIDTH + x];
                if mark > 0 {
                    let px = mark::STRIP_X + x;
                    let py = top + y;
                    pixels[py * width as usize + px] = 210;
                }
            }
        }
        jpeg_bytes(width, height, &pixels)
    }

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
            official_cover()
                .image(&Redirect, "https://c0.jdbstatic.com/covers/x.jpg")
                .await
                .unwrap_err(),
            DomainError::InvalidInput
        );
    }

    struct StaticImage {
        site: Site,
        url: &'static str,
        bytes: Vec<u8>,
    }
    impl ScrapeHttp for StaticImage {
        fn send(&self, request: HttpRequest) -> LibraryFuture<'_, HttpResponse> {
            assert_eq!(request.site, self.site);
            assert_eq!(request.url, self.url);
            let bytes = self.bytes.clone();
            Box::pin(async move {
                Ok(HttpResponse {
                    status: 200,
                    body: bytes,
                    location: None,
                })
            })
        }
    }

    struct NoRequests;
    impl ScrapeHttp for NoRequests {
        fn send(&self, _: HttpRequest) -> LibraryFuture<'_, HttpResponse> {
            panic!("a closed JavDB door must not send a request");
        }
    }

    #[tokio::test]
    async fn lc45_write_image_takes_site_from_address_and_repeats_mark_test() {
        let url = "https://c0.jdbstatic.com/covers/zy/ZY5eq.jpg";
        let clean = jpeg_bytes(800, 100, &[120; 800 * 100]);
        let http = StaticImage {
            site: Site::JavDb,
            url,
            bytes: clean.clone(),
        };
        assert_eq!(
            official_cover().image(&http, url).await.unwrap(),
            clean,
            "a clean JavDB cover is fetched as Site::JavDb and accepted"
        );

        let marked = marked_strip_jpeg(800, 100);
        let http = StaticImage {
            site: Site::JavDb,
            url,
            bytes: marked,
        };
        assert_eq!(
            official_cover().image(&http, url).await.unwrap_err(),
            DomainError::SourceUnreadable,
            "the mark test runs again on the bytes to upload"
        );

        let guard = door();
        guard.close();
        let resolver = OfficialCover::new(guard);
        assert_eq!(
            resolver.image(&NoRequests, url).await.unwrap_err(),
            DomainError::SourceUnreadable,
            "a closed door counts as no cover without a request"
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
    async fn dmm_placeholder_redirects_allow_the_next_cover_probe() {
        struct Replay(Mutex<std::collections::VecDeque<(&'static str, HttpResponse)>>);
        impl ScrapeHttp for Replay {
            fn send(&self, request: HttpRequest) -> LibraryFuture<'_, HttpResponse> {
                let (suffix, response) = self.0.lock().unwrap().pop_front().unwrap();
                assert!(request.url.ends_with(suffix));
                assert!(request.no_redirect);
                Box::pin(async move { Ok(response) })
            }
        }
        let mut jpeg = Vec::new();
        image::codecs::jpeg::JpegEncoder::new(&mut jpeg)
            .encode(&[90; 160 * 100], 160, 100, image::ExtendedColorType::L8)
            .unwrap();
        let reference = thumbnail(&jpeg).unwrap();
        let redirect = |location: &str| HttpResponse {
            status: 302,
            body: Vec::new(),
            location: Some(location.into()),
        };
        let replay = Replay(Mutex::new(
            [
                (
                    "/xyz00123pl.jpg",
                    redirect("https://pics.dmm.co.jp/now_printing.jpg"),
                ),
                (
                    "/1xyz00123pl.jpg",
                    redirect("https://pics.dmm.com/mono/noimage/movie/adult_pl.jpg"),
                ),
                (
                    "/xyz123pl.jpg",
                    HttpResponse {
                        status: 200,
                        body: jpeg,
                        location: None,
                    },
                ),
            ]
            .into(),
        ));
        let result = official_cover()
            .probe_dmm_fallback(&replay, "XYZ-123", &reference, None)
            .await
            .unwrap()
            .unwrap();
        assert!(result.1.ends_with("/xyz123pl.jpg"));
        assert!(replay.0.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn dmm_302_circuit_breaker_and_probe_cap() {
        let geo = Arc::new(GeoRedirect(Mutex::new(0)));
        let cover = official_cover();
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
        let miss_cover = official_cover();
        assert!(
            miss_cover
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
