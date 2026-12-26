pub(crate) mod organize;
use super::AppState;
use crate::platform::{scrape_staging::Staging, token::confirmation_token};
use mypikpak_core::sync::lock;
use mypikpak_core::{
    drive::DriveService,
    library::{
        PreviewQueue,
        photos::PhotoJobs,
        ports::*,
        scrape::{
            queue::{ScrapeRouter, Sources},
            throttle::{Diagnostics, ThrottledHttp},
        },
        subtitle::{
            PickedSubtitle, PresignedUrl, SubtitlePorts, SubtitleQuery, SubtitleSourcePort,
        },
        write::WritePorts,
    },
    playback::PlaybackRemote,
    transfers::{TransferService, UploadInput, ports::SourceGrants},
    trash::TrashService,
};
use mypikpak_domain::{
    drive::*,
    error::DomainError,
    library::{UploadOutcome, WriteProgressEvent},
    limits::SUBTITLE_MAX_BYTES,
    transfers::SourceGrantId,
};
use mypikpak_scrape::{
    dmm::Dmm,
    javdb::{
        JavDb,
        door::{DoorHttp, JavDbDoor},
    },
    official_cover::OfficialSiteCover,
    subtitle::{subtitlecat, xunlei},
    uncensored::{
        carib::Carib,
        d2pass::{OnePondo, Pacopacomama, TenMusume},
        tokyohot::TokyoHot,
    },
};
use std::{path::Path, sync::Arc, time::Duration};
use tokio::sync::mpsc::UnboundedSender;

struct ScrapeDiagnostics;

fn redirect_route(request_url: &str, location: Option<&str>) -> Option<(String, &'static str)> {
    let url = tauri::Url::parse(request_url).ok()?.join(location?).ok()?;
    let host = url.host_str()?.to_owned();
    // A first segment can itself be an ID. Log known route names only.
    let route = match url.path_segments()?.next()? {
        "v" => "v",
        "search" => "search",
        "service" => "service",
        "login" => "login",
        "users" => "users",
        "auth" => "auth",
        "cdn-cgi" => "cdn-cgi",
        "digital" => "digital",
        "mono" => "mono",
        "moviepages" => "moviepages",
        "product" => "product",
        "media" => "media",
        _ => "-",
    };
    Some((host, route))
}

impl Diagnostics for ScrapeDiagnostics {
    fn record(&self, site: Site, status: u16, elapsed: Duration) {
        let site = format!("{site:?}");
        let status = status.to_string();
        crate::platform::diag::log_event(
            crate::platform::diag::LogLevel::Debug,
            "library",
            &crate::platform::diag::DiagEvent {
                op: "library.scrape",
                code: "ok",
                elapsed_ms: Some(elapsed.as_millis() as u64),
                fields: &[("site", &site), ("status", &status)],
            },
        );
    }

    fn redirect(&self, site: Site, request_url: &str, location: Option<&str>) {
        let site = format!("{site:?}");
        let (host, route) = redirect_route(request_url, location).unwrap_or_default();
        crate::platform::diag::log_event(
            crate::platform::diag::LogLevel::Debug,
            "library",
            &crate::platform::diag::DiagEvent {
                op: "library.scrape",
                code: "redirect",
                elapsed_ms: None,
                fields: &[("site", &site), ("host", &host), ("path", route)],
            },
        );
    }
}

#[cfg(test)]
#[test]
fn scrape_redirect_diagnostic_omits_ids_credentials_and_query() {
    let request = "https://example.invalid/v/item123";
    assert_eq!(
        redirect_route(request, Some("//user:pass@localhost/login/item123?token=x")),
        Some(("localhost".into(), "login"))
    );
    assert_eq!(
        redirect_route(request, Some("/item123")),
        Some(("example.invalid".into(), "-"))
    );
}
/// One shared production path for the real scrape client: one JavDB door,
/// the preview queue, the actor-photo sources and the link preview source.
pub(super) fn install_production_scrape(
    state: &mut AppState,
    data_dir: &Path,
    scrape: &Arc<mypikpak_scrape::http::ReqwestScrapeHttp>,
) {
    let door = Arc::new(JavDbDoor::reporting(
        Arc::new(crate::platform::clock::MonotonicClock::new()),
        |reason| {
            crate::platform::diag::log_event(
                crate::platform::diag::LogLevel::Warn,
                "library",
                &crate::platform::diag::DiagEvent {
                    op: "library.javdb_door",
                    code: "closed",
                    elapsed_ms: None,
                    fields: &[("reason", reason)],
                },
            );
        },
    ));
    let queue = production_queue(scrape.clone(), door.clone());
    let http: Arc<dyn ScrapeHttp> = queue.http.clone();
    let photos: Arc<dyn PhotoSources> =
        Arc::new(mypikpak_scrape::photos::ScrapePhotoSources::new(http, door));
    state.install_scrape(data_dir, queue, photos);
    state.install_link_preview(link_preview_source(scrape));
}

pub(super) fn production_queue(
    http: Arc<dyn ScrapeHttp>,
    door: Arc<JavDbDoor>,
) -> Arc<PreviewQueue> {
    // R9: the router dispatches censored → DMM and each uncensored factory to
    // its official source, falling back to JavDB; `queue` keeps one fallback.
    let router = ScrapeRouter {
        dmm: Arc::new(Dmm),
        javdb: Arc::new(JavDb::new(door.clone())),
        one_pondo: Arc::new(OnePondo),
        ten_musume: Arc::new(TenMusume),
        pacopacomama: Arc::new(Pacopacomama),
        carib: Arc::new(Carib),
        tokyo_hot: Arc::new(TokyoHot),
    };
    queue(http, Arc::new(router), None, door)
}
/// CLD-PV (R1/R11): the whatslink adapter rides the same proxy-aware scrape
/// client as the library scrapers.
pub(super) fn link_preview_source(
    http: &Arc<mypikpak_scrape::http::ReqwestScrapeHttp>,
) -> Arc<dyn mypikpak_core::cloud::LinkPreviewSource> {
    Arc::new(mypikpak_scrape::whatslink::WhatsLinkPreview::new(
        http.clone(),
    ))
}
pub(super) fn queue(
    http: Arc<dyn ScrapeHttp>,
    primary: Arc<dyn ScrapeSource>,
    fallback: Option<Arc<dyn ScrapeSource>>,
    door: Arc<JavDbDoor>,
) -> Arc<PreviewQueue> {
    // APH-R6: below the throttle, a request that waited sees a door that closed.
    let guarded = Arc::new(DoorHttp::new(http, door.clone()));
    Arc::new(PreviewQueue {
        sources: Sources {
            primary,
            fallback,
            covers: Arc::new(OfficialSiteCover::new(door)),
        },
        http: Arc::new(ThrottledHttp::new(guarded, Arc::new(ScrapeDiagnostics))),
    })
}

pub(crate) struct ScrapeRuntime {
    pub queue: Arc<PreviewQueue>,
    cloud: Arc<Cloud>,
}
impl ScrapeRuntime {
    pub fn ports(&self, events: UnboundedSender<WriteProgressEvent>) -> WritePorts {
        WritePorts {
            staging: self.cloud.staging.clone(),
            cloud: self.cloud.clone(),
            queue: self.queue.clone(),
            events,
        }
    }
    pub(crate) fn http(&self) -> Arc<dyn ScrapeHttp> {
        self.queue.http.clone() as Arc<dyn ScrapeHttp>
    }
    pub(crate) fn subtitle_cloud(&self) -> (Arc<dyn CloudWritePort>, Arc<dyn StagingPort>) {
        let cloud = self.cloud.clone() as Arc<dyn CloudWritePort>;
        let staging = self.cloud.staging.clone() as Arc<dyn StagingPort>;
        (cloud, staging)
    }
}

/// SCRX R5: the server subtitle source. The presigned link stays inside this
/// struct; only the downloaded bytes leave through `SubtitleSourcePort`.
struct ServerSubtitle {
    remote: Arc<dyn PlaybackRemote>,
    links: Arc<dyn crate::platform::server_subtitle::SubtitleLinkReader>,
}

pub(crate) struct SubtitleSources {
    http: Arc<dyn ScrapeHttp>,
    server: Option<ServerSubtitle>,
}

impl SubtitleSources {
    async fn server_pick(
        &self,
        query: &SubtitleQuery<'_>,
    ) -> Result<Option<PickedSubtitle>, DomainError> {
        let (Some(server), Some(gcid), Some(duration)) = (
            self.server.as_ref(),
            query.content_hash.filter(|gcid| !gcid.is_empty()),
            query.duration_ms.filter(|duration| *duration > 0),
        ) else {
            return Ok(None);
        };
        let matches = server
            .remote
            .server_subtitles(query.account, gcid, query.video_name, duration)
            .await?;
        let allowed = |ext: &str| matches!(ext, "srt" | "ass" | "ssa" | "vtt");
        let Some(found) = matches
            .into_iter()
            .find(|found| allowed(&found.ext.to_ascii_lowercase()))
        else {
            return Ok(None);
        };
        let url = PresignedUrl::new(found.url.clone());
        let bytes = server.links.read(url.as_str(), SUBTITLE_MAX_BYTES).await?;
        if bytes.is_empty() || bytes.len() > SUBTITLE_MAX_BYTES {
            return Ok(None);
        }
        let lang = mypikpak_core::library::subtitle::pick::detect_language(&bytes);
        Ok(Some(PickedSubtitle {
            source: "server".into(),
            lang: lang.into(),
            ext: found.ext.to_ascii_lowercase(),
            bytes,
        }))
    }
}

impl SubtitleSourcePort for SubtitleSources {
    fn find<'a>(&'a self, query: SubtitleQuery<'a>) -> LibraryFuture<'a, Option<PickedSubtitle>> {
        Box::pin(async move {
            let server = self.server_pick(&query).await;
            if matches!(server, Ok(Some(_))) {
                return server;
            }
            // LC-62: a source that fails does not end the search. Its error
            // comes back only without a hit, so that the job tries again.
            let first = xunlei::find(self.http.as_ref(), query.code, query.duration_ms).await;
            if matches!(first, Ok(Some(_))) {
                return first;
            }
            let second = subtitlecat::find(self.http.as_ref(), query.code).await;
            if matches!(second, Ok(Some(_))) {
                return second;
            }
            server.and(first).and(second)
        })
    }
}
impl AppState {
    pub(super) fn install_scrape(
        &mut self,
        dir: &Path,
        queue: Arc<PreviewQueue>,
        photos: Arc<dyn PhotoSources>,
    ) {
        if let Some(service) = &self.library {
            service.attach_photo_jobs(Arc::new(PhotoJobs::new(photos)));
        }
        let staging = Arc::new(Staging {
            root: dir.join(super::setup::STAGING_DIR).join("library"),
            sources: self.upload_sources.clone(),
        });
        self.scrape = Some(ScrapeRuntime {
            queue,
            cloud: Arc::new(Cloud {
                staging,
                drive: self.drive.clone(),
                trash: self.trash.clone(),
                transfer: self.transfer.clone(),
            }),
        });
    }
    pub(crate) fn cancel_stale_preview(&self, active: Option<&str>) {
        let mut slot = lock(&self.preview_job);
        if slot
            .as_ref()
            .is_some_and(|(s, _, _)| Some(s.as_str()) != active)
            && let Some((s, _, id)) = slot.take()
            && let Some(service) = &self.library
        {
            service.cancel(&s, &id);
        }
        self.cancel_actor_photos();
    }
    pub(crate) fn cancel_actor_photos(&self) {
        if let Some(service) = &self.library {
            service.cancel_all_actor_photos();
        }
    }
    pub(crate) fn import_nfos(&self, session: String) {
        if let (Some(service), Some(reader)) = (self.library.clone(), self.nfo_reader.clone()) {
            // Called from the LibrarySyncQueue worker thread, which has no tokio
            // reactor: the registry's stored runtime handle spawns from any thread.
            self.tasks.spawn(
                "library.import_nfos",
                mypikpak_core::tasks::TaskScope::Global,
                async move {
                    if service.nfo_import(&session, reader.as_ref()).await.is_err() {
                        crate::platform::diag::log_event(
                            crate::platform::diag::LogLevel::Warn,
                            "library",
                            &crate::platform::diag::DiagEvent {
                                op: "library.nfo_import",
                                code: "failed",
                                elapsed_ms: None,
                                fields: &[],
                            },
                        );
                    }
                },
            );
        }
    }

    /// SCRX R5: install the playback remote + content link reader the server
    /// subtitle source needs (real-PikPak path only).
    pub(crate) fn set_subtitle_server(
        &mut self,
        remote: Arc<dyn PlaybackRemote>,
        links: Arc<dyn crate::platform::server_subtitle::SubtitleLinkReader>,
    ) {
        self.subtitle_server = Some((remote, links));
    }

    /// SCRX R2: start the per-account subtitle worker on a session change and
    /// stop it when the session clears or changes.
    pub(crate) fn reconcile_subtitle_worker(&self, session: Option<&str>, account: Option<&str>) {
        let mut slot = lock(&self.subtitle_worker);
        if slot
            .as_ref()
            .is_some_and(|(active, _)| Some(active.as_str()) == session)
        {
            return;
        }
        // Dropping the old handle (a different session) stops its worker.
        *slot = None;
        let (Some(session), Some(_account)) = (session, account) else {
            return;
        };
        let (Some(service), Some(runtime)) = (self.library.clone(), self.scrape.as_ref()) else {
            return;
        };
        let server = self
            .subtitle_server
            .as_ref()
            .map(|(remote, links)| ServerSubtitle {
                remote: remote.clone(),
                links: links.clone(),
            });
        let (cloud, staging) = runtime.subtitle_cloud();
        let ports = SubtitlePorts {
            sources: Arc::new(SubtitleSources {
                http: runtime.http(),
                server,
            }),
            cloud,
            staging,
        };
        if let Ok(handle) = service.subtitle_start(session, ports) {
            *slot = Some((session.to_owned(), handle));
        }
    }
}

struct Cloud {
    staging: Arc<Staging>,
    drive: Arc<DriveService>,
    trash: Arc<TrashService>,
    transfer: Arc<TransferService>,
}
fn request() -> Result<String, DomainError> {
    confirmation_token().ok_or(DomainError::StorageFailed)
}
fn batch(items: Vec<BatchItemResult>) -> Result<(), DomainError> {
    match items.as_slice() {
        [item] if item.outcome == MutationOutcome::Succeeded => Ok(()),
        [item] if item.outcome == MutationOutcome::Failed => Err(DomainError::FileFailed),
        _ => Err(DomainError::OutcomeUnknown),
    }
}
/// Every row of a cloud folder, read from the server and not from the index.
async fn whole_folder(
    drive: &DriveService,
    session: &str,
    folder: &str,
) -> Result<Vec<DriveEntry>, DomainError> {
    let mut rows = Vec::new();
    let mut cursor = None;
    for _ in 0..crate::limits::LIBRARY_LIVE_LIST_MAX_PAGES {
        let page = drive
            .list_directory_raw(
                session,
                DriveListQuery {
                    parent_id: Some(EntryId(folder.into())),
                    cursor,
                    ..Default::default()
                },
            )
            .await?;
        rows.extend(page.items);
        cursor = page.next_cursor;
        if cursor.is_none() {
            return Ok(rows);
        }
    }
    Err(DomainError::DrivePaginationLimit)
}
impl CloudWritePort for Cloud {
    fn list<'a>(&'a self, session: &'a str, folder: &'a str) -> LibraryFuture<'a, Vec<CloudEntry>> {
        Box::pin(async move {
            let mut entries = Vec::new();
            for item in whole_folder(&self.drive, session, folder).await? {
                let mut sha1 = String::new();
                if item.name.ends_with(".tmp")
                    && item.name.contains(".mpk-")
                    && let Some(gcid) = item.content_hash
                {
                    let staging = self.staging.clone();
                    let name = item.name.clone();
                    sha1 = mypikpak_core::tasks::spawn_blocking(move || {
                        staging.cloud_sha1(&name, &gcid)
                    })
                    .await
                    .map_err(|_| DomainError::FileFailed)?
                    .unwrap_or_default();
                }
                entries.push(CloudEntry {
                    id: item.id.0,
                    name: item.name,
                    sha1,
                    folder: item.kind == EntryKind::Folder,
                });
            }
            Ok(entries)
        })
    }
    fn create_folder<'a>(
        &'a self,
        session: &'a str,
        parent: &'a str,
        name: &'a str,
    ) -> LibraryFuture<'a, String> {
        Box::pin(async move {
            match self
                .drive
                .create_folder(
                    session,
                    &request()?,
                    Some(EntryId(parent.into())),
                    name.into(),
                )
                .await?
            {
                FolderCreateOutcome::Created(entry) if entry.name == name => Ok(entry.id.0),
                _ => Err(DomainError::RequestConflict),
            }
        })
    }
    fn move_video<'a>(
        &'a self,
        session: &'a str,
        entry: &'a str,
        folder: &'a str,
    ) -> LibraryFuture<'a, ()> {
        Box::pin(async move {
            batch(
                self.drive
                    .move_entries(
                        session,
                        &request()?,
                        vec![EntryId(entry.into())],
                        Some(EntryId(folder.into())),
                    )
                    .await?,
            )
        })
    }
    fn enqueue<'a>(
        &'a self,
        session: &'a str,
        folder: &'a str,
        request: &'a str,
        grant: SourceGrantId,
    ) -> LibraryFuture<'a, ()> {
        Box::pin(async move {
            let result = self
                .transfer
                .enqueue_upload(
                    session,
                    UploadInput {
                        request_id: request.into(),
                        grants: vec![grant.clone()],
                        target: Some(EntryId(folder.into())),
                    },
                )
                .await;
            self.staging.sources.consume(session, &[grant]);
            if result?
                .items
                .first()
                .is_some_and(|item| item.upload_id.is_some())
            {
                Ok(())
            } else {
                Err(DomainError::FileFailed)
            }
        })
    }
    fn upload_outcome<'a>(
        &'a self,
        account: &'a str,
        request: &'a str,
    ) -> LibraryFuture<'a, UploadOutcome> {
        Box::pin(async move {
            self.transfer
                .await_upload_outcome(&account.to_owned(), request)
                .await
        })
    }
    fn trash<'a>(&'a self, session: &'a str, entry: &'a str) -> LibraryFuture<'a, ()> {
        Box::pin(async move {
            batch(
                self.trash
                    .move_to_trash(session, &request()?, vec![EntryId(entry.into())])
                    .await?,
            )
        })
    }
    fn rename<'a>(
        &'a self,
        session: &'a str,
        entry: &'a str,
        name: &'a str,
    ) -> LibraryFuture<'a, ()> {
        Box::pin(async move {
            match self
                .drive
                .rename_entry(session, &request()?, EntryId(entry.into()), name.into())
                .await?
            {
                RenameOutcome::Renamed(item) if item.name == name => Ok(()),
                _ => Err(DomainError::RequestConflict),
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::{
        clock::MonotonicClock, credentials::FakeCredentialStore, diag::capture_events,
    };
    use mypikpak_core::library::{
        LibraryService, LibraryStore,
        photos::{ActorPhotoProgress, ActorPhotoRunState},
    };
    use std::sync::Mutex;

    type Answer = fn(&HttpRequest) -> HttpResponse;

    /// Stands in for the network; every request it sees would have left.
    struct Transport {
        sent: Mutex<Vec<String>>,
        answer: Answer,
    }

    impl Transport {
        fn new(answer: Answer) -> Arc<Self> {
            Arc::new(Self {
                sent: Mutex::default(),
                answer,
            })
        }

        fn sent_to(&self, host: &str) -> usize {
            let start = format!("https://{host}/");
            let sent = self.sent.lock().unwrap();
            sent.iter().filter(|url| url.starts_with(&start)).count()
        }
    }

    impl ScrapeHttp for Transport {
        fn send(&self, request: HttpRequest) -> LibraryFuture<'_, HttpResponse> {
            self.sent.lock().unwrap().push(request.url.clone());
            let response = (self.answer)(&request);
            Box::pin(async move {
                // An answer takes a moment, so that other requests can queue.
                tokio::task::yield_now().await;
                Ok(response)
            })
        }
    }

    fn page(status: u16, body: &str, location: Option<&str>) -> HttpResponse {
        HttpResponse {
            status,
            body: body.into(),
            location: location.map(str::to_owned),
        }
    }

    fn open_door() -> Arc<JavDbDoor> {
        Arc::new(JavDbDoor::new(Arc::new(MonotonicClock::new())))
    }

    #[tokio::test(start_paused = true)]
    async fn aph_r6_a_request_that_waits_while_the_door_closes_is_not_sent() {
        let http = Transport::new(|_| page(302, "", Some("/login")));
        let door = open_door();
        let queue = production_queue(http.clone(), door.clone());
        let javdb = JavDb::new(door.clone());
        // Both pass the first door check, then wait in the same lane.
        let (first, second) = tokio::join!(
            javdb.lookup(queue.http.as_ref(), "TEST-001"),
            javdb.lookup(queue.http.as_ref(), "TEST-002"),
        );
        assert_eq!(first.err(), Some(DomainError::ScrapeSourceUnavailable));
        assert_eq!(second.err(), Some(DomainError::ScrapeSourceUnavailable));
        assert!(door.is_closed());
        assert_eq!(http.sent_to("javdb.com"), 1);
    }

    /// The first web source is down in both tests of LC-62.
    async fn find_subtitle(
        answer: Answer,
    ) -> (Arc<Transport>, Result<Option<String>, DomainError>) {
        let http = Transport::new(answer);
        let sources = SubtitleSources {
            http: http.clone(),
            server: None,
        };
        let query = SubtitleQuery {
            account: "account",
            code: "SSIS-001",
            video_name: "SSIS-001.mp4",
            content_hash: None,
            duration_ms: Some(7_200_000),
        };
        let found = sources.find(query).await;
        (http, found.map(|hit| hit.map(|hit| hit.source)))
    }

    #[tokio::test]
    async fn lc62_a_source_that_fails_does_not_end_the_search() {
        let (http, found) = find_subtitle(|request| match request.url.as_str() {
            url if request.site == Site::Xunlei => page(503, url, None),
            url if url.contains("/index.php") => page(
                200,
                r#"<a href="subs/252/SSIS-001.html">SSIS-001</a>"#,
                None,
            ),
            url if url.ends_with(".html") => page(
                200,
                r#"<a id="download_zh-CN" href="/subs/252/SSIS-001-zh-CN.srt">Download</a>"#,
                None,
            ),
            _ => page(200, "1", None),
        })
        .await;
        assert_eq!(found, Ok(Some("subtitlecat".to_owned())));
        assert_eq!(http.sent_to("api-shoulei-ssl.xunlei.com"), 1);
        assert_eq!(http.sent_to("www.subtitlecat.com"), 3);
    }

    #[tokio::test]
    async fn lc62_without_a_hit_the_error_of_the_first_source_comes_back() {
        let (http, found) = find_subtitle(|request| match request.site {
            Site::Xunlei => page(503, "", None),
            _ => page(404, "", None),
        })
        .await;
        assert_eq!(found, Err(DomainError::NetworkFailed));
        assert_eq!(http.sent_to("www.subtitlecat.com"), 1);
    }

    #[cfg(any(debug_assertions, feature = "dev-fake"))]
    #[tokio::test]
    async fn r13_server_lookup_and_download_errors_survive_web_misses() {
        use crate::platform::server_subtitle::SubtitleLinkReader;
        use mypikpak_core::playback::PinFuture;
        #[cfg(any(debug_assertions, feature = "dev-fake"))]
        use mypikpak_provider_fake::playback::{FakePlayback, PlaybackScenario, SYNTHETIC_GCID};

        struct FailingLinks;
        impl SubtitleLinkReader for FailingLinks {
            fn read<'a>(
                &'a self,
                _url: &'a str,
                _max_bytes: usize,
            ) -> PinFuture<'a, Result<Vec<u8>, DomainError>> {
                Box::pin(async { Err(DomainError::SubtitleUnavailable) })
            }
        }

        for (scenario, expected) in [
            (
                PlaybackScenario::ServerSubtitleError,
                DomainError::NetworkFailed,
            ),
            (
                PlaybackScenario::SubtitleAuto,
                DomainError::SubtitleUnavailable,
            ),
        ] {
            let http = Transport::new(|_| page(404, "", None));
            let sources = SubtitleSources {
                http: http.clone(),
                server: Some(ServerSubtitle {
                    remote: Arc::new(FakePlayback::new(scenario)),
                    links: Arc::new(FailingLinks),
                }),
            };
            let query = SubtitleQuery {
                account: "account",
                code: "SSIS-001",
                video_name: "SSIS-001.mp4",
                content_hash: Some(SYNTHETIC_GCID),
                duration_ms: Some(7_200_000),
            };
            assert_eq!(sources.find(query).await.err(), Some(expected));
            assert_eq!(http.sent_to("api-shoulei-ssl.xunlei.com"), 1);
            assert_eq!(http.sent_to("www.subtitlecat.com"), 1);
        }
    }

    fn answer_of_the_sites(request: &HttpRequest) -> HttpResponse {
        if request.url.starts_with("https://javdb.com/search") {
            return page(
                200,
                r#"<div class="movie-list"><a class="box" href="/v/UqWrk1"><span class="video-title"><strong>UNIQ-001</strong></span></a></div>"#,
                None,
            );
        }
        if request.url.starts_with("https://javdb.com/v/") {
            return page(
                200,
                r#"<a class="actor-female" href="/actors/UqAct1">UniqueActorName</a>"#,
                None,
            );
        }
        if request.site == Site::JavDb {
            return page(
                302,
                "",
                Some("https://gate.example.invalid/UNIQ-001/UqAct1?name=UniqueActorName"),
            );
        }
        page(503, "UniqueActorName UNIQ-001", None)
    }

    /// F-08 / APH-R8: one run over every way a request of it is logged.
    #[cfg(any(debug_assertions, feature = "dev-fake"))]
    #[test]
    fn aph_r8_a_photo_run_logs_no_name_code_or_address() {
        #[cfg(any(debug_assertions, feature = "dev-fake"))]
        use mypikpak_provider_fake::auth::{Account, FakeAuth as SyntheticAuth};

        let http = Transport::new(answer_of_the_sites);
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .start_paused(true)
            .build()
            .unwrap();
        let transport = http.clone();
        let (last, lines) = capture_events(|| {
            runtime.block_on(async move {
                let credential = Account::A.credential();
                let state = AppState::with_session(
                    "photo-run-logs".into(),
                    Some(Arc::new(SyntheticAuth::default())),
                    Arc::new(FakeCredentialStore::new(Some(credential))),
                    true,
                )
                .unwrap();
                let snapshot = state.session.restore_or_get_session().await.unwrap();
                let session = snapshot.session.unwrap();
                let dir = tempfile::tempdir().unwrap();
                let path = dir.path().join("photos.sqlite");
                let store: Arc<dyn LibraryStore> =
                    Arc::new(mypikpak_storage_sqlite::SqliteTransferStore::open(&path).unwrap());
                let account = &session.account_scope;
                rusqlite::Connection::open(&path)
                    .unwrap()
                    .execute_batch(&format!(
                        "INSERT INTO library_entities(entity_id,account_scope,kind,name,folded_name)
                         VALUES (1,'{account}','actor','UniqueActorName','uniqueactorname');
                         INSERT INTO library_works(account_scope,folder_id,root_id,state,visible,code,discovered_at,updated_at)
                         VALUES ('{account}','w','r','scraped',1,'UNIQ-001',1,1);
                         INSERT INTO library_work_entities(account_scope,folder_id,entity_id,kind,ord)
                         VALUES ('{account}','w',1,'actor',0);"
                    ))
                    .unwrap();
                let door = open_door();
                let queue = production_queue(transport, door.clone());
                let sources =
                    mypikpak_scrape::photos::ScrapePhotoSources::new(queue.http.clone(), door);
                let service = Arc::new(LibraryService::new(state.session.clone(), store));
                service.attach_photo_jobs(Arc::new(PhotoJobs::new(Arc::new(sources))));
                let (events, mut progress) = tokio::sync::mpsc::unbounded_channel();
                service
                    .actor_photos_start(&session.session_id, "logged-run", events)
                    .unwrap();
                let mut last: Option<ActorPhotoProgress> = None;
                while let Some(event) = progress.recv().await {
                    last = Some(event);
                }
                last.unwrap()
            })
        });
        assert_eq!((last.state, last.total), (ActorPhotoRunState::Done, 1));
        assert_eq!(http.sent_to("javdb.com"), 2);
        assert_eq!(http.sent_to("c0.jdbstatic.com"), 1);
        assert_eq!(http.sent_to("api.video.dmm.co.jp"), 1);
        let requests = lines.iter().filter(|(_, _, line)| line.contains("status="));
        assert_eq!(requests.count(), 4, "every request is logged: {lines:?}");
        for secret in [
            "uniqueactorname",
            "uniq-001",
            "uniq00001",
            "uqwrk1",
            "uqact1",
            "https://",
            "jdbstatic",
            "avatars",
        ] {
            assert!(
                lines
                    .iter()
                    .all(|(_, _, line)| !line.to_lowercase().contains(secret)),
                "a log line of the photo run carries {secret}: {lines:?}"
            );
        }
    }
}
