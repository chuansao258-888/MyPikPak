//! SCRX R8: uncensored factory covers are the factory's own image. Unlike the
//! DMM probe, there is no reverse lookup — only https host allow-listing, a
//! decodable JPEG and a minimum size. Censored candidates fall through to the
//! existing DMM probe.
use crate::{dmm_cover::OfficialCover, http::allowed, javdb::door::JavDbDoor};
use mypikpak_core::library::{LibraryStore, ports::*};
use mypikpak_domain::{error::DomainError, library::*};
use std::sync::Arc;

const OFFICIAL: [Site; 8] = [
    Site::OnePondo,
    Site::TenMusume,
    Site::Pacopacomama,
    Site::Carib,
    Site::TokyoHot,
    Site::Fc2,
    Site::CaribPr,
    Site::H4610,
];

fn official_source(kind: ScrapeSourceKind) -> bool {
    matches!(
        kind,
        ScrapeSourceKind::OnePondo
            | ScrapeSourceKind::TenMusume
            | ScrapeSourceKind::Pacopacomama
            | ScrapeSourceKind::Carib
            | ScrapeSourceKind::TokyoHot
            | ScrapeSourceKind::Fc2
            | ScrapeSourceKind::CaribPr
            | ScrapeSourceKind::H4610
    )
}

fn official_site(url: &str) -> Option<Site> {
    OFFICIAL.into_iter().find(|site| allowed(*site, url))
}

/// A cover is usable when it decodes as JPEG at ≥ 400×225 (R8).
fn acceptable(bytes: &[u8]) -> bool {
    crate::image_decode::decode_jpeg(
        bytes,
        mypikpak_domain::limits::SCRAPE_IMAGE_MAX_SIDE,
        mypikpak_domain::limits::SCRAPE_IMAGE_MAX_ALLOC_BYTES,
    )
    .is_some_and(|img| img.width() >= 400 && img.height() >= 225)
}

/// A missing or unusable picture is `SourceUnreadable`; a refusal or a server
/// error is not, so that a write can ask for it again.
async fn fetch(http: &dyn ScrapeHttp, site: Site, url: &str) -> Result<Vec<u8>, DomainError> {
    let response = http
        .send(HttpRequest {
            site,
            url: url.into(),
            json: None,
            no_redirect: true,
            retry: true,
            max_bytes: None,
        })
        .await?;
    crate::http::photo_status(response.status)?;
    if !acceptable(&response.body) {
        return Err(DomainError::SourceUnreadable);
    }
    Ok(response.body)
}

pub struct OfficialSiteCover {
    inner: OfficialCover,
}

impl OfficialSiteCover {
    pub fn new(door: Arc<JavDbDoor>) -> Self {
        Self {
            inner: OfficialCover::new(door),
        }
    }
}

/// Validate and (on success) keep the factory's own cover; on any failure drop
/// it so the write step skips the cover. Censored candidates never reach here.
/// R5-4: only a missing or unusable picture is "no cover"; every other failure
/// is "did not answer".
async fn resolve_official(
    http: &dyn ScrapeHttp,
    c: &mut ScrapeCandidate,
) -> Result<(), DomainError> {
    let url = std::mem::take(&mut c.metadata.fanart);
    // CRX-5: a failed cover fetch rejects the cover only, never the
    // candidate's preview.
    c.cover = match official_site(&url) {
        Some(site) => match fetch(http, site, &url).await {
            Ok(_) => CoverSource::OfficialSite,
            Err(DomainError::SourceUnreadable) => CoverSource::NoOfficialCover,
            Err(_) => CoverSource::CoverUnreachable,
        },
        None => CoverSource::NoOfficialCover,
    };
    if c.cover == CoverSource::OfficialSite {
        c.metadata.fanart = url;
    }
    Ok(())
}

impl CoverResolver for OfficialSiteCover {
    fn begin_run(&self) {
        self.inner.begin_run();
    }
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
            fetch(http, site, url).await
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::javdb::{door::JavDbDoor, mark};
    use image::ImageEncoder;
    use mypikpak_core::library::{SCRAPE_DMM_FALLBACK_PROBES, cover::cid, ports::ScrapeClock};
    use std::sync::atomic::{AtomicU64, Ordering};

    struct ManualClock(AtomicU64);

    impl ManualClock {
        fn new(now: u64) -> Arc<Self> {
            Arc::new(Self(AtomicU64::new(now)))
        }
    }

    impl ScrapeClock for ManualClock {
        fn now_ms(&self) -> u64 {
            self.0.load(Ordering::SeqCst)
        }
    }

    fn cover_door() -> Arc<JavDbDoor> {
        Arc::new(JavDbDoor::new(ManualClock::new(1_000_000)))
    }

    fn resolver() -> OfficialSiteCover {
        OfficialSiteCover::new(cover_door())
    }

    type Respond = Box<dyn Fn(&str, Site) -> (u16, Vec<u8>) + Send + Sync>;

    struct Routes {
        requests: std::sync::Mutex<Vec<HttpRequest>>,
        respond: Respond,
    }

    impl Routes {
        fn new(respond: impl Fn(&str, Site) -> (u16, Vec<u8>) + Send + Sync + 'static) -> Self {
            Self {
                requests: std::sync::Mutex::new(Vec::new()),
                respond: Box::new(respond),
            }
        }
    }

    impl ScrapeHttp for Routes {
        fn send(&self, request: HttpRequest) -> LibraryFuture<'_, HttpResponse> {
            self.requests.lock().unwrap().push(request.clone());
            let (status, body) = (self.respond)(&request.url, request.site);
            Box::pin(async move {
                Ok(HttpResponse {
                    status,
                    body,
                    location: None,
                })
            })
        }
    }

    struct PanicHttp;
    impl ScrapeHttp for PanicHttp {
        fn send(&self, _: HttpRequest) -> LibraryFuture<'_, HttpResponse> {
            panic!("this cover must not send a request");
        }
    }

    fn luma_jpeg(width: u32, height: u32, pixels: &[u8]) -> Vec<u8> {
        let mut bytes = Vec::new();
        image::codecs::jpeg::JpegEncoder::new(&mut bytes)
            .write_image(pixels, width, height, image::ExtendedColorType::L8)
            .unwrap();
        bytes
    }

    fn clean_cover() -> Vec<u8> {
        luma_jpeg(800, 538, &[128; 800 * 538])
    }

    fn marked_cover() -> Vec<u8> {
        let mut pixels = vec![60_u8; 800 * 538];
        let template = mark::template_strip();
        let top = 538 - mark::STRIP_TOP_ABOVE;
        for y in 0..mark::STRIP_HEIGHT {
            for x in 0..mark::STRIP_WIDTH {
                if template[y * mark::STRIP_WIDTH + x] > 0 {
                    pixels[(top + y) * 800 + mark::STRIP_X + x] = 220;
                }
            }
        }
        luma_jpeg(800, 538, &pixels)
    }

    fn javdb_cover_url() -> &'static str {
        "https://c0.jdbstatic.com/covers/zy/ZY5eq.jpg"
    }

    fn javdb_candidate() -> ScrapeCandidate {
        ScrapeCandidate {
            candidate_id: "ZY5eq".into(),
            source: ScrapeSourceKind::JavDb,
            cover: CoverSource::NoOfficialCover,
            metadata: NfoMetadata {
                code: "SSIS-001".into(),
                landscape: javdb_cover_url().into(),
                ..Default::default()
            },
            diff: ScrapeDiff::default(),
        }
    }

    struct Jpeg {
        site: Site,
        bytes: Vec<u8>,
    }
    impl ScrapeHttp for Jpeg {
        fn send(&self, r: HttpRequest) -> LibraryFuture<'_, HttpResponse> {
            assert_eq!(r.site, self.site);
            let body = self.bytes.clone();
            Box::pin(async move {
                Ok(HttpResponse {
                    status: 200,
                    body,
                    location: None,
                })
            })
        }
    }

    struct NoHttp;
    impl ScrapeHttp for NoHttp {
        fn send(&self, _: HttpRequest) -> LibraryFuture<'_, HttpResponse> {
            Box::pin(async { Err(DomainError::NetworkFailed) })
        }
    }

    /// The censored branch stops before any store call in these tests; this
    /// double only satisfies `CoverResolver::resolve`'s signature.
    struct NoStore;
    impl LibraryStore for NoStore {
        fn main_video(&self, _: &str, _: &str) -> Result<Option<MainVideo>, DomainError> {
            unimplemented!()
        }
        fn subtitle_enqueue(&self, _: &str, _: &str, _: i64) -> Result<(), DomainError> {
            unimplemented!()
        }
        fn subtitle_reset_running(&self, _: &str) -> Result<(), DomainError> {
            unimplemented!()
        }
        fn subtitle_claim_next(&self, _: &str) -> Result<Option<SubtitleJob>, DomainError> {
            unimplemented!()
        }
        fn subtitle_set(
            &self,
            _: &str,
            _: &str,
            _: &SubtitleJobUpdate<'_>,
            _: i64,
        ) -> Result<(), DomainError> {
            unimplemented!()
        }
        fn subtitle_fail_quota(
            &self,
            _: &str,
            _: &str,
            _: &str,
            _: i64,
        ) -> Result<Vec<SubtitleJob>, DomainError> {
            unimplemented!()
        }
        fn subtitle_jobs(&self, _: &str, _: &[String]) -> Result<Vec<SubtitleJob>, DomainError> {
            unimplemented!()
        }
        fn now_ms(&self) -> i64 {
            0
        }
        fn roots(&self, _: &str) -> Result<Vec<LibraryRoot>, DomainError> {
            unimplemented!()
        }
        fn import_roots(
            &self,
            _: &str,
            _: &[String],
            _: i64,
        ) -> Result<(usize, usize, usize), DomainError> {
            unimplemented!()
        }
        fn remove_root(&self, _: &str, _: &str) -> Result<(), DomainError> {
            unimplemented!()
        }
        fn roots_contains(&self, _: &str, _: &[String]) -> Result<Vec<String>, DomainError> {
            unimplemented!()
        }
        fn merge_count(&self, _: &str, _: &[String]) -> Result<u32, DomainError> {
            unimplemented!()
        }
        fn works_page(
            &self,
            _: &str,
            _: &FacetFilter,
            _: WorkSort,
            _: Option<&str>,
            _: u32,
        ) -> Result<WorksPage, DomainError> {
            unimplemented!()
        }
        fn facets(
            &self,
            _: &str,
            _: &FacetFilter,
            _: &str,
            _: Option<&str>,
            _: u32,
        ) -> Result<Vec<FacetValue>, DomainError> {
            unimplemented!()
        }
        fn entities_page(
            &self,
            _: &str,
            _: &str,
            _: EntitySort,
            _: Option<&str>,
            _: Option<&str>,
            _: u32,
        ) -> Result<EntityPage, DomainError> {
            unimplemented!()
        }
        fn work_detail(&self, _: &str, _: &str) -> Result<WorkDetail, DomainError> {
            unimplemented!()
        }
        fn work_details(&self, _: &str, _: &[String]) -> Result<Vec<WorkDetail>, DomainError> {
            unimplemented!()
        }
        fn tags_edit(
            &self,
            _: &str,
            _: &[String],
            _: &[String],
            _: &[i64],
            _: i64,
        ) -> Result<TagEditResult, DomainError> {
            unimplemented!()
        }
        fn tag_rename(
            &self,
            _: &str,
            _: i64,
            _: &str,
            _: bool,
            _: i64,
        ) -> Result<TagRenameResult, DomainError> {
            unimplemented!()
        }
        fn tag_delete(&self, _: &str, _: i64, _: i64) -> Result<TagDeleteResult, DomainError> {
            unimplemented!()
        }
        fn set_manual_code(
            &self,
            _: &str,
            _: &str,
            _: Option<&str>,
            _: i64,
        ) -> Result<(), DomainError> {
            unimplemented!()
        }
        fn sync_now(&self, _: &str) -> Result<SyncStats, DomainError> {
            unimplemented!()
        }
        fn upsert_write_op(&self, _: &str, _: &WriteOp) -> Result<(), DomainError> {
            unimplemented!()
        }
        fn get_write_op(&self, _: &str, _: &str) -> Result<Option<WriteOp>, DomainError> {
            unimplemented!()
        }
        fn list_incomplete(&self, _: &str) -> Result<Vec<WriteOp>, DomainError> {
            unimplemented!()
        }
        fn delete_write_op(&self, _: &str, _: &str) -> Result<(), DomainError> {
            unimplemented!()
        }
        fn get_dmm_prefix(&self, _: &str) -> Result<Option<String>, DomainError> {
            Ok(None)
        }
        fn put_dmm_prefix(&self, _: &str, _: &str, _: i64) -> Result<(), DomainError> {
            Ok(())
        }
        fn list_removed_values(
            &self,
            _: &str,
            _: &str,
        ) -> Result<Vec<(String, String)>, DomainError> {
            unimplemented!()
        }
        fn add_removed_value(
            &self,
            _: &str,
            _: &str,
            _: &str,
            _: &str,
            _: i64,
        ) -> Result<(), DomainError> {
            unimplemented!()
        }
        fn remove_removed_value(
            &self,
            _: &str,
            _: &str,
            _: &str,
            _: &str,
        ) -> Result<(), DomainError> {
            unimplemented!()
        }
        fn find_actor_avatar(&self, _: &str, _: &str) -> Result<Option<String>, DomainError> {
            unimplemented!()
        }
        fn set_actor_avatar(&self, _: &str, _: &str, _: &str) -> Result<(), DomainError> {
            unimplemented!()
        }
        fn write_target(&self, _: &str, _: &str) -> Result<(String, Option<String>), DomainError> {
            unimplemented!()
        }
        fn work_metadata(&self, _: &str, _: &str) -> Result<NfoMetadata, DomainError> {
            unimplemented!()
        }
        fn cover_hints(&self, _: &str, _: &str) -> Result<CoverHints, DomainError> {
            unimplemented!()
        }
        fn work_code_kind(&self, _: &str, _: &str) -> Result<Option<String>, DomainError> {
            unimplemented!()
        }
        fn commit_work_metadata(&self, _: &str, _: &WriteOp) -> Result<(), DomainError> {
            unimplemented!()
        }
        fn update_nfo_import(
            &self,
            _: &str,
            _: &NfoItem,
            _: Option<&NfoMetadata>,
        ) -> Result<(), DomainError> {
            unimplemented!()
        }
        fn pending_nfos(&self, _: &str) -> Result<Vec<NfoItem>, DomainError> {
            unimplemented!()
        }
        fn missing_photo_actors(
            &self,
            _: &str,
            _: i64,
            _: u32,
        ) -> Result<Vec<MissingPhotoActor>, DomainError> {
            unimplemented!()
        }
        fn missing_photo_count(&self, _: &str, _: i64) -> Result<u64, DomainError> {
            unimplemented!()
        }
        fn photo_work_codes(&self, _: &str, _: &[i64]) -> Result<Vec<PhotoWorkCode>, DomainError> {
            unimplemented!()
        }
        fn save_actor_photo(
            &self,
            _: &str,
            _: &str,
            _: &str,
            _: i64,
            _: u64,
            _: Option<&[u8]>,
        ) -> Result<(), DomainError> {
            unimplemented!()
        }
        fn actor_photo(&self, _: &str, _: &str) -> Result<Option<Vec<u8>>, DomainError> {
            unimplemented!()
        }
        fn actor_photos(&self, _: &str, _: &[i64]) -> Result<Vec<ActorPhotoRow>, DomainError> {
            unimplemented!()
        }
        fn actor_photo_refs(&self, _: &str, _: &[i64]) -> Result<Vec<ActorPhotoRef>, DomainError> {
            unimplemented!()
        }
        fn prune_actor_photos(&self, _: &str) -> Result<(), DomainError> {
            unimplemented!()
        }
    }

    fn jpeg(width: u32, height: u32) -> Vec<u8> {
        let mut bytes = Vec::new();
        let image = image::RgbImage::from_pixel(width, height, image::Rgb([10, 20, 30]));
        image::codecs::jpeg::JpegEncoder::new(&mut bytes)
            .write_image(
                image.as_raw(),
                width,
                height,
                image::ExtendedColorType::Rgb8,
            )
            .unwrap();
        bytes
    }

    fn candidate_with(source: ScrapeSourceKind, fanart: &str) -> ScrapeCandidate {
        ScrapeCandidate {
            candidate_id: "010121_001".into(),
            source,
            metadata: NfoMetadata {
                code: "SSIS-001".into(),
                fanart: fanart.into(),
                ..Default::default()
            },
            cover: CoverSource::OfficialSite,
            diff: ScrapeDiff::default(),
        }
    }

    fn candidate(fanart: &str) -> ScrapeCandidate {
        candidate_with(ScrapeSourceKind::OnePondo, fanart)
    }

    #[tokio::test]
    async fn official_site_cover_accepts_d2pass_thumb() {
        let http = Jpeg {
            site: Site::OnePondo,
            bytes: jpeg(400, 225),
        };
        let url = "https://www.1pondo.tv/moviepages/010121_001/images/str.jpg";
        let mut c = candidate(url);
        resolve_official(&http, &mut c).await.unwrap();
        assert_eq!(c.cover, CoverSource::OfficialSite);
        assert_eq!(c.metadata.fanart, url);
    }

    #[tokio::test]
    async fn lc22_official_cover_lookup_and_validation_replay() {
        struct Replay(std::sync::Mutex<std::collections::VecDeque<(&'static str, Vec<u8>)>>);
        impl ScrapeHttp for Replay {
            fn send(&self, request: HttpRequest) -> LibraryFuture<'_, HttpResponse> {
                let (url, body) = self.0.lock().unwrap().pop_front().unwrap();
                assert_eq!(request.url, url);
                Box::pin(async move {
                    Ok(HttpResponse {
                        status: 200,
                        body,
                        location: None,
                    })
                })
            }
        }
        use crate::uncensored::{carib::Carib, tokyohot::TokyoHot};
        const CARIB_COVER: &str =
            "https://www.caribbeancom.com/moviepages/010101-001/images/l_l.jpg";
        const TOKYO_COVER: &str = "https://my.cdn.tokyo-hot.com/media/n1000/jacket/n1000.jpg";
        let http = Replay(std::sync::Mutex::new(
            [
                (
                    "https://www.caribbeancom.com/moviepages/010101-001/index.html",
                    br#"<h1 itemprop="name">Sample</h1><script>"/images/l_l.jpg"</script>"#
                        .to_vec(),
                ),
                (CARIB_COVER, jpeg(960, 540)),
                (
                    "https://www.tokyo-hot.com/product/?q=n1000",
                    br#"<a href="/product/n1000/">Sample</a>"#.to_vec(),
                ),
                (
                    "https://www.tokyo-hot.com/product/n1000/?lang=ja",
                    br#"<h2>Sample</h2>
            <a href="https://my.cdn.tokyo-hot.com/media/n1000/vcap/sample/640x480_small.jpg"></a>
            <a href="https://my.cdn.tokyo-hot.com/media/n1001/jacket/n1001.jpg"></a>
            <a href="https://my.cdn.tokyo-hot.com/media/n1000/jacket/n1000.jpg"></a>"#
                        .to_vec(),
                ),
                (TOKYO_COVER, jpeg(400, 225)),
            ]
            .into(),
        ));
        for (source, code, url) in [
            (&Carib as &dyn ScrapeSource, "010101_001", CARIB_COVER),
            (&TokyoHot as &dyn ScrapeSource, "N1000", TOKYO_COVER),
        ] {
            let mut hit = source.lookup(&http, code).await.unwrap().remove(0);
            resolve_official(&http, &mut hit).await.unwrap();
            assert_eq!(hit.cover, CoverSource::OfficialSite);
            assert_eq!(hit.metadata.fanart, url);
        }
        assert!(http.0.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn official_site_cover_rejects_other_hosts() {
        let mut c = candidate("https://evil.example/moviepages/010121_001/images/str.jpg");
        resolve_official(&NoHttp, &mut c).await.unwrap();
        assert_eq!(c.cover, CoverSource::NoOfficialCover);
        assert!(c.metadata.fanart.is_empty());
    }

    #[tokio::test]
    async fn official_site_cover_rejects_non_jpeg() {
        let http = Jpeg {
            site: Site::OnePondo,
            bytes: b"not a jpeg".to_vec(),
        };
        let mut c = candidate("https://www.1pondo.tv/moviepages/010121_001/images/str.jpg");
        resolve_official(&http, &mut c).await.unwrap();
        assert_eq!(c.cover, CoverSource::NoOfficialCover);
        assert!(c.metadata.fanart.is_empty());
    }

    #[tokio::test]
    async fn official_site_cover_rejects_undersized_220x124() {
        let http = Jpeg {
            site: Site::TokyoHot,
            bytes: jpeg(220, 124),
        };
        let mut c = candidate_with(
            ScrapeSourceKind::TokyoHot,
            "https://my.cdn.tokyo-hot.com/media/n1500/list_image/20200923104836/220x124_default.jpg",
        );
        resolve_official(&http, &mut c).await.unwrap();
        assert_eq!(c.cover, CoverSource::NoOfficialCover);
        assert!(c.metadata.fanart.is_empty());
    }

    #[tokio::test]
    async fn censored_candidate_still_uses_dmm_probe_official_does_not() {
        // A DMM candidate keeps an official-shaped fanart URL, but it must be
        // resolved by the DMM probe: with an empty landscape that probe stops
        // before any request, clearing the URL and returning Ok. The official
        // path would instead fetch and fail against `NoHttp`.
        assert!(!official_source(ScrapeSourceKind::Dmm));
        for source in [
            ScrapeSourceKind::Fc2,
            ScrapeSourceKind::CaribPr,
            ScrapeSourceKind::H4610,
        ] {
            assert!(official_source(source), "{source:?}");
        }
        assert_eq!(
            official_site("https://storage17.contents.fc2.com/cover/sample.jpg"),
            Some(Site::Fc2)
        );
        assert_eq!(
            official_site("https://www.caribbeancompr.com/moviepages/010121_001/images/l_l.jpg"),
            Some(Site::CaribPr)
        );
        assert_eq!(
            official_site("https://www.c0930.com/moviepages/ki220101/images/movie.jpg"),
            Some(Site::H4610)
        );
        let mut c = candidate_with(
            ScrapeSourceKind::Dmm,
            "https://www.caribbeancom.com/moviepages/010121-001/images/l_l.jpg",
        );
        resolver().resolve(&NoHttp, &NoStore, &mut c).await.unwrap();
        assert_eq!(c.cover, CoverSource::NoOfficialCover);
        assert!(c.metadata.fanart.is_empty());

        // An official candidate never reaches the DMM probe: the double only
        // answers `Site::OnePondo`, so any JavDb reference fetch would panic.
        let http = Jpeg {
            site: Site::OnePondo,
            bytes: jpeg(400, 225),
        };
        let mut c = candidate_with(
            ScrapeSourceKind::OnePondo,
            "https://www.1pondo.tv/moviepages/010121_001/images/str.jpg",
        );
        c.metadata.landscape = "https://c.javdb.com/cover.jpg".into();
        resolver().resolve(&http, &NoStore, &mut c).await.unwrap();
        assert_eq!(c.cover, CoverSource::OfficialSite);
        assert!(c.metadata.fanart.contains("1pondo.tv/moviepages"));
    }

    #[tokio::test]
    async fn official_site_cover_fetch_failure_drops_cover() {
        let url = "https://www.1pondo.tv/moviepages/010121_001/images/str.jpg";
        let mut c = candidate(url);
        resolve_official(&NoHttp, &mut c).await.unwrap();
        assert_eq!(c.cover, CoverSource::CoverUnreachable);
        assert!(c.metadata.fanart.is_empty());
        for (status, want) in [
            (404, CoverSource::NoOfficialCover),
            (200, CoverSource::NoOfficialCover),
            (302, CoverSource::CoverUnreachable),
            (403, CoverSource::CoverUnreachable),
            (503, CoverSource::CoverUnreachable),
        ] {
            let http = Routes::new(move |_, _| (status, Vec::new()));
            let mut c = candidate(url);
            resolve_official(&http, &mut c).await.unwrap();
            assert_eq!(c.cover, want, "status {status}");
            assert!(c.metadata.fanart.is_empty());
        }
    }

    #[tokio::test]
    async fn official_site_cover_image_validates_jpeg_and_size() {
        let url = "https://www.1pondo.tv/moviepages/010121_001/images/str.jpg";
        let resolver = resolver();
        let bytes = jpeg(400, 225);
        let http = Jpeg {
            site: Site::OnePondo,
            bytes: bytes.clone(),
        };
        assert_eq!(resolver.image(&http, url).await.unwrap(), bytes);

        let http = Jpeg {
            site: Site::OnePondo,
            bytes: b"not a jpeg".to_vec(),
        };
        assert_eq!(
            resolver.image(&http, url).await.unwrap_err(),
            DomainError::SourceUnreadable
        );

        let http = Jpeg {
            site: Site::OnePondo,
            bytes: jpeg(399, 225),
        };
        assert_eq!(
            resolver.image(&http, url).await.unwrap_err(),
            DomainError::SourceUnreadable
        );

        let http = Jpeg {
            site: Site::OnePondo,
            bytes: jpeg(400, 225),
        };
        assert_eq!(
            resolver
                .image(
                    &http,
                    "https://www.1pondo.tv/moviepages/010121_001/images/str.png"
                )
                .await
                .unwrap_err(),
            DomainError::InvalidInput
        );
    }

    #[tokio::test]
    async fn official_site_cover_image_tells_a_missing_picture_from_a_refusal() {
        for (status, expected) in [
            (404, DomainError::SourceUnreadable),
            (302, DomainError::ScrapeSourceUnavailable),
            (403, DomainError::ScrapeSourceUnavailable),
            (429, DomainError::ScrapeSourceUnavailable),
            (503, DomainError::NetworkFailed),
        ] {
            let http = Routes::new(move |_, _| (status, Vec::new()));
            let error = resolver()
                .image(
                    &http,
                    "https://www.1pondo.tv/moviepages/010121_001/images/str.jpg",
                )
                .await
                .unwrap_err();
            assert_eq!(error, expected, "status {status}");
        }
    }

    #[tokio::test]
    async fn aph_r6_a_cover_on_the_javdb_site_is_never_asked_for() {
        let mut hit = javdb_candidate();
        hit.metadata.landscape = "https://javdb.com/covers/zy/ZY5eq.jpg".into();
        resolver()
            .resolve(&PanicHttp, &NoStore, &mut hit)
            .await
            .unwrap();
        assert_eq!(hit.cover, CoverSource::NoOfficialCover);
        assert!(hit.metadata.fanart.is_empty());
    }

    #[tokio::test]
    async fn official_site_cover_image_rejects_non_official_host() {
        let resolver = resolver();
        let err = resolver
            .image(
                &NoHttp,
                "https://evil.example/moviepages/010121_001/images/str.jpg",
            )
            .await
            .unwrap_err();
        assert_eq!(err, DomainError::InvalidInput);
    }

    #[tokio::test]
    async fn lc45_official_cover_always_wins() {
        let mut official = ScrapeCandidate {
            candidate_id: "dmm".into(),
            source: ScrapeSourceKind::Dmm,
            cover: CoverSource::DmmOfficialHd,
            metadata: NfoMetadata {
                code: "SSIS-001".into(),
                fanart:
                    "https://awsimgsrc.dmm.co.jp/pics_dig/digital/video/ssis00001/ssis00001pl.jpg"
                        .into(),
                landscape: javdb_cover_url().into(),
                ..Default::default()
            },
            diff: ScrapeDiff::default(),
        };
        resolver()
            .resolve(&PanicHttp, &NoStore, &mut official)
            .await
            .unwrap();
        assert_eq!(official.cover, CoverSource::DmmOfficialHd);
        assert!(official.metadata.fanart.ends_with("ssis00001pl.jpg"));

        // The official DMM probe also beats a clean JavDB cover.
        let reference = clean_cover();
        let http = Routes::new(move |url, _| {
            if url.starts_with("https://c0.jdbstatic.com/") || url.contains("pics.dmm.co.jp") {
                (200, reference.clone())
            } else {
                (404, Vec::new())
            }
        });
        let mut hit = javdb_candidate();
        resolver().resolve(&http, &NoStore, &mut hit).await.unwrap();
        assert_eq!(hit.cover, CoverSource::DmmProbed);
        assert!(hit.metadata.fanart.contains("pics.dmm.co.jp"));
    }

    #[tokio::test]
    async fn lc45_clean_javdb_cover_is_second_source() {
        let reference = clean_cover();
        let http = Routes::new(move |url, _| {
            if url == javdb_cover_url() {
                (200, reference.clone())
            } else {
                (404, Vec::new())
            }
        });
        let mut hit = javdb_candidate();
        resolver().resolve(&http, &NoStore, &mut hit).await.unwrap();
        assert_eq!(hit.cover, CoverSource::JavDbClean);
        assert_eq!(hit.metadata.fanart, javdb_cover_url());
    }

    #[tokio::test]
    async fn cov2_e_a_marked_javdb_cover_is_the_last_source() {
        let reference = marked_cover();
        let http = Routes::new(move |url, _| {
            if url == javdb_cover_url() {
                (200, reference.clone())
            } else {
                (404, Vec::new())
            }
        });
        let mut hit = javdb_candidate();
        resolver().resolve(&http, &NoStore, &mut hit).await.unwrap();
        assert_eq!(hit.cover, CoverSource::JavDbMarked);
        assert_eq!(hit.metadata.fanart, javdb_cover_url());
        // A label outside the tables asks what it asked before, and no maker.
        let urls: Vec<String> = http
            .requests
            .lock()
            .unwrap()
            .iter()
            .map(|r| r.url.clone())
            .collect();
        let probes = cid::candidates("SSIS-001", None)
            .into_iter()
            .map(|(_, url)| url)
            .take(SCRAPE_DMM_FALLBACK_PROBES);
        let expected: Vec<String> = std::iter::once(javdb_cover_url().to_owned())
            .chain(probes)
            .collect();
        assert_eq!(urls, expected);
    }

    const MAKER_COVER: &str =
        "https://www.knights-visual.com/wp-content/uploads/2020/01/kv-179-00.jpg";
    const MAKER_WORK: &str = "https://www.knights-visual.com/works/series/kv-179/";

    fn kv_candidate() -> ScrapeCandidate {
        let mut hit = javdb_candidate();
        hit.metadata.code = "KV-179".into();
        hit
    }

    fn maker_page() -> String {
        format!(
            r#"<h1 class="entry-title">x</h1><a href="{MAKER_COVER}"><img src="x.jpg"></a>
            <div class="kvp_goods_info_table"><table><tr><td class="label">商品番号</td>
            <td class="data">KV-179</td></tr></table></div>"#
        )
    }

    /// JavDB gives `reference`, DMM has nothing, the maker answers `maker`.
    fn kv_routes(reference: (u16, Vec<u8>), maker: u16) -> Routes {
        Routes::new(move |url, site| match site {
            Site::JavDb => reference.clone(),
            Site::KnightsVisual if url.contains("/?s=") => (
                maker,
                format!(r#"<a href="{MAKER_WORK}">x</a>"#).into_bytes(),
            ),
            Site::KnightsVisual if url == MAKER_WORK => (maker, maker_page().into_bytes()),
            Site::KnightsVisual => (maker, clean_cover()),
            _ => (404, Vec::new()),
        })
    }

    fn requests_to(http: &Routes, site: Site) -> usize {
        let requests = http.requests.lock().unwrap();
        requests.iter().filter(|r| r.site == site).count()
    }

    #[tokio::test]
    async fn src_m1_g_the_maker_comes_before_any_javdb_cover() {
        for reference in [clean_cover(), marked_cover()] {
            let http = kv_routes((200, reference), 200);
            let mut hit = kv_candidate();
            resolver().resolve(&http, &NoStore, &mut hit).await.unwrap();
            assert_eq!(hit.cover, CoverSource::OfficialSite);
            assert_eq!(hit.metadata.fanart, MAKER_COVER);
            assert_eq!(requests_to(&http, Site::KnightsVisual), 3);
            assert_eq!(requests_to(&http, Site::JavDb), 0, "no picture of JavDB");
        }

        // A work without any JavDB picture still has its maker.
        let http = kv_routes((404, Vec::new()), 200);
        let mut hit = kv_candidate();
        hit.metadata.landscape.clear();
        resolver().resolve(&http, &NoStore, &mut hit).await.unwrap();
        assert_eq!(hit.cover, CoverSource::OfficialSite);
    }

    #[tokio::test]
    async fn cov2_d_a_refusing_maker_leaves_the_javdb_cover() {
        for status in [403, 429, 503] {
            for (reference, want) in [
                (clean_cover(), CoverSource::JavDbClean),
                (marked_cover(), CoverSource::JavDbMarked),
            ] {
                let http = kv_routes((200, reference), status);
                let mut hit = kv_candidate();
                resolver().resolve(&http, &NoStore, &mut hit).await.unwrap();
                assert_eq!(hit.cover, want, "status {status}");
                assert_eq!(hit.metadata.fanart, javdb_cover_url());
                assert_eq!(requests_to(&http, Site::KnightsVisual), 1);
            }
        }
    }

    /// The hit that the data of the maker gives: its jacket is known.
    fn maker_candidate() -> ScrapeCandidate {
        let mut hit = candidate_with(ScrapeSourceKind::KnightsVisual, MAKER_COVER);
        hit.metadata.code = "KV-179".into();
        hit
    }

    #[tokio::test]
    async fn src_m1_b_the_jacket_of_a_maker_hit_takes_one_request() {
        let http = kv_routes((200, clean_cover()), 200);
        let mut hit = maker_candidate();
        // JavDB has filled the empty fields of the hit.
        hit.metadata.landscape = javdb_cover_url().into();
        resolver().resolve(&http, &NoStore, &mut hit).await.unwrap();
        assert_eq!(hit.cover, CoverSource::OfficialSite);
        assert_eq!(hit.metadata.fanart, MAKER_COVER);
        assert!(hit.metadata.landscape.is_empty());
        assert_eq!(http.requests.lock().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn src_m1_g_a_refused_jacket_leaves_javdb_or_is_unreachable() {
        for (maker, javdb, want) in [
            (503, 200, CoverSource::JavDbClean),
            (503, 404, CoverSource::CoverUnreachable),
            (404, 404, CoverSource::NoOfficialCover),
            (404, 403, CoverSource::CoverUnreachable),
        ] {
            let http = kv_routes((javdb, clean_cover()), maker);
            let mut hit = maker_candidate();
            hit.metadata.landscape = javdb_cover_url().into();
            resolver().resolve(&http, &NoStore, &mut hit).await.unwrap();
            assert_eq!(hit.cover, want, "maker {maker}, JavDB {javdb}");
        }
    }

    /// Answers like the routes, but never a request that the function names.
    struct Stuck(Routes, fn(&HttpRequest) -> bool);
    impl Stuck {
        /// The maker is silent, JavDB gives `reference`, the others have nothing.
        fn maker(reference: Vec<u8>) -> Self {
            Self(kv_routes((200, reference), 200), |r| {
                r.site == Site::KnightsVisual
            })
        }
    }
    impl ScrapeHttp for Stuck {
        fn send(&self, request: HttpRequest) -> LibraryFuture<'_, HttpResponse> {
            if (self.1)(&request) {
                self.0.requests.lock().unwrap().push(request);
                return Box::pin(std::future::pending());
            }
            self.0.send(request)
        }
    }

    /// Only the time of the whole cover ends here, as for a work that is late.
    struct LateWork(Stuck);
    impl ScrapeHttp for LateWork {
        fn send(&self, request: HttpRequest) -> LibraryFuture<'_, HttpResponse> {
            self.0.send(request)
        }
        fn ready(&self, site: Site) -> LibraryFuture<'_, ()> {
            self.0.ready(site)
        }
        fn step<'a>(&'a self, _: StepTime, work: LibraryFuture<'a, ()>) -> LibraryFuture<'a, ()> {
            work
        }
    }

    #[tokio::test(start_paused = true)]
    async fn src_m1_r6_5_a_cut_before_the_javdb_picture_reads_as_unreachable() {
        let http = LateWork(Stuck::maker(clean_cover()));
        for (landscape, want) in [
            (javdb_cover_url(), CoverSource::CoverUnreachable),
            ("https://javdb.com/v/ZY5eq", CoverSource::NoOfficialCover),
            ("", CoverSource::NoOfficialCover),
        ] {
            let mut hit = kv_candidate();
            hit.metadata.landscape = landscape.into();
            resolver().resolve(&http, &NoStore, &mut hit).await.unwrap();
            assert_eq!(hit.cover, want, "{landscape}");
            assert!(hit.metadata.fanart.is_empty());
        }
        assert_eq!(requests_to(&http.0.0, Site::JavDb), 0);
    }

    #[tokio::test(start_paused = true)]
    async fn src_m1_r6_7_a_named_jacket_that_does_not_come_is_unreachable() {
        let picture: fn(&HttpRequest) -> bool = |r| r.url == MAKER_COVER;
        let page: fn(&HttpRequest) -> bool = |r| r.url == MAKER_WORK;
        for (silent, want) in [
            (picture, CoverSource::CoverUnreachable),
            (page, CoverSource::NoOfficialCover),
        ] {
            let stuck = || Stuck(kv_routes((404, Vec::new()), 200), silent);
            // The end of the maker's step, then the end of the whole cover.
            let ends: [Box<dyn ScrapeHttp>; 2] = [Box::new(stuck()), Box::new(LateWork(stuck()))];
            for http in &ends {
                let mut hit = kv_candidate();
                hit.metadata.landscape.clear();
                resolver()
                    .resolve(http.as_ref(), &NoStore, &mut hit)
                    .await
                    .unwrap();
                assert_eq!(hit.cover, want);
                assert!(hit.metadata.fanart.is_empty());
            }
        }
    }

    #[tokio::test(start_paused = true)]
    async fn src_m1_r6_9_time_spent_in_the_probes_keeps_the_javdb_cover() {
        for (code, site) in [("ABP-123", Site::Mgstage), ("SSIS-001", Site::Dmm)] {
            let silent: fn(&HttpRequest) -> bool = |r| r.site != Site::JavDb;
            let http = Stuck(kv_routes((200, clean_cover()), 200), silent);
            let mut hit = javdb_candidate();
            hit.metadata.code = code.into();
            resolver().resolve(&http, &NoStore, &mut hit).await.unwrap();
            let requests = http.0.requests.lock().unwrap();
            let sites: Vec<Site> = requests.iter().map(|r| r.site).collect();
            assert_eq!(sites, [Site::JavDb, site]);
            assert_eq!(hit.cover, CoverSource::JavDbClean);
            assert_eq!(hit.metadata.fanart, javdb_cover_url());
        }
    }

    /// The picture of JavDB comes 2.4 s after it was asked for.
    struct SlowPicture(Stuck);
    impl ScrapeHttp for SlowPicture {
        fn send(&self, request: HttpRequest) -> LibraryFuture<'_, HttpResponse> {
            let slow = request.site == Site::JavDb;
            let answer = self.0.send(request);
            Box::pin(async move {
                if slow {
                    tokio::time::sleep(std::time::Duration::from_millis(2_400)).await;
                }
                answer.await
            })
        }
        fn ready(&self, site: Site) -> LibraryFuture<'_, ()> {
            self.0.ready(site)
        }
    }

    #[tokio::test(start_paused = true)]
    async fn src_m1_r6_10_a_silent_maker_leaves_javdb_two_and_a_half_seconds() {
        let mut hit = kv_candidate();
        let http = SlowPicture(Stuck::maker(clean_cover()));
        resolver().resolve(&http, &NoStore, &mut hit).await.unwrap();
        assert_eq!(hit.cover, CoverSource::JavDbClean);
        assert_eq!(hit.metadata.fanart, javdb_cover_url());
    }

    #[tokio::test(start_paused = true)]
    async fn src_m1_h_a_slow_maker_leaves_the_javdb_cover() {
        for (reference, want) in [
            (clean_cover(), CoverSource::JavDbClean),
            (marked_cover(), CoverSource::JavDbMarked),
        ] {
            let mut hit = kv_candidate();
            resolver()
                .resolve(&Stuck::maker(reference), &NoStore, &mut hit)
                .await
                .unwrap();
            assert_eq!(hit.cover, want);
            assert_eq!(hit.metadata.fanart, javdb_cover_url());
        }
        // A silent maker that has named its jacket, and no JavDB: "did not answer".
        let mut hit = maker_candidate();
        resolver()
            .resolve(&Stuck::maker(clean_cover()), &NoStore, &mut hit)
            .await
            .unwrap();
        assert_eq!(hit.cover, CoverSource::CoverUnreachable);
        assert!(hit.metadata.fanart.is_empty());
    }

    #[tokio::test]
    async fn cov2_f_a_refused_picture_is_told_apart_from_a_missing_one() {
        for (status, want) in [
            (404, CoverSource::NoOfficialCover),
            (403, CoverSource::CoverUnreachable),
            (429, CoverSource::CoverUnreachable),
            (503, CoverSource::CoverUnreachable),
        ] {
            let http = kv_routes((status, Vec::new()), 404);
            let mut hit = kv_candidate();
            resolver().resolve(&http, &NoStore, &mut hit).await.unwrap();
            assert_eq!(hit.cover, want, "status {status}");
            assert!(hit.metadata.fanart.is_empty());
        }
        // No answer at all: the work goes on, and the maker is still asked.
        let mut hit = kv_candidate();
        resolver()
            .resolve(&NoHttp, &NoStore, &mut hit)
            .await
            .unwrap();
        assert_eq!(hit.cover, CoverSource::CoverUnreachable);
        let http = kv_routes((403, Vec::new()), 200);
        let mut hit = kv_candidate();
        resolver().resolve(&http, &NoStore, &mut hit).await.unwrap();
        assert_eq!(hit.cover, CoverSource::OfficialSite);
        assert!(!CoverSource::CoverUnreachable.has_picture());
        assert!(!CoverSource::NoOfficialCover.has_picture());
        assert!(CoverSource::JavDbMarked.has_picture());
    }

    #[tokio::test]
    async fn cov2_d_a_failing_mgstage_or_dmm_probe_is_a_miss() {
        struct Failing(Vec<u8>, std::sync::Mutex<Vec<Site>>);
        impl ScrapeHttp for Failing {
            fn send(&self, r: HttpRequest) -> LibraryFuture<'_, HttpResponse> {
                self.1.lock().unwrap().push(r.site);
                let body = self.0.clone();
                Box::pin(async move {
                    match r.site {
                        Site::JavDb => Ok(HttpResponse {
                            status: 200,
                            body,
                            location: None,
                        }),
                        _ => Err(DomainError::NetworkFailed),
                    }
                })
            }
        }
        let http = Failing(clean_cover(), Default::default());
        let mut hit = javdb_candidate();
        hit.metadata.code = "ABP-123".into();
        resolver().resolve(&http, &NoStore, &mut hit).await.unwrap();
        assert_eq!(hit.cover, CoverSource::JavDbClean);
        assert_eq!(hit.metadata.fanart, javdb_cover_url());
        let sites = http.1.lock().unwrap();
        assert_eq!(sites[..2], [Site::JavDb, Site::Mgstage]);
        assert_eq!(sites.len(), 2 + SCRAPE_DMM_FALLBACK_PROBES);
    }

    #[tokio::test]
    async fn cov2_c_a_label_with_a_maker_asks_dmm_for_its_own_id_only() {
        let http = kv_routes((200, marked_cover()), 404);
        let mut hit = kv_candidate();
        resolver().resolve(&http, &NoStore, &mut hit).await.unwrap();
        let requests = http.requests.lock().unwrap();
        let dmm: Vec<&str> = requests
            .iter()
            .filter(|r| r.site == Site::Dmm)
            .map(|r| r.url.as_str())
            .collect();
        assert_eq!(dmm.len(), 2, "{dmm:?}");
        assert!(dmm.iter().all(|url| url.contains("/h_955kv")), "{dmm:?}");
    }

    #[tokio::test]
    async fn lc45_closed_javdb_door_means_no_javdb_cover_but_official_probes_run() {
        let door = cover_door();
        door.close();
        let resolver = OfficialSiteCover::new(door);
        let routes = Routes::new(|_, _| (404, Vec::new()));
        let mut hit = javdb_candidate();
        resolver.resolve(&routes, &NoStore, &mut hit).await.unwrap();
        assert_eq!(hit.cover, CoverSource::NoOfficialCover);
        assert!(hit.metadata.fanart.is_empty());
        assert!(
            routes
                .requests
                .lock()
                .unwrap()
                .iter()
                .all(|r| !r.url.starts_with("https://javdb.com/")),
            "no javdb.com request while the door is closed"
        );

        // F-06: the official cover probe is not affected by a closed JavDB door.
        let door = cover_door();
        door.close();
        let resolver = OfficialSiteCover::new(door);
        let mut official = javdb_candidate();
        official.metadata.code = "SIRO-1000".into();
        let http = Routes::new(|_, _| (200, clean_cover()));
        resolver
            .resolve(&http, &NoStore, &mut official)
            .await
            .unwrap();
        assert_eq!(official.cover, CoverSource::MgstageOfficial);
        assert_eq!(official.metadata.fanart, cid::mgstage("SIRO-1000").unwrap());
    }

    #[tokio::test]
    async fn lc45_f15_cover_download_tells_a_missing_picture_from_a_refusal() {
        for (status, expected) in [
            (404, DomainError::SourceUnreadable),
            (302, DomainError::ScrapeSourceUnavailable),
            (403, DomainError::ScrapeSourceUnavailable),
            (429, DomainError::ScrapeSourceUnavailable),
            (503, DomainError::NetworkFailed),
        ] {
            let http = Routes::new(move |_, _| (status, Vec::new()));
            let error = OfficialCover::new(cover_door())
                .image(&http, javdb_cover_url())
                .await
                .unwrap_err();
            assert_eq!(error, expected, "status {status}");
        }
    }

    #[tokio::test]
    async fn lc45_picture_host_refusal_does_not_close_the_javdb_door() {
        let door = cover_door();
        let cover = OfficialCover::new(door.clone());
        let http = Routes::new(|_, _| (403, Vec::new()));
        assert_eq!(
            cover.image(&http, javdb_cover_url()).await.unwrap_err(),
            DomainError::ScrapeSourceUnavailable
        );
        assert!(
            !door.is_closed(),
            "a picture-host refusal must not close the javdb.com door"
        );

        let door = cover_door();
        let resolver = OfficialSiteCover::new(door.clone());
        let mut hit = javdb_candidate();
        let http = Routes::new(|_, _| (403, Vec::new()));
        resolver.resolve(&http, &NoStore, &mut hit).await.unwrap();
        assert_eq!(hit.cover, CoverSource::CoverUnreachable);
        assert!(
            !door.is_closed(),
            "a CDN 403 during resolve must not close the javdb.com door"
        );
    }
}
