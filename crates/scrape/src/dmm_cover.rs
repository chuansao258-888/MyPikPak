use crate::{
    http::{ScrapeStatus, allowed, is_redirect_status, photo_status, status_outcome},
    javdb::{door::JavDbDoor, mark},
    maker,
};
use image::imageops::FilterType;
use mypikpak_core::library::{
    LibraryStore, SCRAPE_DMM_FALLBACK_PROBES,
    cover::{cid, verify},
    ports::*,
};
use mypikpak_domain::{error::DomainError, library::*, limits};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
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
        // COV-2 d: the site of a maker is asked once.
        retry: site != Site::KnightsVisual,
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
    // COV-2 d / R5-5: a probe that ends in an error is a miss; only an own
    // wrong address stays an error.
    let r = match send_probe(http, site, url).await {
        Ok(r) => r,
        Err(DomainError::InvalidInput) => return Err(DomainError::InvalidInput),
        Err(_) => return Ok(ProbeOutcome::Miss),
    };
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

fn is_pics_dmm_jacket(url: &str) -> bool {
    allowed(Site::Dmm, url)
        && reqwest::Url::parse(url).is_ok_and(|parsed| parsed.host_str() == Some("pics.dmm.co.jp"))
}

async fn resolve_javlibrary_jacket(
    http: &dyn ScrapeHttp,
    metadata: &mut NfoMetadata,
    cover: &mut CoverSource,
    url: &str,
) -> Result<bool, DomainError> {
    if !is_pics_dmm_jacket(url) {
        return Err(DomainError::InvalidInput);
    }
    let response = match http
        .send(HttpRequest {
            site: Site::Dmm,
            url: url.into(),
            json: None,
            no_redirect: true,
            retry: false,
            max_bytes: None,
        })
        .await
    {
        Ok(response) => response,
        Err(DomainError::InvalidInput) => return Err(DomainError::InvalidInput),
        Err(_) => return Ok(false),
    };
    if photo_status(response.status).is_err() || thumbnail(&response.body).is_none() {
        return Ok(false);
    }
    metadata.fanart = url.into();
    *cover = CoverSource::DmmProbed;
    Ok(true)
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
        // COV-2 b: the id of the table is asked like a learned one.
        let table = cid::label_prefix(code);
        // R5-6: a label with a maker shares the cover budget with the maker.
        let cap = if maker::has_maker(code) {
            0
        } else {
            SCRAPE_DMM_FALLBACK_PROBES
        };
        let mut fallback_probes = 0_usize;
        for (prefix, url) in cid::candidates(code, learned) {
            let prefix_known = [learned, table].contains(&Some(prefix.as_str()));
            if !prefix_known {
                if fallback_probes >= cap {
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
        let known = std::mem::take(&mut m.fanart);
        c.cover = CoverSource::NoOfficialCover;
        let Some((label, _)) = cid::parts(&m.code) else {
            return Ok(());
        };
        let javlibrary_jacket =
            c.source == ScrapeSourceKind::JavLibrary && is_pics_dmm_jacket(&reference);
        let javlibrary_other = c.source == ScrapeSourceKind::JavLibrary
            && !reference.is_empty()
            && !crate::javdb::is_cover_url(&reference);
        // Covers lie on the picture host; an address on the site itself is none.
        let picture_named =
            !javlibrary_other && !reference.is_empty() && !crate::javdb::is_site_page(&reference);
        // SRC-M1 g: the maker comes before JavDB, whose picture is asked for only
        // without one. `nothing` is what the work has when no source has a cover.
        let mut nothing = CoverSource::NoOfficialCover;
        if maker::has_maker(&m.code) {
            // The end of the time of the work or of the cover drops this function,
            // so `cover` always says what a cut at this point means (R6-5, R6-7).
            if picture_named {
                c.cover = CoverSource::CoverUnreachable;
            }
            let mut jacket = None;
            let mut answer = Err(DomainError::NetworkFailed);
            let cover = &mut c.cover;
            http.step(
                StepTime::Leaves(limits::SCRAPE_JAVDB_PICTURE_LEAVES_MS),
                http.step(
                    StepTime::Share(limits::SCRAPE_MAKER_COVER_SHARE_MS),
                    Box::pin(async {
                        jacket = maker::jacket(http, &m.code, &known).await;
                        if let Some(url) = &jacket {
                            *cover = CoverSource::CoverUnreachable;
                            answer = maker::usable(http, url).await;
                        }
                        Ok(())
                    }),
                ),
            )
            .await?;
            nothing = match (jacket, answer) {
                (Some(url), Ok(())) => {
                    c.cover = CoverSource::OfficialSite;
                    m.fanart = url;
                    return Ok(());
                }
                (None, _) | (_, Err(DomainError::SourceUnreadable)) => CoverSource::NoOfficialCover,
                (Some(_), Err(_)) => CoverSource::CoverUnreachable,
            };
            c.cover = nothing;
        }
        if javlibrary_jacket && resolve_javlibrary_jacket(http, m, &mut c.cover, &reference).await?
        {
            return Ok(());
        }
        let mut gray = None;
        if picture_named {
            // COV-2 f: set before the wait, so that a spent budget also reads as
            // "did not answer".
            c.cover = CoverSource::CoverUnreachable;
            match send_probe(http, Site::JavDb, &reference)
                .await
                .and_then(|r| photo_status(r.status).map(|()| r.body))
            {
                Ok(bytes) => {
                    c.cover = nothing;
                    if !label.starts_with("fc2") && label != "heyzo" {
                        gray = thumbnail(&bytes);
                    }
                    // COV-2 e: the JavDB cover is the fallback from here on, so a
                    // spent budget keeps it. A closed door counts as no JavDB cover.
                    if crate::javdb::is_cover_url(&reference) {
                        let readable = crate::image_decode::decode_jpeg(
                            &bytes,
                            mypikpak_domain::limits::SCRAPE_IMAGE_MAX_SIDE,
                            mypikpak_domain::limits::SCRAPE_IMAGE_MAX_ALLOC_BYTES,
                        )
                        .is_some();
                        if self.door.is_closed() || !readable {
                            c.cover = CoverSource::CoverUnreachable;
                        } else {
                            c.cover = if mark::jpeg_is_marked(&bytes) {
                                CoverSource::JavDbMarked
                            } else {
                                CoverSource::JavDbClean
                            };
                            m.fanart.clone_from(&reference);
                        }
                    }
                }
                Err(DomainError::InvalidInput) => return Err(DomainError::InvalidInput),
                // Only a picture that is not there is "no cover".
                Err(DomainError::SourceUnreadable) => c.cover = nothing,
                Err(_) => {}
            }
        }
        // An official cover, probed from the JavDB reference, wins over the JavDB
        // cover, with or without a mark.
        if let Some(gray) = gray {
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
        // SRC-M1 d: the stations may have used most of the time; the end of it
        // costs the cover, never the hit.
        let work = http.cover_budget(Box::pin(self.resolve_cover(http, store, c)));
        http.step(StepTime::Leaves(0), work)
    }
    fn begin_run(&self) {
        self.dmm_image_tripped.store(false, Ordering::SeqCst);
    }
    fn image<'a>(&'a self, http: &'a dyn ScrapeHttp, url: &'a str) -> LibraryFuture<'a, Vec<u8>> {
        Box::pin(async move {
            // LC-45: take the site from the address. COV-2 g: which cover may be
            // used was decided in `resolve_cover`; no second mark test here.
            let site = if allowed(Site::Mgstage, url) {
                Site::Mgstage
            } else if allowed(Site::Dmm, url) {
                Site::Dmm
            } else if crate::javdb::is_cover_url(url) {
                Site::JavDb
            } else if maker::is_picture(url) {
                Site::KnightsVisual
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
    async fn cov2_g_write_image_takes_site_from_address_without_a_second_mark_test() {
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
            bytes: marked.clone(),
        };
        assert_eq!(
            official_cover().image(&http, url).await.unwrap(),
            marked,
            "resolve_cover has chosen the marked cover; it is written"
        );

        let maker = "https://www.knights-visual.com/wp-content/uploads/2020/01/kv-179.jpg";
        let http = StaticImage {
            site: Site::KnightsVisual,
            url: maker,
            bytes: clean.clone(),
        };
        assert_eq!(official_cover().image(&http, maker).await.unwrap(), clean);
        let jacket = "https://www.knights-visual.com/wp-content/uploads/2020/01/kv-179-00.jpg";
        let http = StaticImage {
            site: Site::KnightsVisual,
            url: jacket,
            bytes: clean.clone(),
        };
        assert_eq!(
            official_cover().image(&http, jacket).await.unwrap(),
            clean,
            "SRC-M1 b: the write after a restart takes the whole jacket"
        );
        for url in [
            "https://www.knights-visual.com/wp-content/uploads/2020/01/kv-179-01.jpg",
            "https://www.knights-visual.com/?s=kv-179.jpg",
            "https://evil.example/wp-content/uploads/2020/01/kv-179.jpg",
        ] {
            assert_eq!(
                official_cover().image(&NoRequests, url).await.unwrap_err(),
                DomainError::InvalidInput
            );
        }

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
    async fn cov2_b_the_table_prefix_uses_up_no_fallback_probe() {
        let miss = MissingImages(Mutex::new(vec![]));
        assert!(
            official_cover()
                .probe_dmm_fallback(&miss, "DV-1234", &[1], None)
                .await
                .unwrap()
                .is_none()
        );
        let urls = miss.0.lock().unwrap();
        assert_eq!(urls.len(), 2 + SCRAPE_DMM_FALLBACK_PROBES);
        assert!(urls[0].ends_with("/53dv01234pl.jpg"));
        assert!(urls[1].ends_with("/53dv1234pl.jpg"));
    }

    #[test]
    fn cov2_b_dmm_ids_with_a_number_in_front_are_the_work() {
        use crate::dmm::graphql;
        for (code, id) in [("DV-1234", "53dv01234"), ("KV-179", "h_955kv00179")] {
            let answer = serde_json::json!({"data":{"a0":{"id":id,"makerContentId":code}}});
            assert_eq!(graphql::known_hits(&answer, code, 1).unwrap(), [id]);
            let detail = serde_json::json!({"data":{"ppvContent":
                {"id":id,"title":"t","makerContentId":code}}});
            let hit = graphql::parse(&detail, code).unwrap().unwrap();
            assert_eq!(
                (hit.candidate_id.as_str(), hit.metadata.code.as_str()),
                (id, code)
            );
        }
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

    struct OneCover {
        status: u16,
        body: Vec<u8>,
        location: Option<String>,
        requests: Mutex<Vec<HttpRequest>>,
    }

    impl OneCover {
        fn new(status: u16, body: Vec<u8>, location: Option<&str>) -> Self {
            Self {
                status,
                body,
                location: location.map(str::to_owned),
                requests: Mutex::new(Vec::new()),
            }
        }
    }

    impl ScrapeHttp for OneCover {
        fn send(&self, request: HttpRequest) -> LibraryFuture<'_, HttpResponse> {
            self.requests.lock().unwrap().push(request);
            let status = self.status;
            let body = self.body.clone();
            let location = self.location.clone();
            Box::pin(async move {
                Ok(HttpResponse {
                    status,
                    body,
                    location,
                })
            })
        }
    }

    fn javlibrary_candidate(jacket: &str) -> ScrapeCandidate {
        ScrapeCandidate {
            candidate_id: "javkv116".into(),
            source: ScrapeSourceKind::JavLibrary,
            metadata: NfoMetadata {
                code: "KV-116".into(),
                landscape: jacket.into(),
                ..Default::default()
            },
            cover: CoverSource::NoOfficialCover,
            diff: ScrapeDiff::default(),
        }
    }

    #[tokio::test]
    async fn sbr_r7_the_jacket_of_dmm_is_the_cover() {
        let url = "https://pics.dmm.co.jp/mono/movie/adult/118kv116/118kv116pl.jpg";
        let http = OneCover::new(200, jpeg_bytes(160, 100, &[90; 160 * 100]), None);
        let mut candidate = javlibrary_candidate(url);
        assert!(
            resolve_javlibrary_jacket(&http, &mut candidate.metadata, &mut candidate.cover, url,)
                .await
                .unwrap()
        );
        assert_eq!(candidate.cover, CoverSource::DmmProbed);
        assert_eq!(candidate.metadata.fanart, url);
        let requests = http.requests.lock().unwrap();
        assert_eq!(requests.len(), 1);
        assert_eq!(requests[0].site, Site::Dmm);
        assert_eq!(requests[0].url, url);
        assert!(requests[0].no_redirect && !requests[0].retry && requests[0].json.is_none());
    }

    #[tokio::test]
    async fn sbr_r7_a_refused_jacket_is_no_cover() {
        let url = "https://pics.dmm.co.jp/mono/movie/adult/118kv116/118kv116pl.jpg";
        for (status, body, location) in [
            (
                302,
                Vec::new(),
                Some("https://pics.dmm.co.jp/now_printing.jpg"),
            ),
            (200, jpeg_bytes(159, 100, &[90; 159 * 100]), None),
            (200, jpeg_bytes(160, 99, &[90; 160 * 99]), None),
            (404, Vec::new(), None),
        ] {
            let http = OneCover::new(status, body, location);
            let mut candidate = javlibrary_candidate(url);
            assert!(
                !resolve_javlibrary_jacket(
                    &http,
                    &mut candidate.metadata,
                    &mut candidate.cover,
                    url,
                )
                .await
                .unwrap()
            );
            assert_eq!(candidate.cover, CoverSource::NoOfficialCover);
            assert!(candidate.metadata.fanart.is_empty());
            assert_eq!(http.requests.lock().unwrap().len(), 1, "status {status}");
        }
    }
}
