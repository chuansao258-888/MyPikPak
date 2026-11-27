// P03 live_check mode (gated by MYPIKPAK_LIVE=1 + MYPIKPAK_LIVE_P03=1).
// Verifies API-I31 (share Preset 7 + Custom +3d with SystemLocalOffset,
// readback, revoke), API-I32 (cloud create + CLD-02/03 poll + CLD-06 delete),
// API-I33 (Recent facet), and API-I34 (media JWT/URL-expiry wire facts).
// Cleanup: single-id trash of `p03_verify_<nonce>` only (no permanent delete).
// Prints ONLY sanitized verdicts — never tokens, ids, names, URLs or bodies.

use std::collections::BTreeSet;
use std::future::Future;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use mypikpak_core::cloud::ports::{
    CloudCreateRequest, CloudListRequest, CloudListScope, CloudRemote,
};
use mypikpak_core::drive::DriveRemote;
use mypikpak_core::playback::PlaybackRemote;
use mypikpak_core::share::{ShareRemote, TokenSource};
use mypikpak_desktop::platform::clock::SystemLocalOffset;
use mypikpak_domain::{
    cloud::{CloudTaskKind, CloudTaskState},
    drive::{
        DriveEntry, DriveFacet, DriveFacetQuery, DriveListQuery, EntryCategory, EntryId,
        FilterCategory, MutationOutcome, SortDirection, SortField,
    },
    error::DomainError,
    session::AccountScope,
    share::{
        ShareExpiration, ShareId, ShareListQuery, SharePresetDays, ShareSort, ShareStatusFilter,
    },
    time::{CalendarDate, parse_rfc3339_utc_ms},
    transfers::OperationId,
};
use mypikpak_provider_pikpak::{
    ApiTransport, LocalOffset, PikPakCloud, PikPakDrive, PikPakPlayback,
};

use super::copy::{create_fixture, fixture_payload, random_nonce};
use super::upload::{CONTROL_TIMEOUT, build_live_upload, run_bounded, run_whole, trash_folder};

#[path = "p03_observer.rs"]
mod p03_observer;
use p03_observer::{Observer, days_class};

const FIXTURE_FILE_NAME: &str = "p03-fixture.txt";
const POLL_INTERVAL: Duration = Duration::from_secs(2);
const POLL_BUDGET: Duration = Duration::from_secs(60);
const RECENT_MAX_AGE_SECS: i64 = 31 * 86_400;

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

async fn readback_share<T: ApiTransport>(
    drive: &PikPakDrive<Arc<Observer<T>>>,
    obs_wrap: &Observer<T>,
    scope: &AccountScope,
    id: &ShareId,
    stage: &str,
    expected_days: &str,
    expected_date: Option<CalendarDate>,
) -> bool {
    if bounded(stage, drive.get(scope, id)).await.is_none() {
        return false;
    }
    let obs = obs_wrap.observed.lock().unwrap();
    let row = obs
        .share_list_rows
        .iter()
        .rev()
        .find(|(sid, _, _)| sid == &id.0);
    let dclass = days_class(row.and_then(|r| r.1));
    let exp_at = row.and_then(|r| r.2.as_deref());
    let exp_present = exp_at.is_some();
    if let Some(custom) = expected_date {
        let matched = exp_at
            .and_then(|s| parse_rfc3339_utc_ms(Some(s)))
            .is_some_and(|ms| {
                let offset = SystemLocalOffset.offset_secs(custom);
                CalendarDate::from_local_unix_seconds(ms.div_euclid(1_000), offset) == custom
            });
        let ok = dclass == expected_days && exp_present && matched;
        let tag = if ok { "PASS" } else { "FAIL" };
        let msg = format!(
            "{tag} expiration_days={dclass} expiration_at_present={exp_present} custom_date_matches={matched}"
        );
        super::verdict(stage, &msg);
        ok
    } else {
        let ok = dclass == expected_days;
        let tag = if ok { "PASS" } else { "FAIL" };
        super::verdict(
            stage,
            &format!("{tag} expiration_days={dclass} expiration_at_present={exp_present}"),
        );
        ok
    }
}

async fn run_share_check<T: ApiTransport>(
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
    let custom_date = CalendarDate::from_epoch_days(today.to_epoch_days() + 3);
    let mut created_ids: Vec<ShareId> = Vec::new();
    let mut all_ok = true;

    let mut create_one = async |stage: &str, exp: ShareExpiration| -> Option<ShareId> {
        let created = bounded(
            stage,
            drive.create(scope, std::slice::from_ref(file_id), &exp, false),
        )
        .await?;
        let status = observer
            .observed
            .lock()
            .unwrap()
            .share_create_statuses
            .last()
            .copied()
            .unwrap_or("unknown");
        super::verdict(stage, &format!("PASS status={status}"));
        created_ids.push(created.record.id.clone());
        Some(created.record.id)
    };

    let p7 = ShareExpiration::Preset {
        days: SharePresetDays::Seven,
    };
    let preset_id = create_one("p03.share.preset7.create", p7).await;
    let custom_id = create_one(
        "p03.share.custom3d.create",
        ShareExpiration::Custom { date: custom_date },
    )
    .await;
    all_ok &= preset_id.is_some() && custom_id.is_some();

    if !created_ids.is_empty() {
        let q = ShareListQuery {
            cursor: None,
            filter: ShareStatusFilter::All,
            sort: ShareSort::Created,
        };
        all_ok &= bounded("p03.share.list", drive.list(scope, &q))
            .await
            .is_some();
    }
    if let Some(id) = &preset_id {
        all_ok &= readback_share(
            drive,
            observer,
            scope,
            id,
            "p03.share.preset7.readback",
            "7",
            None,
        )
        .await;
    }
    if let Some(id) = &custom_id {
        all_ok &= readback_share(
            drive,
            observer,
            scope,
            id,
            "p03.share.custom3d.readback",
            "1",
            Some(custom_date),
        )
        .await;
    }
    if !created_ids.is_empty() {
        if let Some(res) = bounded("p03.share.revoke", drive.revoke(scope, &created_ids)).await {
            let ok = res.len() == created_ids.len()
                && res.iter().all(|r| r.outcome == MutationOutcome::Succeeded);
            all_ok &= ok;
            let tag = if ok { "PASS" } else { "FAIL" };
            super::verdict(
                "p03.share.revoke",
                &format!("{tag} count={} all_ok={ok}", res.len()),
            );
        } else {
            all_ok = false;
        }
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
        operation: OperationId(format!("live-p03-cloud-{nonce:032x}")),
        kind: CloudTaskKind::Url,
        text: Some("https://www.example.com/".to_owned()),
        torrent_display: None,
        target_folder_id: Some(root_id.0.clone()),
    };
    let task_id = match run_bounded(CONTROL_TIMEOUT, cloud.create_task(scope, req)).await {
        Ok(Ok(receipt)) => {
            let status = observer
                .observed
                .lock()
                .unwrap()
                .cloud_create_status
                .unwrap_or("unknown");
            let present = !receipt.task_id.0.trim().is_empty();
            let tag = if present { "PASS" } else { "FAIL" };
            super::verdict(
                "p03.cloud.create",
                &format!("{tag} status_class={status} task_id_present={present}"),
            );
            present.then_some(receipt.task_id)
        }
        Ok(Err(err)) => {
            let status = observer
                .observed
                .lock()
                .unwrap()
                .cloud_create_status
                .unwrap_or("none");
            super::verdict(
                "p03.cloud.create",
                &format!("FAIL status_class={status} ({err:?})"),
            );
            None
        }
        Err(()) => {
            super::verdict("p03.cloud.create", "FAIL (timeout)");
            None
        }
    };

    let Some(tid) = task_id else {
        super::verdict("p03.cloud.poll", "BLOCKED (no-task-id)");
        super::verdict("p03.cloud.delete", "BLOCKED (no-task-id)");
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
        if terminal.is_some() || started.elapsed() >= POLL_BUDGET {
            break;
        }
        tokio::time::sleep(POLL_INTERVAL.min(POLL_BUDGET - started.elapsed())).await;
    }

    let poll_ok = match terminal {
        Some(state) => {
            super::verdict("p03.cloud.poll", &format!("PASS phase={state:?}"));
            true
        }
        None => {
            super::verdict(
                "p03.cloud.poll",
                &format!("FAIL (budget-exhausted last_phase={last:?})"),
            );
            false
        }
    };

    let delete_ok = bounded("p03.cloud.delete", cloud.remove_task_record(scope, &tid))
        .await
        .is_some();
    if delete_ok {
        super::verdict("p03.cloud.delete", "PASS delete_files=false");
    }
    poll_ok && delete_ok
}

async fn run_recent_check<T: ApiTransport>(
    drive: &PikPakDrive<Arc<Observer<T>>>,
    observer: &Observer<T>,
    scope: &AccountScope,
) -> (bool, Vec<DriveEntry>) {
    let query = DriveFacetQuery {
        facet: DriveFacet::Recent,
        filter_category: FilterCategory::All,
        sort_field: SortField::ModifiedAt,
        sort_direction: SortDirection::Desc,
        cursor: None,
    };
    let Some(page) = bounded("p03.recent", drive.list_facet(scope, &query)).await else {
        return (false, Vec::new());
    };
    let now_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0);
    let cutoff_ms = now_ms - RECENT_MAX_AGE_SECS * 1_000;
    let obs = observer.observed.lock().unwrap();
    let status = obs.recent_statuses.last().copied().unwrap_or("unknown");
    let within_31d = obs.recent_created_times.iter().all(|ct| {
        ct.as_deref()
            .and_then(|s| parse_rfc3339_utc_ms(Some(s)))
            .is_some_and(|ms| ms >= cutoff_ms)
    });
    let terminated = page.next_cursor.is_none();
    let ok = within_31d && terminated;
    let tag = if ok { "PASS" } else { "FAIL" };
    let msg = format!(
        "{tag} status={status} items={} all_within_31d={within_31d} paging_terminated={terminated}",
        page.items.len()
    );
    super::verdict("p03.recent", &msg);
    (ok, page.items)
}

async fn run_media_check<T: ApiTransport>(
    drive: &PikPakDrive<Arc<Observer<T>>>,
    observer: Arc<Observer<T>>,
    scope: &AccountScope,
    recent_items: &[DriveEntry],
) -> bool {
    let mut video = recent_items
        .iter()
        .find(|e| e.category == EntryCategory::Video)
        .cloned();
    if video.is_none() {
        let root_query = DriveListQuery {
            filter_category: FilterCategory::Video,
            folders_first: false,
            ..Default::default()
        };
        if let Ok(Ok(page)) =
            run_bounded(CONTROL_TIMEOUT, drive.list_directory(scope, &root_query)).await
        {
            video = page
                .items
                .into_iter()
                .find(|e| e.category == EntryCategory::Video);
        }
    }
    let Some(video_entry) = video else {
        super::verdict("p03.media", "SKIP (no video)");
        return true;
    };

    let token_source: TokenSource = Arc::new(|| Some("live-p03-media".to_owned()));
    let playback = PikPakPlayback::new(Arc::clone(&observer), token_source);
    let Some(desc) = bounded("p03.media", playback.resolve(scope, &video_entry.id)).await else {
        return false;
    };
    let obs = observer.observed.lock().unwrap();
    let jwt_present = obs
        .media_expiries
        .iter()
        .any(|entry| entry.jwt_exp.is_some());
    let expire_kinds = obs
        .media_expiries
        .iter()
        .map(|entry| entry.expire_kind)
        .collect::<BTreeSet<_>>();
    let both_present = obs
        .media_expiries
        .iter()
        .any(|entry| entry.jwt_exp.is_some() && entry.expire_secs.is_some());
    let jwt_earlier = obs.media_expiries.iter().any(|entry| {
        matches!((entry.jwt_exp, entry.expire_secs), (Some(jwt), Some(expire)) if jwt < expire)
    });
    let lead_hours = obs
        .media_expiries
        .iter()
        .find_map(|entry| match (entry.jwt_exp, entry.expire_secs) {
            (Some(jwt), Some(expire)) => {
                let seconds = i128::from(expire) - i128::from(jwt);
                Some(if seconds >= 0 {
                    (seconds + 1_800) / 3_600
                } else {
                    (seconds - 1_800) / 3_600
                })
            }
            _ => None,
        })
        .map_or_else(|| "n/a".to_owned(), |hours| hours.to_string());
    let kinds = expire_kinds.into_iter().collect::<Vec<_>>().join(",");
    let ok = jwt_present;
    let tag = if ok { "PASS" } else { "FAIL" };
    let msg = format!(
        "{tag} variants={} jwt_present={jwt_present} expire_kinds=[{kinds}] both_present={both_present} jwt_earlier={jwt_earlier} lead_hours={lead_hours}",
        desc.variants.len()
    );
    super::verdict("p03.media", &msg);
    ok
}

pub(crate) async fn run_p03_check<T: ApiTransport + 'static>(
    scope: &AccountScope,
    drive: &PikPakDrive<Arc<T>>,
    transport: Arc<T>,
) -> bool {
    let Some(nonce) = random_nonce() else {
        super::verdict("p03.fixtures", "FAIL (random-source)");
        return false;
    };
    let root_name = format!("p03_verify_{nonce:032x}");
    let Some(root) = create_fixture(drive, scope, None, &root_name, "p03.root.create").await else {
        super::verdict(
            "p03.cleanup.note",
            "no mutation attempted; inspect root for a leftover p03_verify_ folder",
        );
        return false;
    };

    let uploaded = match build_live_upload(Arc::clone(&transport), "live-p03-h") {
        Some(upload) => {
            let payload = fixture_payload(nonce);
            let op = OperationId(format!("live-p03-upload-{nonce:032x}"));
            let receipt = run_whole(
                &upload,
                scope,
                &root.id,
                &payload,
                FIXTURE_FILE_NAME.to_owned(),
                op,
            )
            .await;
            let msg = if receipt.is_some() {
                format!("PASS bytes={}", payload.len())
            } else {
                "FAIL (whole-upload-failed)".to_owned()
            };
            super::verdict("p03.upload", &msg);
            receipt
        }
        None => {
            super::verdict("p03.upload", "FAIL (oss-init)");
            None
        }
    };

    let observer = Arc::new(Observer::new(Arc::clone(&transport)));
    let p03_drive =
        PikPakDrive::new(Arc::clone(&observer)).with_local_offset(Arc::new(DesktopLocalOffset));

    let share_ok = match &uploaded {
        Some(receipt) => {
            run_share_check(&p03_drive, &observer, scope, &receipt.remote_entry_id).await
        }
        None => {
            super::verdict("p03.share", "BLOCKED (fixture-upload-failed)");
            false
        }
    };
    let cloud_ok = run_cloud_check(Arc::clone(&observer), scope, &root.id, nonce).await;
    let (recent_ok, recent_items) = run_recent_check(&p03_drive, &observer, scope).await;
    let media_ok = run_media_check(&p03_drive, Arc::clone(&observer), scope, &recent_items).await;

    // Recoverable cleanup only: move the root probe folder to trash (no purge).
    let cleanup_ok = trash_folder(drive, scope, &root.id, "p03.cleanup.trash").await;
    if !cleanup_ok {
        super::verdict(
            "p03.cleanup.note",
            "inspect root for a leftover p03_verify_ folder",
        );
    }
    uploaded.is_some() && share_ok && cloud_ok && recent_ok && media_ok && cleanup_ok
}
