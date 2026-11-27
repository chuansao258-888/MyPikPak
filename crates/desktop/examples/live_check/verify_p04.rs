// P04 live_check mode (gated by MYPIKPAK_LIVE=1 + MYPIKPAK_LIVE_P04=1).
// Verifies share UPDATE, cloud via PikPakCloud, and API-I36 decompress failure.
// Cleanup: single-id trash of `p04_verify_<nonce>` only (no permanent delete).
// Prints ONLY sanitized verdicts — never tokens, ids, names, URLs or bodies.

use std::future::Future;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use mypikpak_core::cloud::ports::{
    ArchiveListRequest, ArchiveRemote, CloudCreateRequest, CloudListRequest, CloudListScope,
    CloudRemote, ExtractRequest,
};
use mypikpak_core::share::ShareRemote;
use mypikpak_desktop::platform::clock::SystemLocalOffset;
use mypikpak_domain::{
    cloud::{ArchiveExtractState, CloudTaskKind, CloudTaskState},
    drive::{EntryId, MutationOutcome},
    error::DomainError,
    session::AccountScope,
    share::{ShareExpiration, ShareId, SharePresetDays},
    time::{CalendarDate, parse_rfc3339_utc_ms},
    transfers::OperationId,
};
use mypikpak_provider_pikpak::{
    ApiTransport, LocalOffset, PikPakArchive, PikPakCloud, PikPakDrive,
};

use super::copy::{create_fixture, fixture_payload, random_nonce};
use super::p03_observer::{Observer, days_class};
use super::upload::{CONTROL_TIMEOUT, build_live_upload, run_bounded, run_whole, trash_folder};

const FIXTURE_FILE_NAME: &str = "p04-fixture.txt";
const POLL_INTERVAL: Duration = Duration::from_secs(2);
const CLOUD_POLL_BUDGET: Duration = Duration::from_secs(60);
const DECOMPRESS_POLL_BUDGET: Duration = Duration::from_secs(90);
const CORRUPT_ZIP_LEN: usize = 2048;

struct DesktopLocalOffset;

impl LocalOffset for DesktopLocalOffset {
    fn offset_secs(&self, date: CalendarDate) -> i32 {
        SystemLocalOffset.offset_secs(date)
    }
}

async fn bounded<T, F: Future<Output = Result<T, DomainError>>>(stage: &str, fut: F) -> Option<T> {
    match run_bounded(CONTROL_TIMEOUT, fut).await {
        Ok(Ok(val)) => Some(val),
        Ok(Err(err)) => {
            super::verdict(stage, &format!("FAIL ({err:?})"));
            None
        }
        Err(()) => {
            super::verdict(stage, "FAIL (timeout)");
            None
        }
    }
}

fn corrupt_zip_payload(nonce: u128) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(CORRUPT_ZIP_LEN);
    bytes.extend_from_slice(b"PK\x03\x04");
    let mut state = (nonce as u64) ^ ((nonce >> 64) as u64) ^ 0x9e37_79b9_7f4a_7c15;
    if state == 0 {
        state = 0x517c_c1b7_2722_0a95;
    }
    while bytes.len() < CORRUPT_ZIP_LEN {
        state = state.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = state;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^= z >> 31;
        let remaining = CORRUPT_ZIP_LEN - bytes.len();
        let chunk = z.to_le_bytes();
        bytes.extend_from_slice(&chunk[..remaining.min(chunk.len())]);
    }
    bytes
}

async fn readback_share<T: ApiTransport>(
    drive: &PikPakDrive<Arc<Observer<T>>>,
    observer: &Observer<T>,
    scope: &AccountScope,
    id: &ShareId,
    stage: &str,
    expected_days: &str,
    expected_date: Option<CalendarDate>,
) -> bool {
    let get_ok = bounded(stage, drive.get(scope, id)).await.is_some();
    let obs = observer.observed.lock().unwrap();
    let status = obs.share_list_statuses.last().copied().unwrap_or("unknown");
    if !get_ok {
        return false;
    }
    let row = obs
        .share_list_rows
        .iter()
        .rev()
        .find(|(sid, _, _)| sid == &id.0);
    let dclass = days_class(row.and_then(|r| r.1));
    let days_raw = row
        .and_then(|r| r.1)
        .map_or_else(|| "none".to_owned(), |d| d.to_string());
    let exp_at = row.and_then(|r| r.2.as_deref());
    let exp_present = exp_at.is_some();
    if let Some(custom) = expected_date {
        let matched = exp_at
            .and_then(|s| parse_rfc3339_utc_ms(Some(s)))
            .is_some_and(|ms| {
                let offset = SystemLocalOffset.offset_secs(custom);
                CalendarDate::from_local_unix_seconds(ms.div_euclid(1_000), offset) == custom
            });
        let ok = exp_present && matched;
        let tag = if ok { "PASS" } else { "FAIL" };
        let msg = format!(
            "{tag} status_class={status} expiration_days={dclass} days_raw={days_raw} expiration_at_present={exp_present} custom_date_matches={matched}"
        );
        super::verdict(stage, &msg);
        ok
    } else {
        let ok = dclass == expected_days;
        let tag = if ok { "PASS" } else { "FAIL" };
        let msg = format!(
            "{tag} status_class={status} expiration_days={dclass} days_raw={days_raw} expiration_at_present={exp_present}"
        );
        super::verdict(stage, &msg);
        ok
    }
}

struct ShareUpdateStep<'a> {
    update_stage: &'a str,
    readback_stage: &'a str,
    exp: ShareExpiration,
    expected_days: &'a str,
    expected_date: Option<CalendarDate>,
}

async fn update_and_readback<T: ApiTransport>(
    drive: &PikPakDrive<Arc<Observer<T>>>,
    observer: &Observer<T>,
    scope: &AccountScope,
    share_id: &ShareId,
    step: ShareUpdateStep<'_>,
) -> bool {
    if bounded(step.update_stage, drive.update(scope, share_id, &step.exp))
        .await
        .is_none()
    {
        return false;
    }
    let status = observer
        .observed
        .lock()
        .unwrap()
        .share_update_statuses
        .last()
        .copied()
        .unwrap_or("unknown");
    super::verdict(step.update_stage, &format!("PASS status_class={status}"));
    readback_share(
        drive,
        observer,
        scope,
        share_id,
        step.readback_stage,
        step.expected_days,
        step.expected_date,
    )
    .await
}

async fn run_share_update_check<T: ApiTransport>(
    drive: &PikPakDrive<Arc<Observer<T>>>,
    observer: &Observer<T>,
    scope: &AccountScope,
    file_id: &EntryId,
) -> bool {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let utc_today = CalendarDate::from_local_unix_seconds(now, 0);
    let today =
        CalendarDate::from_local_unix_seconds(now, SystemLocalOffset.offset_secs(utc_today));
    let custom_date = CalendarDate::from_epoch_days(today.to_epoch_days() + 5);

    let p7 = ShareExpiration::Preset {
        days: SharePresetDays::Seven,
    };
    let Some(created) = bounded(
        "p04.share.create",
        drive.create(scope, std::slice::from_ref(file_id), &p7, false),
    )
    .await
    else {
        return false;
    };
    let create_status = observer
        .observed
        .lock()
        .unwrap()
        .share_create_statuses
        .last()
        .copied()
        .unwrap_or("unknown");
    super::verdict(
        "p04.share.create",
        &format!("PASS status_class={create_status}"),
    );
    let share_id = created.record.id;

    let mut all_ok = update_and_readback(
        drive,
        observer,
        scope,
        &share_id,
        ShareUpdateStep {
            update_stage: "p04.share.update.custom5d",
            readback_stage: "p04.share.custom5d.readback",
            exp: ShareExpiration::Custom { date: custom_date },
            expected_days: "1",
            expected_date: Some(custom_date),
        },
    )
    .await;
    all_ok &= update_and_readback(
        drive,
        observer,
        scope,
        &share_id,
        ShareUpdateStep {
            update_stage: "p04.share.update.preset14",
            readback_stage: "p04.share.preset14.readback",
            exp: ShareExpiration::Preset {
                days: SharePresetDays::Fourteen,
            },
            expected_days: "14",
            expected_date: None,
        },
    )
    .await;

    if let Some(res) = bounded(
        "p04.share.revoke",
        drive.revoke(scope, std::slice::from_ref(&share_id)),
    )
    .await
    {
        let status = observer
            .observed
            .lock()
            .unwrap()
            .share_revoke_statuses
            .last()
            .copied()
            .unwrap_or("unknown");
        let ok = res.len() == 1 && res[0].outcome == MutationOutcome::Succeeded;
        all_ok &= ok;
        let tag = if ok { "PASS" } else { "FAIL" };
        super::verdict(
            "p04.share.revoke",
            &format!(
                "{tag} status_class={status} count={} all_ok={ok}",
                res.len()
            ),
        );
    } else {
        all_ok = false;
    }

    all_ok
}

fn is_cloud_terminal(state: CloudTaskState) -> bool {
    matches!(
        state,
        CloudTaskState::Completed | CloudTaskState::Failed | CloudTaskState::Removed
    )
}

async fn run_cloud_check<T: ApiTransport>(
    observer: Arc<Observer<T>>,
    scope: &AccountScope,
    root_id: &EntryId,
    nonce: u128,
) -> bool {
    let cloud = PikPakCloud::new(Arc::clone(&observer));
    let req = CloudCreateRequest {
        operation: OperationId(format!("live-p04-cloud-{nonce:032x}")),
        kind: CloudTaskKind::Url,
        text: Some("https://www.rfc-editor.org/rfc/rfc2549.txt".to_owned()),
        torrent_display: None,
        target_folder_id: Some(root_id.0.clone()),
    };
    let task_id = match run_bounded(CONTROL_TIMEOUT, cloud.create_task(scope, req)).await {
        Ok(Ok(receipt)) => {
            let obs = observer.observed.lock().unwrap();
            let status = obs.cloud_create_status.unwrap_or("unknown");
            let params_present = obs.cloud_create_has_params.unwrap_or(false);
            let present = !receipt.task_id.0.trim().is_empty();
            let ok = present && params_present;
            let tag = if ok { "PASS" } else { "FAIL" };
            super::verdict(
                "p04.cloud.create",
                &format!(
                    "{tag} status_class={status} params_present={params_present} task_id_present={present}"
                ),
            );
            ok.then_some(receipt.task_id)
        }
        Ok(Err(err)) => {
            let status = observer
                .observed
                .lock()
                .unwrap()
                .cloud_create_status
                .unwrap_or("none");
            super::verdict(
                "p04.cloud.create",
                &format!("FAIL status_class={status} ({err:?})"),
            );
            None
        }
        Err(()) => {
            super::verdict("p04.cloud.create", "FAIL (timeout)");
            None
        }
    };

    let Some(tid) = task_id else {
        super::verdict("p04.cloud.poll", "BLOCKED (no-task-id)");
        super::verdict("p04.cloud.delete", "BLOCKED (no-task-id)");
        return false;
    };

    let started = Instant::now();
    let (mut terminal, mut last) = (None, None);
    loop {
        let list_req = CloudListRequest {
            scope: CloudListScope::All,
            cursor: None,
        };
        if let Ok(Ok(page)) = run_bounded(CONTROL_TIMEOUT, cloud.list_tasks(scope, list_req)).await
            && let Some(rec) = page.tasks.iter().find(|t| t.task_id == tid)
        {
            last = Some(rec.state);
            if is_cloud_terminal(rec.state) {
                terminal = Some(rec.state);
            }
        }
        if let Ok(Ok(rec)) = run_bounded(CONTROL_TIMEOUT, cloud.get_task(scope, &tid)).await {
            last = Some(rec.state);
            if is_cloud_terminal(rec.state) {
                terminal = Some(rec.state);
            }
        }
        if terminal.is_some() || started.elapsed() >= CLOUD_POLL_BUDGET {
            break;
        }
        tokio::time::sleep(POLL_INTERVAL.min(CLOUD_POLL_BUDGET - started.elapsed())).await;
    }

    let poll_ok = match terminal {
        Some(state) => {
            super::verdict("p04.cloud.poll", &format!("PASS state={state:?}"));
            true
        }
        None => {
            super::verdict(
                "p04.cloud.poll",
                &format!("FAIL (budget-exhausted last_state={last:?})"),
            );
            false
        }
    };

    let delete_ok = bounded("p04.cloud.delete", cloud.remove_task_record(scope, &tid))
        .await
        .is_some();
    if delete_ok {
        super::verdict("p04.cloud.delete", "PASS delete_files=false");
    }
    poll_ok && delete_ok
}

async fn poll_decompress_failure<T: ApiTransport>(
    archive: &PikPakArchive<Arc<Observer<T>>>,
    scope: &AccountScope,
    operation: &OperationId,
) -> bool {
    let started = Instant::now();
    let mut last_state: Option<ArchiveExtractState> = None;
    loop {
        match run_bounded(
            CONTROL_TIMEOUT,
            archive.get_extract_status(scope, operation),
        )
        .await
        {
            Ok(Ok(status)) => {
                if last_state != Some(status.state) {
                    super::verdict(
                        "p04.decompress.extract.state",
                        &format!("state={:?}", status.state),
                    );
                    last_state = Some(status.state);
                }
                match status.state {
                    ArchiveExtractState::Extracting => {
                        let elapsed = started.elapsed();
                        if elapsed >= DECOMPRESS_POLL_BUDGET {
                            super::verdict("p04.decompress.extract", "FAIL (budget-exhausted)");
                            return false;
                        }
                        tokio::time::sleep(POLL_INTERVAL.min(DECOMPRESS_POLL_BUDGET - elapsed))
                            .await;
                    }
                    ArchiveExtractState::Failed => {
                        super::verdict("p04.decompress.extract", "PASS state=Failed");
                        return true;
                    }
                    other => {
                        super::verdict("p04.decompress.extract", &format!("FAIL state={other:?}"));
                        return false;
                    }
                }
            }
            Ok(Err(err)) => {
                super::verdict("p04.decompress.extract", &format!("FAIL ({err:?})"));
                return false;
            }
            Err(()) => {
                super::verdict("p04.decompress.extract", "FAIL (timeout)");
                return false;
            }
        }
    }
}

async fn run_decompress_failure_check<T: ApiTransport + 'static>(
    transport: Arc<T>,
    observer: Arc<Observer<T>>,
    scope: &AccountScope,
    root_id: &EntryId,
    nonce: u128,
) -> bool {
    let Some(upload) = build_live_upload(Arc::clone(&transport), "live-p04-zip-h") else {
        super::verdict("p04.decompress.upload", "FAIL (oss-init)");
        return false;
    };
    let zip_bytes = corrupt_zip_payload(nonce);
    let zip_name = format!("broken-{nonce:032x}.zip");
    let op_upload = OperationId(format!("live-p04-broken-zip-{nonce:032x}"));
    let Some(receipt) = run_whole(&upload, scope, root_id, &zip_bytes, zip_name, op_upload).await
    else {
        super::verdict("p04.decompress.upload", "FAIL (whole-upload-failed)");
        return false;
    };
    super::verdict(
        "p04.decompress.upload",
        &format!("PASS bytes={}", zip_bytes.len()),
    );

    let archive = PikPakArchive::new(Arc::clone(&observer));
    let archive_id = receipt.remote_entry_id.0;
    let list_req = ArchiveListRequest {
        archive_file_id: archive_id.clone(),
        inner_path: String::new(),
        cursor: None,
        password: None,
    };
    let page = match run_bounded(CONTROL_TIMEOUT, archive.list_entries(scope, list_req)).await {
        Ok(Ok(page)) => {
            let obs = observer.observed.lock().unwrap();
            let ds = &obs.decompress_statuses;
            let (dstat, dhttp) = if ds.len() >= 2 {
                (ds[ds.len() - 1].as_str(), ds[ds.len() - 2].as_str())
            } else {
                ("none", "none")
            };
            let msg = format!(
                "PASS entries={} default_dest={} decompress_status={dstat} http={dhttp}",
                page.entries.len(),
                page.uses_default_destination
            );
            super::verdict("p04.decompress.list", &msg);
            page
        }
        Ok(Err(err)) => {
            let ds = observer
                .observed
                .lock()
                .unwrap()
                .decompress_statuses
                .clone();
            let (dstat, dhttp) = if ds.len() >= 2 {
                (ds[ds.len() - 1].as_str(), ds[ds.len() - 2].as_str())
            } else {
                ("none", "none")
            };
            super::verdict(
                "p04.decompress.list",
                &format!("INFO (error={err:?} decompress_status={dstat} http={dhttp})"),
            );
            return true;
        }
        Err(()) => {
            super::verdict("p04.decompress.list", "FAIL (timeout)");
            return false;
        }
    };

    let op_extract = OperationId(format!("live-p04-extract-{nonce:032x}"));
    let extract_req = ExtractRequest {
        operation: op_extract.clone(),
        archive_file_id: archive_id,
        target_folder_id: (!page.uses_default_destination).then(|| root_id.0.clone()),
        selected_paths: Vec::new(),
        password: None,
    };
    match run_bounded(CONTROL_TIMEOUT, archive.start_extract(scope, extract_req)).await {
        Ok(Ok(r)) if !r.extract_id.is_empty() => {
            super::verdict("p04.decompress.extract.submit", "PASS")
        }
        Ok(Ok(_)) => {
            super::verdict("p04.decompress.extract.submit", "FAIL (empty-extract-id)");
            return false;
        }
        Ok(Err(err)) => {
            super::verdict("p04.decompress.extract.submit", &format!("FAIL ({err:?})"));
            return false;
        }
        Err(()) => {
            super::verdict("p04.decompress.extract.submit", "FAIL (timeout)");
            return false;
        }
    }

    poll_decompress_failure(&archive, scope, &op_extract).await
}

pub(crate) async fn run_p04_check<T: ApiTransport + 'static>(
    scope: &AccountScope,
    drive: &PikPakDrive<Arc<T>>,
    transport: Arc<T>,
) -> bool {
    let Some(nonce) = random_nonce() else {
        super::verdict("p04.fixtures", "FAIL (random-source)");
        return false;
    };
    let root_name = format!("p04_verify_{nonce:032x}");
    let Some(root) = create_fixture(drive, scope, None, &root_name, "p04.root.create").await else {
        super::verdict(
            "p04.cleanup.note",
            "no mutation attempted; inspect root for a leftover p04_verify_ folder",
        );
        return false;
    };

    let uploaded = match build_live_upload(Arc::clone(&transport), "live-p04-h") {
        Some(upload) => {
            let payload = fixture_payload(nonce);
            let op = OperationId(format!("live-p04-upload-{nonce:032x}"));
            let receipt = run_whole(
                &upload,
                scope,
                &root.id,
                &payload,
                FIXTURE_FILE_NAME.to_owned(),
                op,
            )
            .await;
            let msg = receipt.as_ref().map_or_else(
                || "FAIL (whole-upload-failed)".to_owned(),
                |_| format!("PASS bytes={}", payload.len()),
            );
            super::verdict("p04.upload", &msg);
            receipt
        }
        None => {
            super::verdict("p04.upload", "FAIL (oss-init)");
            None
        }
    };

    let observer = Arc::new(Observer::new(Arc::clone(&transport)));
    let p04_drive =
        PikPakDrive::new(Arc::clone(&observer)).with_local_offset(Arc::new(DesktopLocalOffset));

    let share_ok = match &uploaded {
        Some(receipt) => {
            run_share_update_check(&p04_drive, &observer, scope, &receipt.remote_entry_id).await
        }
        None => {
            super::verdict("p04.share", "BLOCKED (fixture-upload-failed)");
            false
        }
    };
    let cloud_ok = run_cloud_check(Arc::clone(&observer), scope, &root.id, nonce).await;
    let decompress_ok = run_decompress_failure_check(
        Arc::clone(&transport),
        Arc::clone(&observer),
        scope,
        &root.id,
        nonce,
    )
    .await;

    // Recoverable cleanup only: move the root probe folder to trash (no purge).
    let cleanup_ok = trash_folder(drive, scope, &root.id, "p04.cleanup.trash").await;
    if !cleanup_ok {
        super::verdict(
            "p04.cleanup.note",
            "inspect root for a leftover p04_verify_ folder",
        );
    }

    let all_ok = uploaded.is_some() && share_ok && cloud_ok && decompress_ok && cleanup_ok;
    super::verdict("p04.verdict", if all_ok { "PASS" } else { "FAIL" });
    all_ok
}
