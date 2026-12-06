use super::*;
use std::sync::Arc;

use super::super::assemblies::{
    ARCHIVE_OPERATIONS, CLOUD_AND_TAR_OPERATIONS, CLOUD_OPERATIONS, DRIVE_OPERATIONS,
    TAR_OPERATIONS, TRASH_OPERATIONS, TransferAssembly, UPLOAD_OPERATIONS, gate_port,
};
use mypikpak_core::{
    account::SUMMARY_OPERATION,
    capability::{CapabilityService, CatalogError},
    drive::DriveRemote,
    playback::{
        HISTORY_OPERATIONS, STREAM_REFRESH_OPERATION, STREAM_RESOLVE_OPERATION,
        SUBTITLE_FETCH_OPERATION,
    },
    session::{AuthRemote, LOGIN_OPERATION},
    settings::UPDATE_OPERATION,
    share::SHARE_OPERATIONS,
    transfers::ENQUEUE_OPERATION,
};

pub(in crate::wiring) struct GatedAssembly {
    pub(super) capability: Arc<CapabilityService>,
    pub(super) remote: Option<Arc<dyn AuthRemote>>,
    pub(super) drive: Option<Arc<dyn DriveRemote>>,
    pub(super) transfers: TransferAssembly,
    pub(super) services: ServiceAssemblies,
}

pub(in crate::wiring) fn gate_services(
    login_enabled: bool,
    mut remote: Option<Arc<dyn AuthRemote>>,
    mut drive: Option<Arc<dyn DriveRemote>>,
    mut transfers: TransferAssembly,
    mut services: ServiceAssemblies,
    catalog: &str,
) -> Result<GatedAssembly, CatalogError> {
    let adapter_kind = services.adapter_kind;
    let mut wired = Vec::new();
    if login_enabled && remote.is_some() {
        wired.push((LOGIN_OPERATION, adapter_kind));
    }
    if drive.is_some() {
        wired.extend(DRIVE_OPERATIONS.iter().map(|&op| (op, adapter_kind)));
    }
    if services.trash.is_some() {
        wired.extend(TRASH_OPERATIONS.iter().map(|&op| (op, adapter_kind)));
    }
    if transfers.remote.is_some() {
        wired.push((ENQUEUE_OPERATION, adapter_kind));
    }
    if services.share.is_some() {
        wired.extend(SHARE_OPERATIONS.map(|operation| (operation, adapter_kind)));
    }
    if services.uploads.is_some() && transfers.store.is_some() && drive.is_some() {
        wired.extend(UPLOAD_OPERATIONS.iter().map(|&op| (op, adapter_kind)));
    }
    if services.cloud.is_some() {
        wired.extend(CLOUD_OPERATIONS.iter().map(|&op| (op, adapter_kind)));
    }
    if services.cloud.is_some() && transfers.ledger.is_some() {
        wired.extend(TAR_OPERATIONS.iter().map(|&op| (op, adapter_kind)));
    }
    if services.archive.is_some() {
        wired.extend(ARCHIVE_OPERATIONS.iter().map(|&op| (op, adapter_kind)));
    }
    if services.search.remote.is_some() {
        wired.push(("search.query", adapter_kind));
    }
    if services.settings.update_feed.is_some() {
        wired.push((UPDATE_OPERATION, adapter_kind));
    }
    if services.account_remote.is_some() {
        wired.push((SUMMARY_OPERATION, adapter_kind));
    }
    if services.playback.remote.is_some() {
        wired.push((STREAM_RESOLVE_OPERATION, adapter_kind));
        wired.push((STREAM_REFRESH_OPERATION, adapter_kind));
    }
    if services.playback.remote.is_some() && services.playback.subtitle_fetcher.is_some() {
        wired.push((SUBTITLE_FETCH_OPERATION, adapter_kind));
    }
    if services.playback.history_remote.is_some() {
        wired.extend(
            HISTORY_OPERATIONS
                .iter()
                .map(|&operation| (operation, adapter_kind)),
        );
    }

    let capability = Arc::new(CapabilityService::new(catalog, &wired)?);
    remote = gate_port(&capability, adapter_kind, remote, &[LOGIN_OPERATION]);
    drive = gate_port(&capability, adapter_kind, drive, DRIVE_OPERATIONS);
    services.trash = gate_port(&capability, adapter_kind, services.trash, TRASH_OPERATIONS);
    transfers.remote = gate_port(
        &capability,
        adapter_kind,
        transfers.remote,
        &[ENQUEUE_OPERATION],
    );
    services.share = gate_port(&capability, adapter_kind, services.share, &SHARE_OPERATIONS);
    services.uploads = gate_port(
        &capability,
        adapter_kind,
        services.uploads,
        UPLOAD_OPERATIONS,
    );
    services.cloud = gate_port(
        &capability,
        adapter_kind,
        services.cloud,
        CLOUD_AND_TAR_OPERATIONS,
    );
    services.archive = gate_port(
        &capability,
        adapter_kind,
        services.archive,
        ARCHIVE_OPERATIONS,
    );
    services.search.source = gate_port(
        &capability,
        adapter_kind,
        services.search.source,
        DRIVE_OPERATIONS,
    );
    services.search.remote = gate_port(
        &capability,
        adapter_kind,
        services.search.remote,
        &["search.query"],
    );
    services.settings.update_feed = gate_port(
        &capability,
        adapter_kind,
        services.settings.update_feed,
        &[UPDATE_OPERATION],
    );
    services.account_remote = gate_port(
        &capability,
        adapter_kind,
        services.account_remote,
        &[SUMMARY_OPERATION],
    );
    let stream_op = &[STREAM_RESOLVE_OPERATION];
    services.playback.remote = gate_port(
        &capability,
        adapter_kind,
        services.playback.remote,
        &[
            STREAM_RESOLVE_OPERATION,
            STREAM_REFRESH_OPERATION,
            SUBTITLE_FETCH_OPERATION,
        ],
    );
    services.playback.history_remote = gate_port(
        &capability,
        adapter_kind,
        services.playback.history_remote,
        &HISTORY_OPERATIONS,
    );
    services.playback.subtitle_fetcher = gate_port(
        &capability,
        adapter_kind,
        services.playback.subtitle_fetcher,
        &[SUBTITLE_FETCH_OPERATION],
    );
    services.playback.film_source = gate_port(
        &capability,
        adapter_kind,
        services.playback.film_source,
        stream_op,
    );
    services.playback.media_content = gate_port(
        &capability,
        adapter_kind,
        services.playback.media_content,
        stream_op,
    );

    Ok(GatedAssembly {
        capability,
        remote,
        drive,
        transfers,
        services,
    })
}
