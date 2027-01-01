#[cfg(any(debug_assertions, feature = "dev-fake"))]
#[cfg(test)]
mod lc96_tests;
pub(crate) mod organize;
use super::{
    AppState,
    site_browser::{SiteBrowser, SiteHttp, TauriSiteWindow},
};
use crate::ipc::dto::library::LibrarySubtitleChangedDto;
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
    session::SessionService,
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
    javlibrary::JavLibrary,
    maker::Makers,
    official_cover::OfficialSiteCover,
    subtitle::{subtitlecat, xunlei},
    uncensored::{
        carib::Carib,
        carib_pr::CaribPr,
        d2pass::{OnePondo, Pacopacomama, TenMusume},
        fc2::Fc2,
        h4610::H4610,
        tokyohot::TokyoHot,
    },
};
use std::{path::Path, sync::Arc, time::Duration};
use tauri::{AppHandle, Emitter, Runtime};
use tokio::sync::mpsc::{UnboundedSender, unbounded_channel};

const SUBTITLE_CHANGED_EVENT: &str = "library://subtitle-changed";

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
/// the window of JavLibrary, the preview queue, the actor-photo sources and the
/// link preview source.
pub(super) fn install_production_scrape<R: tauri::Runtime>(
    state: &mut AppState,
    handle: &tauri::AppHandle<R>,
    data_dir: &Path,
    scrape: &Arc<mypikpak_scrape::http::ReqwestScrapeHttp>,
) {
    let folder = data_dir.join("sites").join("javlibrary");
    let browser = Arc::new(SiteBrowser::new(
        Arc::new(TauriSiteWindow::new(handle.clone(), folder.clone())),
        folder,
        super::registry().clone(),
    ));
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
    let http: Arc<dyn ScrapeHttp> = Arc::new(SiteHttp::new(scrape.clone(), browser.clone()));
    let queue = production_queue(http, door.clone());
    let http: Arc<dyn ScrapeHttp> = queue.http.clone();
    let photos: Arc<dyn PhotoSources> =
        Arc::new(mypikpak_scrape::photos::ScrapePhotoSources::new(http, door));
    state.site_browser = Some(browser);
    state.install_scrape(data_dir, queue, photos);
    state.install_link_preview(link_preview_source(scrape));
}

struct DoorSource {
    inner: Arc<dyn ScrapeSource>,
    door: Arc<JavDbDoor>,
}
impl ScrapeSource for DoorSource {
    fn lookup<'a>(
        &'a self,
        http: &'a dyn ScrapeHttp,
        code: &'a str,
    ) -> LibraryFuture<'a, Vec<mypikpak_domain::library::ScrapeCandidate>> {
        self.inner.lookup(http, code)
    }
    fn lookup_kind<'a>(
        &'a self,
        http: &'a dyn ScrapeHttp,
        code: &'a str,
        kind: Option<mypikpak_core::library::CodeKind>,
    ) -> LibraryFuture<'a, Vec<mypikpak_domain::library::ScrapeCandidate>> {
        self.inner.lookup_kind(http, code, kind)
    }
    fn lookup_observed<'a>(
        &'a self,
        lookup: mypikpak_core::library::scrape::ScrapeLookup<'a>,
    ) -> LibraryFuture<'a, Vec<mypikpak_domain::library::ScrapeCandidate>> {
        self.inner.lookup_observed(lookup)
    }
    fn serves(&self, code: &str) -> bool {
        self.inner.serves(code)
    }
    fn answer_site(&self, kind: mypikpak_core::library::CodeKind) -> Option<Site> {
        self.inner.answer_site(kind)
    }
    fn admission_route(&self, kind: mypikpak_core::library::CodeKind) -> Option<Site> {
        self.inner.admission_route(kind)
    }
    fn refusing_source(&self) -> Option<mypikpak_domain::library::ScrapeSourceKind> {
        self.inner.refusing_source()
    }
    fn begin_lookup(&self) -> Option<Box<dyn Send>> {
        Some(Box::new(self.door.begin_lookup()))
    }
    fn retry_after_ms(&self) -> Option<u64> {
        self.door.retry_after_ms()
    }
}

pub(super) fn production_queue(
    http: Arc<dyn ScrapeHttp>,
    door: Arc<JavDbDoor>,
) -> Arc<PreviewQueue> {
    // R9: the router dispatches censored → DMM and each uncensored factory to
    // its official source, falling back to JavDB; `queue` keeps one fallback.
    // SRC-M1: a label with a maker's site asks the maker between the two.
    let router = ScrapeRouter {
        dmm: Arc::new(Dmm),
        javlibrary: Arc::new(JavLibrary),
        javdb: Arc::new(JavDb::new(door.clone())),
        one_pondo: Arc::new(OnePondo),
        ten_musume: Arc::new(TenMusume),
        pacopacomama: Arc::new(Pacopacomama),
        carib: Arc::new(Carib),
        carib_pr: Arc::new(CaribPr),
        tokyo_hot: Arc::new(TokyoHot),
        fc2: Arc::new(Fc2),
        h4610: Arc::new(H4610),
        maker: Arc::new(Makers),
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
            primary: Arc::new(DoorSource {
                inner: primary,
                door: door.clone(),
            }),
            fallback,
            covers: Arc::new(OfficialSiteCover::new(door)),
        },
        http: Arc::new(ThrottledHttp::new(guarded, Arc::new(ScrapeDiagnostics))),
    })
}

#[derive(Clone)]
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

/// Staging and cloud write ports shared by scrape install and AI-subtitle upload.
fn library_cloud(
    drive: Arc<DriveService>,
    trash: Arc<TrashService>,
    transfer: Arc<TransferService>,
    sources: Arc<crate::platform::upload_fs::NativeSources>,
    dir: &Path,
) -> (Arc<Cloud>, Arc<Staging>) {
    let staging = Arc::new(Staging {
        root: dir.join(super::setup::STAGING_DIR).join("library"),
        sources,
    });
    let cloud = Arc::new(Cloud {
        staging: staging.clone(),
        drive,
        trash,
        transfer,
    });
    (cloud, staging)
}

/// Staging and cloud write ports for the AI-subtitle upload (SAI-R6).
// reuse-ignore: builds library write ports before scrape HTTP exists
pub(crate) fn subtitle_write_ports(
    drive: Arc<DriveService>,
    trash: Arc<TrashService>,
    transfer: Arc<mypikpak_core::transfers::TransferService>,
    sources: Arc<crate::platform::upload_fs::NativeSources>,
    dir: &Path,
) -> (Arc<dyn CloudWritePort>, Arc<dyn StagingPort>) {
    let (cloud, staging) = library_cloud(drive, trash, transfer, sources, dir);
    (cloud, staging)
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
        let (cloud, _) = library_cloud(
            self.drive.clone(),
            self.trash.clone(),
            self.transfer.clone(),
            self.upload_sources.clone(),
            dir,
        );
        self.scrape = Some(ScrapeRuntime { queue, cloud });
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
    /// stop it when the session clears or changes. LC-96 R2 relays its stored
    /// states to the workspace while the session stays current.
    pub(crate) fn reconcile_subtitle_worker<R: Runtime>(
        &self,
        app: &AppHandle<R>,
        session: Option<&str>,
        account: Option<&str>,
    ) {
        let mut slot = lock(&self.subtitle_worker);
        if slot
            .as_ref()
            .is_some_and(|(active, _)| Some(active.as_str()) == session)
        {
            return;
        }
        if let Some(service) = &self.library {
            service.subtitle_events_clear();
        }
        // Dropping the old handle (a different session) stops its worker.
        *slot = None;
        let (Some(session), Some(account)) = (session, account) else {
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
        let (events, mut incoming) = unbounded_channel();
        let ports = SubtitlePorts {
            sources: Arc::new(SubtitleSources {
                http: runtime.http(),
                server,
            }),
            cloud,
            staging,
            events,
        };
        if let Ok(handle) = service.subtitle_start(session, ports) {
            let session_id = session.to_owned();
            let expected_account = account.to_owned();
            let session_service = Arc::clone(&self.session);
            let app = app.clone();
            self.tasks.spawn(
                "library.subtitle-changed",
                mypikpak_core::tasks::TaskScope::Global,
                async move {
                    while let Some(job) = incoming.recv().await {
                        let Some(payload) = subtitle_changed_for_current(
                            &session_service,
                            &session_id,
                            &expected_account,
                            job,
                        ) else {
                            continue;
                        };
                        if app
                            .emit_to("workspace", SUBTITLE_CHANGED_EVENT, payload)
                            .is_err()
                        {
                            break;
                        }
                    }
                },
            );
            *slot = Some((session.to_owned(), handle));
        }
    }
}

fn subtitle_changed_for_current(
    session: &SessionService,
    session_id: &str,
    account: &str,
    job: mypikpak_core::library::ports::SubtitleJob,
) -> Option<LibrarySubtitleChangedDto> {
    let current = session.committed_account(session_id).ok()?;
    (current == account).then(|| LibrarySubtitleChangedDto::from_job(session_id.to_owned(), job))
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
/// `folder` of `None` lists the root folder.
pub(super) async fn whole_folder(
    drive: &DriveService,
    session: &str,
    folder: Option<&str>,
) -> Result<Vec<DriveEntry>, DomainError> {
    let mut rows = Vec::new();
    let mut cursor = None;
    for _ in 0..crate::limits::LIBRARY_LIVE_LIST_MAX_PAGES {
        let page = drive
            .list_directory_raw(
                session,
                DriveListQuery {
                    parent_id: folder.map(|id| EntryId(id.into())),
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
            for item in whole_folder(&self.drive, session, Some(folder)).await? {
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
                    width: item.width,
                    height: item.height,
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
        folder: Option<&'a str>,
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
                        target: folder.map(|id| EntryId(id.into())),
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
    fn find_upload<'a>(
        &'a self,
        account: &'a str,
        request: &'a str,
    ) -> LibraryFuture<'a, Option<UploadOutcome>> {
        Box::pin(async move { self.transfer.find_upload(&account.to_owned(), request) })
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

    /// The status of a request that stays without an answer.
    const NO_ANSWER: u16 = 0;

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
            if response.status == NO_ANSWER {
                return Box::pin(std::future::pending());
            }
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

    /// DMM knows nothing, JavDB sends its check, the maker has KV-116 and KV-117.
    fn javdb_refuses_and_the_maker_answers(request: &HttpRequest) -> HttpResponse {
        let number = if request.url.contains("kv-117") {
            "kv-117"
        } else {
            "kv-116"
        };
        match request.site {
            Site::Dmm => {
                let mut data = serde_json::json!({"legacySearchPPV":{"result":{"contents":[]}}});
                for i in 0..20 {
                    data[format!("a{i}")] = serde_json::Value::Null;
                }
                page(200, &serde_json::json!({ "data": data }).to_string(), None)
            }
            Site::KnightsVisual if request.url.contains("/?s=kv-9") => page(200, "", None),
            Site::KnightsVisual if request.url.contains("/?s=") => page(
                200,
                &format!(r#"<a href="https://www.knights-visual.com/works/a/{number}/">x</a>"#),
                None,
            ),
            Site::KnightsVisual => page(
                200,
                &format!(
                    r#"<h1 class="entry-title">Title</h1><table class="kvp_goods_info_table"><tr>
                    <td class="label">商品番号</td><td class="data">{number}</td></tr></table>"#
                ),
                None,
            ),
            _ => page(403, "", None),
        }
    }

    /// SRC-M1 a/d: the hit of the maker stands while JavDB is closed, for every
    /// later work too; without a hit the refusal is the one of JavDB, as before.
    #[tokio::test(start_paused = true)]
    async fn src_m1_a_a_closed_javdb_does_not_cost_the_works_of_a_maker() {
        let http = Transport::new(javdb_refuses_and_the_maker_answers);
        let door = open_door();
        let queue = production_queue(http.clone(), door.clone());
        for code in ["KV-116", "KV-117"] {
            let hits = queue.sources.lookup(queue.http.as_ref(), code).await;
            let hits = hits.unwrap();
            assert_eq!(hits[0].metadata.code, code);
            assert_eq!(hits[0].metadata.studio, "Knights Visual");
            assert!(door.is_closed());
        }
        assert_eq!(http.sent_to("javdb.com"), 1);
        assert_eq!(http.sent_to("www.knights-visual.com"), 4);
        for code in ["KV-900", "SSIS-001"] {
            let refused = queue.sources.lookup(queue.http.as_ref(), code).await;
            assert_eq!(refused.err(), Some(DomainError::ScrapeSourceUnavailable));
        }
        assert_eq!(
            queue.sources.refusing_source(),
            Some(mypikpak_domain::library::ScrapeSourceKind::JavDb)
        );
        assert_eq!(http.sent_to("javdb.com"), 1);
        assert_eq!(http.sent_to("www.knights-visual.com"), 5);
    }

    #[tokio::test(start_paused = true)]
    async fn lc85_login_for_fc2_does_not_block_censored_lookup() {
        let http = Transport::new(|request| match request.site {
            Site::Dmm => {
                let mut data = serde_json::json!({"legacySearchPPV":{"result":{"contents":[]}}});
                for i in 0..20 {
                    data[format!("a{i}")] = serde_json::Value::Null;
                }
                page(200, &serde_json::json!({ "data": data }).to_string(), None)
            }
            Site::JavDb if request.url.contains("/search?") => {
                let code = if request.url.contains("FC2") {
                    "FC2-PPV-100001"
                } else {
                    "SSIS-001"
                };
                let id = if code.starts_with("FC2") {
                    "fc2id"
                } else {
                    "censoredid"
                };
                page(
                    200,
                    &format!(
                        r#"<div class="movie-list"><a class="box" href="/v/{id}"><span class="video-title"><strong>{code}</strong></span></a></div>"#
                    ),
                    None,
                )
            }
            Site::JavDb if request.url.contains("/v/fc2id") => page(302, "", Some("/login")),
            Site::JavDb => page(
                200,
                r#"<h2 class="title"><strong>SSIS-001</strong></h2><span class="current-title">Title</span>"#,
                None,
            ),
            _ => page(404, "", None),
        });
        let door = open_door();
        let queue = production_queue(http.clone(), door.clone());
        assert_eq!(
            queue
                .sources
                .lookup(queue.http.as_ref(), "FC2-PPV-100001")
                .await
                .err(),
            Some(DomainError::ScrapeLoginRequired)
        );
        let hits = queue
            .sources
            .lookup(queue.http.as_ref(), "SSIS-001")
            .await
            .unwrap();
        assert_eq!(hits[0].metadata.code, "SSIS-001");
        assert!(!door.is_closed());
        assert_eq!(http.sent_to("javdb.com"), 4);
    }

    const JAVDB_PICTURE: &str = "https://c0.jdbstatic.com/covers/zy/ZY5eq.jpg";

    /// A grey JPEG of 64 x 64: one DC and one AC code, every block empty.
    fn small_jpeg() -> Vec<u8> {
        let codes = |class: u8| [&[0xff, 0xc4, 0, 20, class, 1][..], &[0; 16]].concat();
        [
            &[0xff, 0xd8, 0xff, 0xdb, 0, 67, 0][..],
            &[1; 64],
            &[0xff, 0xc0, 0, 11, 8, 0, 64, 0, 64, 1, 1, 0x11, 0],
            &codes(0x00)[..],
            &codes(0x10)[..],
            &[0xff, 0xda, 0, 8, 1, 1, 0, 0, 63, 0],
            &[0; 16],
            &[0xff, 0xd9],
        ]
        .concat()
    }

    /// DMM knows nothing, the maker never answers, JavDB has KV-116.
    fn the_maker_is_silent(request: &HttpRequest) -> HttpResponse {
        match request.site {
            Site::Dmm => javdb_refuses_and_the_maker_answers(request),
            Site::JavDb if request.url == JAVDB_PICTURE => HttpResponse {
                status: 200,
                body: small_jpeg(),
                location: None,
            },
            Site::JavDb if request.url.contains("/search") => page(
                200,
                r#"<div class="movie-list"><a class="box" href="/v/ZY5eq"><span class="video-title"><strong>KV-116</strong></span></a></div>"#,
                None,
            ),
            Site::JavDb => page(
                200,
                &format!(
                    r#"<h2 class="title"><strong>KV-116</strong><strong class="current-title">Title</strong></h2>
                    <img class="video-cover" src="{JAVDB_PICTURE}">"#
                ),
                None,
            ),
            _ => page(NO_ANSWER, "", None),
        }
    }

    /// R6-5 / R6-9: look-up and cover run as a job runs them, under one budget.
    #[cfg(any(debug_assertions, feature = "dev-fake"))]
    #[tokio::test(start_paused = true)]
    async fn src_m1_r6_9_a_silent_maker_leaves_the_work_and_the_cover_of_javdb() {
        use mypikpak_domain::library::{CoverSource, ScrapeOutcome, ScrapeSourceKind};
        #[cfg(any(debug_assertions, feature = "dev-fake"))]
        use mypikpak_provider_fake::auth::{Account, FakeAuth as SyntheticAuth};

        // A picture without room for the mark counts as marked.
        let cases: [(Answer, CoverSource, &str); 4] = [
            (the_maker_is_silent, CoverSource::JavDbMarked, JAVDB_PICTURE),
            (
                |request| match request.site {
                    Site::Dmm => page(NO_ANSWER, "", None),
                    _ => the_maker_is_silent(request),
                },
                CoverSource::JavDbMarked,
                JAVDB_PICTURE,
            ),
            (
                |request| match request.url.as_str() {
                    JAVDB_PICTURE => page(NO_ANSWER, "", None),
                    _ => the_maker_is_silent(request),
                },
                CoverSource::CoverUnreachable,
                "",
            ),
            (
                |request| match (request.site, request.url.as_str()) {
                    (Site::Dmm, _) | (_, JAVDB_PICTURE) => page(NO_ANSWER, "", None),
                    _ => the_maker_is_silent(request),
                },
                CoverSource::CoverUnreachable,
                "",
            ),
        ];
        for (answer, cover, fanart) in cases {
            let credentials = FakeCredentialStore::new(Some(Account::A.credential()));
            let auth = Arc::new(SyntheticAuth::default());
            let state = AppState::with_session(
                "one-budget".into(),
                Some(auth),
                Arc::new(credentials),
                true,
            )
            .unwrap();
            let snapshot = state.session.restore_or_get_session().await.unwrap();
            let session = snapshot.session.unwrap();
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("library.sqlite");
            let store =
                Arc::new(mypikpak_storage_sqlite::SqliteTransferStore::open(&path).unwrap());
            rusqlite::Connection::open(&path)
                .unwrap()
                .execute(
                    "INSERT INTO library_works(account_scope,folder_id,root_id,state,visible,code,discovered_at,updated_at)
                     VALUES (?1,'w','r','unscraped',1,'KV-116',1,1)",
                    [&session.account_scope],
                )
                .unwrap();
            let http = Transport::new(answer);
            let service = Arc::new(LibraryService::new(state.session.clone(), store));
            let (events, mut progress) = tokio::sync::mpsc::unbounded_channel();
            let queue = production_queue(http.clone(), open_door());
            let start = tokio::time::Instant::now();
            service
                .preview(&session.session_id, vec!["w".into()], queue, events)
                .unwrap();
            let ScrapeOutcome::Matched(hit) = progress.recv().await.unwrap().outcome else {
                panic!("the work of JavDB is found")
            };
            // The last case needs all 15 s; with a budget of its own the cover ends at 16 s.
            assert!(start.elapsed() < std::time::Duration::from_millis(15_500));
            assert_eq!(hit.source, ScrapeSourceKind::JavDb);
            assert_eq!(hit.metadata.title, "Title");
            assert_eq!(hit.cover, cover);
            assert_eq!(hit.metadata.fanart, fanart);
            assert_eq!(http.sent_to("www.knights-visual.com"), 2);
            assert_eq!(http.sent_to("c0.jdbstatic.com"), 1);
        }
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
        if request.url == "https://api.video.dmm.co.jp/graphql" {
            let input = request.json.as_ref().unwrap();
            let data = if input.pointer("/variables/queryWord").is_some() {
                serde_json::json!({
                    "data": {
                        "legacySearchPPV": {
                            "result": {"contents": [{"id": "work00001"}]}
                        }
                    }
                })
            } else {
                serde_json::json!({
                    "data": {
                        "a0": {
                            "id": "work00001",
                            "actresses": [{
                                "name": "OtherActorName",
                                "imageUrl": "https://awsimgsrc.dmm.co.jp/pics_dig/mono/actjpgs/other.jpg"
                            }]
                        }
                    }
                })
            };
            return page(200, &data.to_string(), None);
        }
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

    /// F-08 / APH-R8 / LC-98 R3: every request of a run stays out of its log lines.
    #[cfg(any(debug_assertions, feature = "dev-fake"))]
    #[test]
    fn lc98_no_name_in_the_log() {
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
        assert_eq!(http.sent_to("api.video.dmm.co.jp"), 2);
        let requests = lines.iter().filter(|(_, _, line)| line.contains("status="));
        assert_eq!(requests.count(), 5, "every request is logged: {lines:?}");
        for secret in [
            "uniqueactorname",
            "uniq-001",
            "uniq00001",
            "work00001",
            "uqwrk1",
            "uqact1",
            "other.jpg",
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
