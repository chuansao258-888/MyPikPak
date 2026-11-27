use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use mypikpak_core::cloud::ports::{ArchiveListRequest, ArchiveRemote, ExtractRequest};
use mypikpak_domain::{
    cloud::ArchiveExtractState, drive::EntryId, session::AccountScope, transfers::OperationId,
};
use mypikpak_provider_pikpak::{ApiTransport, PikPakArchive};

use super::p03_observer::Observer;
use super::upload::{CONTROL_TIMEOUT, build_live_upload, run_bounded, run_whole};
use super::verdict;

const POLL_INTERVAL: Duration = Duration::from_secs(2);
const DECOMPRESS_POLL_BUDGET: Duration = Duration::from_secs(90);
const CORRUPT_ZIP_LEN: usize = 2048;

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
                    verdict(
                        "p04.decompress.extract.state",
                        &format!("state={:?}", status.state),
                    );
                    last_state = Some(status.state);
                }
                match status.state {
                    ArchiveExtractState::Extracting => {
                        let elapsed = started.elapsed();
                        if elapsed >= DECOMPRESS_POLL_BUDGET {
                            verdict("p04.decompress.extract", "FAIL (budget-exhausted)");
                            return false;
                        }
                        tokio::time::sleep(POLL_INTERVAL.min(DECOMPRESS_POLL_BUDGET - elapsed))
                            .await;
                    }
                    ArchiveExtractState::Failed => {
                        verdict("p04.decompress.extract", "PASS state=Failed");
                        return true;
                    }
                    other => {
                        verdict("p04.decompress.extract", &format!("FAIL state={other:?}"));
                        return false;
                    }
                }
            }
            Ok(Err(err)) => {
                verdict("p04.decompress.extract", &format!("FAIL ({err:?})"));
                return false;
            }
            Err(()) => {
                verdict("p04.decompress.extract", "FAIL (timeout)");
                return false;
            }
        }
    }
}

pub(crate) async fn run_decompress_failure_check<T: ApiTransport + 'static>(
    transport: Arc<T>,
    observer: Arc<Observer<T>>,
    scope: &AccountScope,
    root_id: &EntryId,
    nonce: u128,
) -> bool {
    let Some(upload) = build_live_upload(Arc::clone(&transport), "live-p04-zip-h") else {
        verdict("p04.decompress.upload", "FAIL (oss-init)");
        return false;
    };
    let zip_bytes = corrupt_zip_payload(nonce);
    let zip_name = format!("broken-{nonce:032x}.zip");
    let op_upload = OperationId(format!("live-p04-broken-zip-{nonce:032x}"));
    let Some(receipt) = run_whole(&upload, scope, root_id, &zip_bytes, zip_name, op_upload).await
    else {
        verdict("p04.decompress.upload", "FAIL (whole-upload-failed)");
        return false;
    };
    verdict(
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
            verdict("p04.decompress.list", &msg);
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
            verdict(
                "p04.decompress.list",
                &format!("INFO (error={err:?} decompress_status={dstat} http={dhttp})"),
            );
            return true;
        }
        Err(()) => {
            verdict("p04.decompress.list", "FAIL (timeout)");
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
        Ok(Ok(r)) if !r.extract_id.is_empty() => verdict("p04.decompress.extract.submit", "PASS"),
        Ok(Ok(_)) => {
            verdict("p04.decompress.extract.submit", "FAIL (empty-extract-id)");
            return false;
        }
        Ok(Err(err)) => {
            verdict("p04.decompress.extract.submit", &format!("FAIL ({err:?})"));
            return false;
        }
        Err(()) => {
            verdict("p04.decompress.extract.submit", "FAIL (timeout)");
            return false;
        }
    }

    poll_decompress_failure(&archive, scope, &op_extract).await
}
