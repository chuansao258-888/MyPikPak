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
    Ok(
        (crate::http::status_outcome(response.status) == crate::http::ScrapeStatus::Ok)
            .then_some(response.body),
    )
}

pub struct OfficialSiteCover {
    inner: OfficialCover,
}
impl Default for OfficialSiteCover {
    fn default() -> Self {
        Self {
            inner: OfficialCover::default(),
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
    if let Some(site) = official_site(&url) {
        // CRX-5: a failed cover fetch rejects the cover only, never the
        // candidate's preview.
        let bytes = fetch(http, site, &url).await.unwrap_or(None);
        accepted = bytes.is_some_and(|bytes| acceptable(&bytes));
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
        fn subtitle_next_pending(&self, _: &str) -> Result<Option<SubtitleJob>, DomainError> {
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
        fn subtitle_jobs(&self, _: &str, _: &[String]) -> Result<Vec<SubtitleJob>, DomainError> {
            unimplemented!()
        }
        fn now_ms(&self) -> i64 {
            unimplemented!()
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
            unimplemented!()
        }
        fn put_dmm_prefix(&self, _: &str, _: &str, _: i64) -> Result<(), DomainError> {
            unimplemented!()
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
        let mut c = candidate_with(
            ScrapeSourceKind::Dmm,
            "https://www.caribbeancom.com/moviepages/010121-001/images/l_l.jpg",
        );
        OfficialSiteCover::default()
            .resolve(&NoHttp, &NoStore, &mut c)
            .await
            .unwrap();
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
        OfficialSiteCover::default()
            .resolve(&http, &NoStore, &mut c)
            .await
            .unwrap();
        assert_eq!(c.cover, CoverSource::OfficialSite);
        assert!(c.metadata.fanart.contains("1pondo.tv/moviepages"));
    }

    #[tokio::test]
    async fn official_site_cover_fetch_failure_drops_cover() {
        let url = "https://www.1pondo.tv/moviepages/010121_001/images/str.jpg";
        let mut c = candidate(url);
        resolve_official(&NoHttp, &mut c).await.unwrap();
        assert_eq!(c.cover, CoverSource::NoOfficialCover);
        assert!(c.metadata.fanart.is_empty());
    }

    #[tokio::test]
    async fn official_site_cover_image_validates_jpeg_and_size() {
        let url = "https://www.1pondo.tv/moviepages/010121_001/images/str.jpg";
        let resolver = OfficialSiteCover::default();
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
    async fn official_site_cover_image_rejects_non_official_host() {
        let resolver = OfficialSiteCover::default();
        let err = resolver
            .image(
                &NoHttp,
                "https://evil.example/moviepages/010121_001/images/str.jpg",
            )
            .await
            .unwrap_err();
        assert_eq!(err, DomainError::InvalidInput);
    }
}
