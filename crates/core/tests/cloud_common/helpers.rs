use std::time::Duration;

use tokio::sync::mpsc;

use super::*;

pub fn line(
    index: u32,
    kind: CloudTaskKind,
    text: Option<&str>,
    torrent: Option<&str>,
    operation: &str,
) -> CloudCreateLine {
    CloudCreateLine {
        index,
        kind,
        text: text.map(str::to_string),
        torrent_display_name: torrent.map(str::to_string),
        operation_id: OperationId(operation.into()),
    }
}

pub fn input(request_id: &str, lines: Vec<CloudCreateLine>) -> CloudCreateInput {
    CloudCreateInput {
        request_id: request_id.into(),
        target_folder_id: None,
        lines,
    }
}

pub fn task(id: &str, state: CloudTaskState, progress: u32, size: u64) -> CloudTaskRecord {
    CloudTaskRecord {
        task_id: CloudTaskId(id.into()),
        kind: CloudTaskKind::Url,
        state,
        file_name: format!("{id}.bin"),
        size_bytes: Some(size),
        progress_permille: progress,
        created_at_unix_ms: None,
        error_code: None,
    }
}

pub fn entry(path: &str, directory: bool, size: u64) -> ArchiveEntry {
    ArchiveEntry {
        path: path.into(),
        is_directory: directory,
        size_bytes: size,
        modified_at_unix_ms: None,
    }
}

pub async fn next_snapshot(events: &mut mpsc::Receiver<CloudEvent>) -> CloudSnapshot {
    let event = tokio::time::timeout(Duration::from_secs(5), events.recv())
        .await
        .expect("cloud snapshot timed out")
        .expect("cloud subscription closed");
    match event {
        CloudEvent::Snapshot(snapshot) => snapshot,
    }
}

pub async fn no_snapshot(events: &mut mpsc::Receiver<CloudEvent>) {
    assert!(
        tokio::time::timeout(Duration::from_millis(200), events.recv())
            .await
            .is_err(),
        "unexpected cloud snapshot"
    );
}

pub fn row_has_secret(row: &Submission, secret: &str) -> bool {
    row.digest.contains(secret)
        || row.key.contains(secret)
        || row.request_id.contains(secret)
        || row.remote_ids.iter().any(|value| value.contains(secret))
        || row
            .extract_id
            .as_deref()
            .is_some_and(|value| value.contains(secret))
}
