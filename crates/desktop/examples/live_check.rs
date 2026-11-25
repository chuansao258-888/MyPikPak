// P02 phase-1 live verification harness. NOT a test: it hits the real PikPak
// account using the persisted session and prints ONLY sanitized verdicts
// (PASS/FAIL/EMPTY + counts) — never tokens, ids, names or links. Gated by
// MYPIKPAK_LIVE=1; without it the binary does nothing (safe in CI).
use std::{env, path::PathBuf, sync::Arc};

use mypikpak_core::cloud::ports::{CloudListRequest, CloudListScope, CloudRemote};
use mypikpak_core::session::CredentialStore;
use mypikpak_core::share::ShareRemote;
use mypikpak_core::trash::TrashRemote;
use mypikpak_domain::drive::FilterCategory;
use mypikpak_domain::share::{ShareListQuery, ShareSort, ShareStatusFilter};
use mypikpak_domain::trash::TrashListQuery;
use mypikpak_provider_pikpak::{
    HttpApiTransport, PikPakCloud, PikPakDrive,
    auth::{CaptchaService, RefreshContext, SystemClock, TokenHub, normalize_device_id},
    http_port::{HttpPort, ReqwestHttpPort},
    identity,
};

fn data_dir() -> PathBuf {
    env::var_os("APPDATA")
        .map(PathBuf::from)
        .expect("APPDATA")
        .join("com.mypikpak.dev")
}

fn verdict(op: &str, result: &str) {
    println!("LIVE {op}: {result}");
}

fn main() {
    if env::var("MYPIKPAK_LIVE").as_deref() != Ok("1") {
        println!("live check skipped (set MYPIKPAK_LIVE=1)");
        return;
    }
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("tokio runtime");
    runtime.block_on(run());
}

async fn run() {
    let subject = match identity::load() {
        Ok(identity) => Arc::new(identity),
        Err(_) => {
            verdict("bootstrap", "BLOCKED (identity unavailable)");
            return;
        }
    };
    let store = mypikpak_desktop::platform::credentials::WindowsCredentialStore::new(data_dir());
    let record = match CredentialStore::load(&store).await {
        Ok(Some(record)) => record,
        _ => {
            verdict("bootstrap", "BLOCKED (no stored session; log in first)");
            return;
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
        None,
        Arc::new(SystemClock),
    ));
    match hub
        .refresh_for_port(&record.account_scope, &record.refresh_token)
        .await
    {
        Ok(_) => verdict("auth.refresh", "PASS"),
        Err(error) => {
            verdict("auth.refresh", &format!("FAIL ({error:?})"));
            return;
        }
    }
    let captcha = Arc::new(CaptchaService::new(
        Arc::clone(&http),
        Arc::clone(&subject),
        device.clone(),
        Arc::new(SystemClock),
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
    let cloud = PikPakCloud::new(transport);

    match drive
        .list_trash(
            &scope,
            &TrashListQuery {
                cursor: None,
                filter_category: FilterCategory::All,
                sort_direction: Default::default(),
            },
        )
        .await
    {
        Ok(page) => verdict(
            "trash.list",
            &format!(
                "PASS items={} next={}",
                page.items.len(),
                page.next_cursor.is_some()
            ),
        ),
        Err(error) => verdict("trash.list", &format!("FAIL ({error:?})")),
    }

    let mut share_id = None;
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

    let mut task_id = None;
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
}
