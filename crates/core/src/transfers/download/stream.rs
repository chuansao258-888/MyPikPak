use std::sync::Arc;

use mypikpak_domain::{
    error::DomainError,
    transfers::{DownloadSourceKind, FileIdentity, StagingFile, TransferId},
};
use tokio::sync::oneshot;

use crate::transfers::{
    engine::core::WorkerReport,
    ports::{StagingWriter, TransferRemote},
    state::{MAX_CHUNK_BYTES, WRITE_BUFFER_BYTES},
};

use super::worker::WorkerContext;

pub(super) async fn flush_append_buffer(
    writer: &mut Box<dyn StagingWriter>,
    buffer: &mut Vec<u8>,
) -> Result<(), DomainError> {
    if !buffer.is_empty() {
        writer.append(buffer).await?;
        buffer.clear();
    }
    Ok(())
}

pub(super) async fn resolve_valid_source(
    context: &WorkerContext,
    remote: &Arc<dyn TransferRemote>,
    identity: &mut String,
    total: &mut u64,
    has_progress: bool,
) -> Result<
    (
        mypikpak_domain::transfers::DownloadSource,
        mypikpak_domain::transfers::DownloadSourceToken,
    ),
    WorkerReport,
> {
    let id = &context.task.transfer_id;
    let attempt = context.attempt;
    let account = &context.task.account_scope;
    let mut refreshed = false;
    loop {
        let mut source = match remote
            .resolve_source(account, &context.task.source_entry_id)
            .await
        {
            Ok(source) => source,
            Err(DomainError::TransferSourceExpired) if !refreshed => {
                refreshed = true;
                continue;
            }
            Err(error) => {
                return Err(WorkerReport::Failed {
                    id: id.clone(),
                    attempt,
                    error,
                });
            }
        };
        if source.kind != DownloadSourceKind::File {
            return Err(WorkerReport::Failed {
                id: id.clone(),
                attempt,
                error: DomainError::InvalidInput,
            });
        }
        let Some(source_size) = source.size_bytes else {
            return Err(WorkerReport::Failed {
                id: id.clone(),
                attempt,
                error: DomainError::DriveInvalidResponse,
            });
        };
        if source.identity != *identity || source_size != *total {
            if has_progress {
                return Err(WorkerReport::SourceMismatch {
                    id: id.clone(),
                    attempt,
                });
            }
            *identity = source.identity.clone();
            *total = source_size;
            let (reply, persisted) = oneshot::channel();
            let _ = context.reports.send(WorkerReport::IdentityAdopted {
                id: id.clone(),
                attempt,
                identity: identity.clone(),
                total: *total,
                reply,
            });
            if !persisted.await.unwrap_or(false) {
                return Err(WorkerReport::Failed {
                    id: id.clone(),
                    attempt,
                    error: DomainError::StorageFailed,
                });
            }
        }
        if source.expires_at_ms <= context.clock.now_ms() {
            if refreshed {
                return Err(WorkerReport::Failed {
                    id: id.clone(),
                    attempt,
                    error: DomainError::TransferSourceExpired,
                });
            }
            refreshed = true;
            continue;
        }
        let Some(token) = source.token.take() else {
            return Err(WorkerReport::Failed {
                id: id.clone(),
                attempt,
                error: DomainError::DriveInvalidResponse,
            });
        };
        return Ok((source, token));
    }
}

pub(super) async fn stopped_report(
    mut writer: Box<dyn StagingWriter>,
    id: TransferId,
    attempt: u64,
    bytes: u64,
) -> WorkerReport {
    let synced = writer.sync_data().await;
    let closed = writer.close().await;
    match synced.and(closed) {
        Ok(()) => WorkerReport::Stopped { id, attempt, bytes },
        Err(error) => WorkerReport::Failed { id, attempt, error },
    }
}

pub(super) async fn run_single_stream(
    context: &mut WorkerContext,
    staging: &StagingFile,
    offset: u64,
    total: u64,
    mut stream: mypikpak_domain::transfers::DownloadStream,
) -> Result<(u64, Option<FileIdentity>), Option<WorkerReport>> {
    let id = context.task.transfer_id.clone();
    let attempt = context.attempt;
    let mut writer = match context.files.open_append(&staging.path, offset).await {
        Ok(writer) => writer,
        Err(error) => {
            return Err(Some(WorkerReport::Failed { id, attempt, error }));
        }
    };
    let mut buffer = Vec::with_capacity(WRITE_BUFFER_BYTES.min((total - offset) as usize + 1));
    let mut transferred = offset;
    while transferred < total {
        let want = MAX_CHUNK_BYTES.min(total - transferred);
        let grant = tokio::select! {
            grant = context.rate.acquire(want) => grant,
            _ = context.stop.recv() => {
                if let Err(error) = flush_append_buffer(&mut writer, &mut buffer).await {
                    let _ = writer.close().await;
                    return Err(Some(WorkerReport::Failed { id, attempt, error }));
                }
                let report = stopped_report(writer, id, attempt, transferred).await;
                return Err(Some(report));
            }
        };
        let chunk = tokio::select! {
            chunk = stream.chunks.next_chunk(grant) => chunk,
            _ = context.stop.recv() => {
                if let Err(error) = flush_append_buffer(&mut writer, &mut buffer).await {
                    let _ = writer.close().await;
                    return Err(Some(WorkerReport::Failed { id, attempt, error }));
                }
                let report = stopped_report(writer, id, attempt, transferred).await;
                return Err(Some(report));
            }
        };
        let bytes = match chunk {
            Ok(Some(bytes)) if !bytes.is_empty() && bytes.len() as u64 <= grant => bytes,
            Ok(_) => {
                let _ = flush_append_buffer(&mut writer, &mut buffer).await;
                let _ = writer.close().await;
                return Err(Some(WorkerReport::Failed {
                    id,
                    attempt,
                    error: DomainError::NetworkFailed,
                }));
            }
            Err(error) => {
                let _ = flush_append_buffer(&mut writer, &mut buffer).await;
                let _ = writer.close().await;
                return Err(Some(WorkerReport::Failed { id, attempt, error }));
            }
        };
        buffer.extend_from_slice(&bytes);
        if buffer.len() >= WRITE_BUFFER_BYTES
            && let Err(error) = flush_append_buffer(&mut writer, &mut buffer).await
        {
            let _ = writer.close().await;
            return Err(Some(WorkerReport::Failed { id, attempt, error }));
        }
        transferred += bytes.len() as u64;
        let _ = context.reports.send(WorkerReport::Progress {
            id: id.clone(),
            attempt,
            bytes: transferred,
        });
        if context.stop.try_recv().is_ok() {
            if let Err(error) = flush_append_buffer(&mut writer, &mut buffer).await {
                let _ = writer.close().await;
                return Err(Some(WorkerReport::Failed { id, attempt, error }));
            }
            let report = stopped_report(writer, id, attempt, transferred).await;
            return Err(Some(report));
        }
    }
    if let Err(error) = flush_append_buffer(&mut writer, &mut buffer).await {
        let _ = writer.close().await;
        return Err(Some(WorkerReport::Failed { id, attempt, error }));
    }
    let staging_identity = match writer.sync_data().await {
        Ok(identity) => identity,
        Err(error) => {
            let _ = writer.close().await;
            return Err(Some(WorkerReport::Failed { id, attempt, error }));
        }
    };
    if let Err(error) = writer.close().await {
        return Err(Some(WorkerReport::Failed { id, attempt, error }));
    }
    Ok((transferred, staging_identity))
}
