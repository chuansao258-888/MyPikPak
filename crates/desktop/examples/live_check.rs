#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
// P02 phase-1 live verification harness. NOT a test: it hits the real PikPak
// account using the persisted session and prints ONLY sanitized verdicts
// (PASS/FAIL/EMPTY + counts) — never tokens, ids, names or links. Gated by
// MYPIKPAK_LIVE=1; without it the binary does nothing (safe in CI).
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};
use std::{env, path::PathBuf, sync::Arc};

use mypikpak_core::cloud::ports::{CloudListRequest, CloudListScope, CloudRemote};
use mypikpak_core::drive::DriveRemote;
use mypikpak_core::playback::{MediaContent, PlaybackRemote};
use mypikpak_core::session::CredentialStore;
use mypikpak_core::share::{ShareRemote, TokenSource};
use mypikpak_core::transfers::ports::TransferRemote;
use mypikpak_core::trash::TrashRemote;
use mypikpak_domain::drive::{
    DriveListQuery, EntryCategory, EntryKind, FilterCategory, FolderCreateOutcome, RenameOutcome,
    SortDirection, SortField,
};
use mypikpak_domain::share::{ShareExpiration, ShareListQuery, ShareSort, ShareStatusFilter};
use mypikpak_domain::trash::TrashListQuery;
use mypikpak_provider_pikpak::{
    ApiHost, ApiRequest, ApiTransport, HttpApiTransport, HttpContentTransport, PikPakCloud,
    PikPakDownload, PikPakDrive, PikPakMediaContent, PikPakPlayback,
    auth::{CaptchaService, RefreshContext, SystemClock, TokenHub, normalize_device_id},
    http_port::{HttpPort, ReqwestHttpPort},
    identity,
    redact::error_text,
};

#[path = "live_check/archive.rs"]
mod archive;
#[path = "live_check/copy.rs"]
mod copy;
#[path = "live_check/mode.rs"]
mod mode;
#[path = "live_check/p03_diag.rs"]
mod p03_diag;
#[path = "live_check/p03_observer.rs"]
mod p03_observer;
#[path = "live_check/purge.rs"]
mod purge;
#[path = "live_check/tar.rs"]
mod tar;
#[path = "live_check/upload.rs"]
mod upload;
#[path = "live_check/upload_diagnostics.rs"]
mod upload_diagnostics;
#[path = "live_check/verify_p03.rs"]
mod verify_p03;
#[path = "live_check/verify_p04.rs"]
mod verify_p04;
#[path = "live_check/verify_p04_decompress.rs"]
mod verify_p04_decompress;
use mode::LiveMode;

fn data_dir() -> PathBuf {
    PathBuf::from(env::var_os("APPDATA").expect("APPDATA"))
        .join(mypikpak_desktop::wiring::DEV_APP_IDENTIFIER)
}
fn verdict(op: &str, result: &str) {
    println!("LIVE {op}: {result}");
}

fn main() -> std::process::ExitCode {
    if env::var("MYPIKPAK_LIVE").as_deref() != Ok("1") {
        println!("live check skipped (set MYPIKPAK_LIVE=1)");
        return std::process::ExitCode::SUCCESS;
    }
    let count_enabled = [
        "MYPIKPAK_LIVE_UPLOAD",
        "MYPIKPAK_LIVE_ARCHIVE",
        "MYPIKPAK_LIVE_PURGE",
        "MYPIKPAK_LIVE_TAR",
        "MYPIKPAK_LIVE_COPY",
        "MYPIKPAK_LIVE_P03",
        "MYPIKPAK_LIVE_P03D",
        "MYPIKPAK_LIVE_P04",
    ]
    .into_iter()
    .filter(|k| env::var(k).as_deref() == Ok("1"))
    .count();
    if count_enabled > 1 {
        verdict(
            "bootstrap",
            "FAIL (conflicting-modes: set only one of MYPIKPAK_LIVE_UPLOAD/ARCHIVE/PURGE/TAR/COPY/P03/P03D/P04)",
        );
        return std::process::ExitCode::FAILURE;
    }
    let is_set = |k: &str| env::var(k).as_deref() == Ok("1");
    let mode = if is_set("MYPIKPAK_LIVE_TAR") {
        LiveMode::Tar
    } else if is_set("MYPIKPAK_LIVE_P04") {
        LiveMode::P04
    } else if is_set("MYPIKPAK_LIVE_P03D") {
        LiveMode::P03Diag
    } else if is_set("MYPIKPAK_LIVE_P03") {
        LiveMode::P03
    } else if is_set("MYPIKPAK_LIVE_COPY") {
        LiveMode::Copy
    } else if is_set("MYPIKPAK_LIVE_PURGE") {
        LiveMode::Purge
    } else if is_set("MYPIKPAK_LIVE_UPLOAD") {
        LiveMode::Upload
    } else if is_set("MYPIKPAK_LIVE_ARCHIVE") {
        let Some(bytes) = archive::prepare_zip_input() else {
            return std::process::ExitCode::FAILURE;
        };
        LiveMode::Archive(bytes)
    } else {
        LiveMode::Legacy
    };
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("tokio runtime");
    if runtime.block_on(run(mode)) {
        std::process::ExitCode::SUCCESS
    } else {
        std::process::ExitCode::FAILURE
    }
}

async fn run(mode: LiveMode) -> bool {
    let isolated = !matches!(mode, LiveMode::Legacy);
    let subject = match identity::load() {
        Ok(identity) => Arc::new(identity),
        Err(_) => {
            verdict("bootstrap", "BLOCKED (identity unavailable)");
            return !isolated;
        }
    };
    let store: Arc<dyn CredentialStore> =
        Arc::new(mypikpak_desktop::platform::credentials::WindowsCredentialStore::new(data_dir()));
    let record = match store.load().await {
        Ok(Some(record)) => record,
        _ => {
            verdict("bootstrap", "BLOCKED (no stored session; log in first)");
            return !isolated;
        }
    };
    let http: Arc<dyn HttpPort> = Arc::new(ReqwestHttpPort::new().unwrap());
    let device = normalize_device_id(
        &std::fs::read_to_string(data_dir().join("device-id")).unwrap_or_default(),
    );
    let hub = Arc::new(TokenHub::new(
        RefreshContext {
            http: Arc::clone(&http),
            identity: Arc::clone(&subject),
            device_id: device.clone(),
        },
        isolated.then(|| Arc::clone(&store)),
        Arc::new(SystemClock),
    ));
    match hub
        .refresh_for_port(&record.account_scope, &record.refresh_token)
        .await
    {
        Ok(refreshed) => {
            // PikPak rotates refresh_token on every grant; persist it so the
            // stored session stays valid for the app and later probe runs.
            match store.save(&refreshed).await {
                Ok(()) => verdict("auth.refresh", "PASS"),
                Err(error) => {
                    if isolated {
                        verdict("auth.refresh", &format!("FAIL save-failed ({error:?})"));
                        return false;
                    }
                    verdict("auth.refresh", &format!("PASS save-failed ({error:?})"));
                }
            }
        }
        Err(error) => {
            verdict("auth.refresh", &format!("FAIL ({error:?})"));
            return !isolated;
        }
    }
    let captcha = Arc::new(CaptchaService::new(
        Arc::clone(&http),
        Arc::clone(&subject),
        device.clone(),
        Arc::new(SystemClock),
        None,
    ));
    let transport = Arc::new(HttpApiTransport::new(
        Arc::clone(&http),
        &subject,
        device,
        Arc::clone(&hub),
        captcha,
    ));
    let scope = record.account_scope.clone();
    let drive = PikPakDrive::new(transport.clone());
    match mode {
        LiveMode::Upload => {
            return upload::run_upload_check(&scope, &drive, Arc::clone(&transport)).await;
        }
        LiveMode::Archive(zip) => {
            return archive::run_archive_check(&scope, &drive, Arc::clone(&transport), zip).await;
        }
        LiveMode::Purge => return purge::run_purge_check(&scope, &drive).await,
        LiveMode::Tar => return tar::run_tar_check(&scope, &drive, Arc::clone(&transport)).await,
        LiveMode::Copy => {
            return copy::run_copy_check(&scope, &drive, Arc::clone(&transport)).await;
        }
        LiveMode::P03 => {
            return verify_p03::run_p03_check(&scope, &drive, Arc::clone(&transport)).await;
        }
        LiveMode::P03Diag => {
            return p03_diag::run_p03_diag(&scope, &drive, Arc::clone(&transport)).await;
        }
        LiveMode::P04 => {
            return verify_p04::run_p04_check(&scope, &drive, Arc::clone(&transport)).await;
        }
        LiveMode::Legacy => {}
    }
    let cloud = PikPakCloud::new(transport.clone());

    let trash_q = TrashListQuery {
        cursor: None,
        filter_category: FilterCategory::All,
        sort_direction: Default::default(),
        rediscover: false,
    };
    match drive.list_trash(&scope, &trash_q).await {
        Ok(page) => {
            verdict(
                "trash.list",
                &format!(
                    "PASS items={} next={}",
                    page.items.len(),
                    page.next_cursor.is_some()
                ),
            );
            // C1 read-only confirm: is a trashed entry fetchable via DRV-04?
            if let Some(entry) = page.items.first() {
                let req = ApiRequest {
                    method: "GET".into(),
                    host: ApiHost::Drive,
                    path: "/drive/v1/files".into(),
                    segments: vec![entry.id.0.clone()],
                    query: vec![],
                    headers: vec![],
                    body: None,
                };
                match transport.send(req).await {
                    Ok(r) => {
                        let (kept, _) = error_text(&r.body);
                        verdict(
                            "diag.c1.drv04-on-trashed",
                            &format!("status={} err={kept:?}", r.status),
                        );
                    }
                    Err(_) => verdict("diag.c1.drv04-on-trashed", "transport-error"),
                }
            }
        }
        Err(error) => verdict("trash.list", &format!("FAIL ({error:?})")),
    }
    let (mut share_id, mut task_id) = (None, None);
    match drive
        .list(
            &scope,
            &ShareListQuery {
                cursor: None,
                filter: ShareStatusFilter::All,
                sort: ShareSort::Created,
            },
        )
        .await
    {
        Ok(page) => {
            share_id = page.items.first().map(|r| r.id.clone());
            verdict(
                "share.list",
                &format!(
                    "PASS items={} next={}",
                    page.items.len(),
                    page.next_cursor.is_some()
                ),
            );
        }
        Err(error) => verdict("share.list", &format!("FAIL ({error:?})")),
    }
    match share_id {
        Some(id) => match drive.get(&scope, &id).await {
            Ok(_) => verdict("share.get", "PASS"),
            Err(error) => verdict("share.get", &format!("FAIL ({error:?})")),
        },
        None => verdict("share.get", "EMPTY (no share to sample)"),
    }
    match cloud
        .list_tasks(
            &scope,
            CloudListRequest {
                scope: CloudListScope::All,
                cursor: None,
            },
        )
        .await
    {
        Ok(page) => {
            task_id = page.tasks.first().map(|t| t.task_id.clone());
            verdict(
                "cloud.task.list",
                &format!(
                    "PASS tasks={} next={}",
                    page.tasks.len(),
                    page.next_cursor.is_some()
                ),
            );
        }
        Err(error) => verdict("cloud.task.list", &format!("FAIL ({error:?})")),
    }
    match task_id {
        Some(id) => match cloud.get_task(&scope, &id).await {
            Ok(_) => verdict("cloud.task.status", "PASS"),
            Err(error) => verdict("cloud.task.status", &format!("FAIL ({error:?})")),
        },
        None => verdict("cloud.task.status", "EMPTY (no task to sample)"),
    }
    // ---- phase 2: media content + download (content plane live) ----
    let content: Arc<dyn mypikpak_provider_pikpak::ContentTransport> =
        Arc::new(HttpContentTransport::new().unwrap());
    let counter = Arc::new(AtomicU64::new(0));
    let handle_source: mypikpak_provider_pikpak::HandleSource = {
        let counter = Arc::clone(&counter);
        Arc::new(move || Some(format!("live-h{}", counter.fetch_add(1, Ordering::SeqCst))))
    };
    let media = PikPakMediaContent::new(transport.clone(), Arc::clone(&content));
    let download = PikPakDownload::new(
        transport.clone(),
        Arc::clone(&content),
        Arc::new(mypikpak_desktop::platform::clock::MonotonicClock::new()),
        handle_source,
    );
    let page = match drive
        .list_directory(
            &scope,
            &DriveListQuery {
                sort_field: SortField::Name,
                sort_direction: SortDirection::Asc,
                folders_first: false,
                ..Default::default()
            },
        )
        .await
    {
        Ok(page) => page,
        Err(error) => {
            verdict("media.pick-entry", &format!("FAIL list ({error:?})"));
            return true;
        }
    };
    let sample = page
        .items
        .iter()
        .find(|e| e.category == EntryCategory::Image)
        .or_else(|| {
            page.items
                .iter()
                .find(|e| e.category == EntryCategory::Video)
        })
        .or_else(|| page.items.iter().find(|e| e.kind == EntryKind::File))
        .cloned();
    match sample {
        None => verdict("media.pick-entry", "EMPTY (no file at root to sample)"),
        Some(entry) => {
            verdict(
                "media.pick-entry",
                &format!("category={:?}", entry.category),
            );
            match media.thumbnail(&scope, &entry.id).await {
                Ok(b) => verdict(
                    "media.thumbnail",
                    &format!("PASS bytes={} mime={}", b.bytes.len(), b.mime),
                ),
                Err(error) => verdict("media.thumbnail", &format!("FAIL ({error:?})")),
            }
            match media.image(&scope, &entry.id).await {
                Ok(b) => verdict(
                    "media.image",
                    &format!("PASS bytes={} mime={}", b.bytes.len(), b.mime),
                ),
                Err(error) => verdict("media.image", &format!("FAIL ({error:?})")),
            }
            match download.resolve_source(&scope, &entry.id).await {
                Ok(src) => {
                    verdict(
                        "transfer.download.enqueue",
                        &format!(
                            "PASS has_token={} size={:?}",
                            src.token.is_some(),
                            src.size_bytes
                        ),
                    );
                    if let Some(token) = &src.token {
                        match download.open_stream(&scope, token, 0, 1024).await {
                            Ok(mut stream) => match stream.chunks.next_chunk(1024).await {
                                Ok(Some(chunk)) => verdict(
                                    "download.stream.range",
                                    &format!("PASS bytes={} total={}", chunk.len(), stream.total),
                                ),
                                Ok(None) => {
                                    verdict("download.stream.range", "EMPTY (0-byte range)")
                                }
                                Err(error) => {
                                    verdict("download.stream.range", &format!("FAIL ({error:?})"))
                                }
                            },
                            Err(error) => {
                                verdict("download.stream.range", &format!("FAIL open ({error:?})"))
                            }
                        }
                    }
                }
                Err(error) => verdict("transfer.download.enqueue", &format!("FAIL ({error:?})")),
            }

            // ---- phase 3: playback resolve / refresh (media.stream.resolve) ----
            let video = page
                .items
                .iter()
                .find(|e| e.category == EntryCategory::Video)
                .cloned();
            match video {
                None => verdict("media.stream.resolve", "EMPTY (no video at root to sample)"),
                Some(v) => {
                    let token_source: TokenSource = Arc::new(|| Some("diag-handle".to_string()));
                    let playback = PikPakPlayback::new(transport.clone(), token_source);
                    match playback.resolve(&scope, &v.id).await {
                        Ok(desc) => {
                            verdict(
                                "media.stream.resolve",
                                &format!(
                                    "PASS variants={} selectable={} duration_ms={}",
                                    desc.variants.len(),
                                    desc.variants.iter().filter(|x| x.selectable).count(),
                                    desc.duration_ms
                                ),
                            );
                            if let Some(variant) = desc.variants.iter().find(|x| x.selectable) {
                                match playback.refresh(&scope, &v.id, &variant.variant_id).await {
                                    Ok(_) => verdict("media.stream.refresh", "PASS grant"),
                                    Err(error) => verdict(
                                        "media.stream.refresh",
                                        &format!("FAIL ({error:?})"),
                                    ),
                                }
                            }
                        }
                        Err(error) => verdict("media.stream.resolve", &format!("FAIL ({error:?})")),
                    }
                }
            }
        }
    }

    // ---- phase 4: recoverable writes in a dedicated test folder ----
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs())
        .unwrap_or(0);
    let name_a = format!("P02-a-{stamp}");
    let name_b = format!("P02-b-{stamp}");
    let id_a = match drive.create_folder(&scope, None, &name_a).await {
        Ok(FolderCreateOutcome::Created(entry)) => {
            verdict("drive.folder.create", "PASS created");
            Some(entry.id)
        }
        Ok(FolderCreateOutcome::NameConflict { .. }) => {
            verdict("drive.folder.create", "PASS conflict-path");
            None
        }
        Err(error) => {
            verdict("drive.folder.create", &format!("FAIL ({error:?})"));
            None
        }
    };
    if let Some(id) = &id_a {
        match drive
            .rename_entry(&scope, id, &format!("P02-a-{stamp}-r"))
            .await
        {
            Ok(RenameOutcome::Renamed(_)) => verdict("drive.entry.rename", "PASS"),
            Ok(RenameOutcome::NameConflict { .. }) => {
                verdict("drive.entry.rename", "PASS conflict")
            }
            Err(error) => verdict("drive.entry.rename", &format!("FAIL ({error:?})")),
        }
        let id_b = match drive.create_folder(&scope, None, &name_b).await {
            Ok(FolderCreateOutcome::Created(entry)) => Some(entry.id),
            _ => None,
        };
        if let Some(b) = &id_b {
            match drive
                .move_entries(&scope, std::slice::from_ref(id), Some(b))
                .await
            {
                Ok(results) => verdict(
                    "drive.entry.move",
                    &format!(
                        "PASS items={} all_ok={}",
                        results.len(),
                        results.iter().all(
                            |r| r.outcome == mypikpak_domain::drive::MutationOutcome::Succeeded
                        )
                    ),
                ),
                Err(error) => verdict("drive.entry.move", &format!("FAIL ({error:?})")),
            }
        } else {
            verdict("drive.entry.move", "BLOCKED (no container created)");
        }
        match drive
            .create(
                &scope,
                std::slice::from_ref(id),
                &ShareExpiration::Forever,
                false,
            )
            .await
        {
            Ok(_) => verdict("share.create", "PASS"),
            Err(error) => verdict("share.create", &format!("FAIL ({error:?})")),
        }
        verdict(
            "cleanup.note",
            &format!("left test folders P02-a-{stamp}/P02-b-{stamp} + a share for phase-5 cleanup"),
        );
    }
    // ---- phase 5 recoverable: trash remove / list / restore + share revoke ----
    let name_t = format!("P02-trash-{stamp}");
    let id_t = match drive.create_folder(&scope, None, &name_t).await {
        Ok(FolderCreateOutcome::Created(entry)) => Some(entry.id),
        _ => None,
    };
    if let Some(id) = &id_t {
        match drive.move_to_trash(&scope, std::slice::from_ref(id)).await {
            Ok(results) => verdict(
                "trash.entry.remove",
                &format!(
                    "PASS items={} all_ok={}",
                    results.len(),
                    results
                        .iter()
                        .all(|r| r.outcome == mypikpak_domain::drive::MutationOutcome::Succeeded)
                ),
            ),
            Err(error) => verdict("trash.entry.remove", &format!("FAIL ({error:?})")),
        }
        match drive.list_trash(&scope, &trash_q).await {
            Ok(page) => verdict(
                "trash.list.after-remove",
                &format!(
                    "PASS items={} contains_test={}",
                    page.items.len(),
                    page.items.iter().any(|e| &e.id == id)
                ),
            ),
            Err(error) => verdict("trash.list.after-remove", &format!("FAIL ({error:?})")),
        }
        match drive
            .restore_entries(&scope, std::slice::from_ref(id), None)
            .await
        {
            Ok(_) => verdict("trash.entry.restore", "PASS"),
            Err(error) => verdict("trash.entry.restore", &format!("FAIL ({error:?})")),
        }
        match drive
            .create(
                &scope,
                std::slice::from_ref(id),
                &ShareExpiration::Forever,
                false,
            )
            .await
        {
            Ok(share) => {
                let sid = share.record.id;
                match drive.revoke(&scope, std::slice::from_ref(&sid)).await {
                    Ok(results) => {
                        verdict("share.revoke", &format!("PASS items={}", results.len()))
                    }
                    Err(error) => verdict("share.revoke", &format!("FAIL ({error:?})")),
                }
            }
            Err(error) => verdict("share.revoke", &format!("BLOCKED share-create ({error:?})")),
        }
        // Recoverable cleanup: move the test folder back to trash (NOT purged).
        match drive.move_to_trash(&scope, std::slice::from_ref(id)).await {
            Ok(_) => verdict("cleanup.trash", &format!("PASS {name_t} -> trash")),
            Err(error) => verdict("cleanup.trash", &format!("FAIL ({error:?})")),
        }
    }
    true
}
