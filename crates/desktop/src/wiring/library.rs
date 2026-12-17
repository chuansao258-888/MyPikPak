use mypikpak_core::sync::lock;
use super::AppState;
use crate::platform::{scrape_staging::Staging, token::confirmation_token};
use mypikpak_core::{
    drive::DriveService,
    library::{
        PreviewQueue,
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
    transfers::SourceGrantId,
};
use mypikpak_scrape::{
    dmm::Dmm,
    javdb::JavDb,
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

/// SCRX C1: subtitle files are capped at 2 MiB.
const SUBTITLE_MAX_BYTES: usize = 2 * 1024 * 1024;

struct ScrapeDiagnostics;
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
}
pub(super) fn production_queue(http: Arc<dyn ScrapeHttp>) -> Arc<PreviewQueue> {
    // R9: the router dispatches censored → DMM and each uncensored factory to
    // its official source, falling back to JavDB; `queue` keeps one fallback.
    let router = ScrapeRouter {
        dmm: Arc::new(Dmm),
        javdb: Arc::new(JavDb),
        one_pondo: Arc::new(OnePondo),
        ten_musume: Arc::new(TenMusume),
        pacopacomama: Arc::new(Pacopacomama),
        carib: Arc::new(Carib),
        tokyo_hot: Arc::new(TokyoHot),
    };
    queue(http, Arc::new(router), None)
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
) -> Arc<PreviewQueue> {
    Arc::new(PreviewQueue {
        sources: Sources {
            primary,
            fallback,
            covers: Arc::new(OfficialSiteCover::default()),
        },
        http: Arc::new(ThrottledHttp::new(http, Arc::new(ScrapeDiagnostics))),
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
    async fn server_pick(&self, query: &SubtitleQuery<'_>) -> Option<PickedSubtitle> {
        let server = self.server.as_ref()?;
        let gcid = query.content_hash.filter(|gcid| !gcid.is_empty())?;
        let duration = query.duration_ms.filter(|duration| *duration > 0)?;
        // SCRX R4: a server error must not block the web sources.
        let matches = server
            .remote
            .server_subtitles(query.account, gcid, query.video_name, duration)
            .await
            .ok()?;
        let allowed = |ext: &str| matches!(ext, "srt" | "ass" | "ssa" | "vtt");
        let found = matches
            .into_iter()
            .find(|found| allowed(&found.ext.to_ascii_lowercase()))?;
        let url = PresignedUrl::new(found.url.clone());
        let bytes = server
            .links
            .read(url.as_str(), SUBTITLE_MAX_BYTES)
            .await
            .ok()?;
        if bytes.is_empty() || bytes.len() > SUBTITLE_MAX_BYTES {
            return None;
        }
        let lang = mypikpak_core::library::subtitle::pick::detect_language(&bytes);
        Some(PickedSubtitle {
            source: "server".into(),
            lang: lang.into(),
            ext: found.ext.to_ascii_lowercase(),
            bytes,
        })
    }
}

impl SubtitleSourcePort for SubtitleSources {
    fn find<'a>(&'a self, query: SubtitleQuery<'a>) -> LibraryFuture<'a, Option<PickedSubtitle>> {
        Box::pin(async move {
            if let Some(hit) = self.server_pick(&query).await {
                return Ok(Some(hit));
            }
            if let Some(hit) =
                xunlei::find(self.http.as_ref(), query.code, query.duration_ms).await?
            {
                return Ok(Some(hit));
            }
            subtitlecat::find(self.http.as_ref(), query.code).await
        })
    }
}
impl AppState {
    pub(super) fn install_scrape(&mut self, dir: &Path, queue: Arc<PreviewQueue>) {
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
    }
    pub(crate) fn import_nfos(&self, session: String) {
        if let (Some(service), Some(reader)) = (self.library.clone(), self.nfo_reader.clone()) {
            // Called from the LibrarySyncQueue worker thread, which has no tokio
            // reactor: the registry's stored runtime handle spawns from any thread.
            self.tasks.spawn(
                "library.import_nfos",
                crate::platform::tasks::TaskScope::Global,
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
impl CloudWritePort for Cloud {
    fn list<'a>(&'a self, session: &'a str, folder: &'a str) -> LibraryFuture<'a, Vec<CloudEntry>> {
        Box::pin(async move {
            let mut entries = Vec::new();
            let mut cursor = None;
            loop {
                let page = self
                    .drive
                    .list_directory(
                        session,
                        DriveListQuery {
                            parent_id: Some(EntryId(folder.into())),
                            cursor,
                            ..Default::default()
                        },
                    )
                    .await?;
                for item in page.items {
                    let mut sha1 = String::new();
                    if item.name.ends_with(".tmp")
                        && item.name.contains(".mpk-")
                        && let Some(gcid) = item.content_hash
                    {
                        let staging = self.staging.clone();
                        let name = item.name.clone();
                        sha1 =
                            tokio::task::spawn_blocking(move || staging.cloud_sha1(&name, &gcid))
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
                cursor = page.next_cursor;
                if cursor.is_none() {
                    return Ok(entries);
                }
            }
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
