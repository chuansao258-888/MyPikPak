use std::sync::Arc;

use mypikpak_core::{
    capability::{AdapterKind, CatalogError},
    session::AuthRemote,
    trash::TokenSource,
};
use mypikpak_provider_pikpak::{
    ApiTransport, ContentTransport, ObjectStorage, PikPakAccount, PikPakArchive, PikPakCloud,
    PikPakDownload, PikPakDrive, PikPakMediaContent, PikPakPlayback, PikPakUpload, SharedFiles,
};

use super::{
    assemblies::{DesktopUploads, SearchAssembly, SearchClockAdapter, TransferAssembly},
    assembly::{CATALOG, ServiceAssemblies, SubtitleAiAssembly},
    playback::PlaybackAssembly,
    setup::HostServices,
    state::{AppState, PostLogoutHook},
    subtitle_link::ContentLinkReader,
};
use crate::platform::server_subtitle::DownloadingSubtitleFetcher;

#[derive(Clone)]
pub struct PikPakPorts {
    pub auth: Arc<dyn AuthRemote>,
    pub api: Arc<dyn ApiTransport>,
    pub content: Arc<dyn ContentTransport>,
    pub objects: Arc<dyn ObjectStorage>,
    pub post_logout: Option<PostLogoutHook>,
}

impl std::fmt::Debug for PikPakPorts {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PikPakPorts")
            .field("auth", &"[AuthRemote]")
            .field("api", &"[ApiTransport]")
            .field("content", &"[ContentTransport]")
            .field("objects", &"[ObjectStorage]")
            .field(
                "post_logout",
                &self.post_logout.as_ref().map(|_| "[PostLogoutHook]"),
            )
            .finish()
    }
}

struct PikPakGrantResolver<T: ApiTransport> {
    playback: Arc<PikPakPlayback<T>>,
    proxy: Option<Arc<super::stream_proxy::StreamProxy>>,
}

impl<T: ApiTransport> crate::platform::mpv::GrantResolver for PikPakGrantResolver<T> {
    fn resolve(
        &self,
        account: &str,
        grant: &mypikpak_domain::playback::StreamGrant,
    ) -> Result<crate::platform::mpv::SecretText, mypikpak_domain::error::DomainError> {
        self.resolve_stream(account, grant)
            .map(|resolved| resolved.url)
    }

    fn resolve_stream(
        &self,
        account: &str,
        grant: &mypikpak_domain::playback::StreamGrant,
    ) -> Result<crate::platform::mpv::ResolvedGrant, mypikpak_domain::error::DomainError> {
        let secret = self.playback.resolve_grant(account, grant)?;
        if let Some(proxy) = &self.proxy
            && super::stream_proxy::StreamProxy::should_proxy(secret.expose())
            && let Some(registered) = proxy.register(secret.clone())
        {
            return Ok(crate::platform::mpv::ResolvedGrant::new(
                crate::platform::mpv::SecretText::new(registered.url),
                Some(registered.stream_id),
            ));
        }
        Ok(crate::platform::mpv::ResolvedGrant::direct(
            crate::platform::mpv::SecretText::new(secret.expose()),
        ))
    }

    fn failure_lookup(
        &self,
    ) -> Option<std::sync::Arc<dyn mypikpak_core::playback::StreamFailureLookup>> {
        self.proxy
            .as_ref()
            .map(|proxy| Arc::clone(proxy) as Arc<dyn mypikpak_core::playback::StreamFailureLookup>)
    }
}

/// Real AI-subtitle pieces. Library upload is attached after `AppState` exists.
// reuse-ignore: builds SubtitleAiAssembly for the real PikPak path
fn real_subtitle_ai(
    host: &HostServices,
    remote: Arc<dyn mypikpak_core::playback::PlaybackRemote>,
    proxy: Option<Arc<super::stream_proxy::StreamProxy>>,
) -> SubtitleAiAssembly {
    let data_folder = host
        .data_dir
        .clone()
        .unwrap_or_else(super::subtitle_ai::offline::data_folder);
    let late = Arc::new(super::subtitle_ai::LateUpload::new());
    let runs = host
        .run_store
        .clone()
        .unwrap_or_else(super::subtitle_ai::offline::memory_runs);
    #[cfg(windows)]
    let sound = match proxy {
        Some(proxy) => super::subtitle_ai::lazy_desktop_sound(remote, proxy, data_folder.clone()),
        None => {
            let _ = remote;
            super::subtitle_ai::offline::missing_sound()
        }
    };
    #[cfg(not(windows))]
    let sound = {
        let _ = (remote, proxy);
        super::subtitle_ai::offline::missing_sound()
    };
    SubtitleAiAssembly {
        data_folder,
        proxy: host.proxy_rule.clone(),
        runs,
        sound,
        upload: late.clone(),
        late_upload: Some(late),
    }
}

struct PikPakLocalOffset;

impl mypikpak_provider_pikpak::LocalOffset for PikPakLocalOffset {
    fn offset_secs(&self, date: mypikpak_domain::time::CalendarDate) -> i32 {
        crate::platform::clock::SystemLocalOffset.offset_secs(date)
    }
}

pub fn build_pikpak_state(
    instance: String,
    host: HostServices,
    ports: PikPakPorts,
) -> Result<AppState, CatalogError> {
    build_pikpak_state_with_catalog(instance, host, ports, CATALOG)
}

/// Test-only constructor accepting a synthetic catalog JSON string.
/// Production callers must use [`build_pikpak_state`], which binds `CATALOG`.
#[doc(hidden)]
pub fn build_pikpak_state_with_catalog(
    instance: String,
    host: HostServices,
    ports: PikPakPorts,
    catalog: &str,
) -> Result<AppState, CatalogError> {
    let (session_slot, api) = super::restore_gate::wrap_api_transport(ports.api);
    let token_source: TokenSource = Arc::new(crate::platform::token::confirmation_token);
    let shared_files = Arc::new(SharedFiles::with_token_source(token_source.clone()));
    let drive = Arc::new(
        PikPakDrive::new(api.clone())
            .with_local_offset(Arc::new(PikPakLocalOffset))
            .with_content(ports.content.clone())
            .with_shared_files(shared_files.clone())
            // THC-B12: harvest-persist and store read-through (plan A).
            .with_link_store(host.thumbnail_link_store.clone()),
    );
    let download = Arc::new(PikPakDownload::new(
        api.clone(),
        ports.content.clone(),
        host.clock.clone(),
        token_source.clone(),
    ));
    let upload_remote = Arc::new(PikPakUpload::new(
        api.clone(),
        ports.objects,
        token_source.clone(),
    ));
    let uploads = host.upload_picker.clone().map(|picker| DesktopUploads {
        remote: upload_remote.clone(),
        picker,
        source_change: false,
    });
    let cloud = Arc::new(PikPakCloud::new(api.clone()));
    let preview_images = Arc::new(super::ContentPreviewImages(ports.content.clone()));
    let archive = Arc::new(PikPakArchive::new(api.clone()));
    let account = Arc::new(PikPakAccount::new(api.clone()));
    let subtitle_fetcher = Arc::new(DownloadingSubtitleFetcher::new(Arc::new(
        ContentLinkReader(ports.content.clone()),
    )));
    let subtitle_links: Arc<dyn crate::platform::server_subtitle::SubtitleLinkReader> =
        Arc::new(ContentLinkReader(ports.content.clone()));
    let playback = Arc::new(
        PikPakPlayback::new(api.clone(), token_source.clone())
            .with_shared_files(shared_files.clone()),
    );
    // SCRX R5: this Arc is shared with the subtitle source after the assembly
    // moves its own reference into the playback services.
    let subtitle_remote: Arc<dyn mypikpak_core::playback::PlaybackRemote> = playback.clone();
    let stream_proxy = super::stream_proxy::StreamProxy::start(ports.content.clone());
    let sound_proxy = stream_proxy.clone();
    let media_content = Arc::new(
        PikPakMediaContent::new(api, ports.content)
            .with_grant_resolver(playback.clone())
            .with_shared_files(shared_files),
    );
    let subtitle_ai = Some(real_subtitle_ai(
        &host,
        subtitle_remote.clone(),
        sound_proxy,
    ));

    let transfers = TransferAssembly {
        remote: Some(download),
        store: host.transfer_store,
        ledger: host.ledger,
        fs: host.transfer_fs,
        clock: host.clock.clone(),
        picker: host.picker,
        default_directory: None,
    };

    let services = ServiceAssemblies {
        adapter_kind: AdapterKind::Real,
        trash: Some(drive.clone()),
        token_source: Some(token_source),
        share: Some(drive.clone()),
        uploads,
        cloud: Some(cloud),
        archive: Some(archive),
        search: SearchAssembly {
            source: Some(drive.clone()),
            store: host.search_store,
            duplicates_store: host.duplicates_store,
            remote: None,
            clock: Arc::new(SearchClockAdapter(host.clock)),
        },
        page_snapshots: host.page_snapshots,
        settings: host.settings,
        wallpaper_store: host.wallpaper_store,
        account_remote: Some(account),
        playback: PlaybackAssembly {
            remote: Some(playback.clone()),
            history_remote: Some(playback.clone()),
            film_source: Some(playback.clone()),
            controller: None,
            media_content: Some(media_content),
            subtitle_choice_store: host.subtitle_choice_store,
            opener: None,
            host_sink: None,
            viewer_windows: host.viewer_windows,
            subtitle_picker: host.subtitle_picker,
            subtitle_fetcher: Some(subtitle_fetcher),
            external_launcher: None,
            grant_resolver: Some(Arc::new(PikPakGrantResolver {
                playback,
                proxy: stream_proxy,
            })),
            allow_file_in_debug: false,
            controller_events: None,
            proxy_option: host.mpv_proxy_option.clone(),
        },
        display_store: host.display_store,
        pin_store: host.pin_store,
        collection_store: host.collection_store,
        library_store: host.library_store,
        thumbnail_remote: Some(drive.clone()),
        thumbnail_link_store: host.thumbnail_link_store,
        thumbnail_data_dir: host.data_dir,
        subtitle_ai,
    };

    let mut state = AppState::with_all_services_with_catalog(
        instance,
        Some(ports.auth),
        host.credentials,
        true,
        Some(drive),
        transfers,
        services,
        catalog,
    )?;
    let _ = session_slot.set(Arc::clone(&state.session));
    state.set_preview_images(preview_images);
    state.clear_upload_folder_account = Some(Arc::new(move |account| {
        upload_remote.clear_folder_account(account);
    }));
    // SCRX R5: share the playback remote and content link reader with the
    // background subtitle source.
    state.set_subtitle_server(subtitle_remote, subtitle_links);
    if let Some(hook) = ports.post_logout {
        state.set_post_logout(hook);
    }
    Ok(state)
}
