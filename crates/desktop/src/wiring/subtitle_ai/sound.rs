//! Background sound files and their expiring source links.

use crate::{
    platform::mpv::{
        decode::{self, DecodeRequest, LengthRequest},
        ffi::MpvApi,
    },
    wiring::stream_proxy::StreamProxy,
};
use mypikpak_core::playback::{
    PinFuture, PlaybackRemote, SoundLink, StreamFailureLookup, UpstreamFailureClass,
    subtitle_ai::{
        Piece,
        ports::{SoundFile, SoundSource},
    },
};
use mypikpak_domain::{error::DomainError, playback::EntryId};
use mypikpak_provider_pikpak::SecretText;
use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::UNIX_EPOCH,
};

/// Adapter kept independently of the player's grant and proxy slot.
pub struct DesktopSoundSource {
    remote: Arc<dyn PlaybackRemote>,
    proxy: Arc<StreamProxy>,
    api: Arc<dyn MpvApi>,
    directory: PathBuf,
    state: tokio::sync::Mutex<Option<CachedLink>>,
    cleaned_once: AtomicBool,
}
struct CachedLink {
    account: String,
    entry: EntryId,
    link: SoundLink,
}
impl DesktopSoundSource {
    pub fn new(
        remote: Arc<dyn PlaybackRemote>,
        proxy: Arc<StreamProxy>,
        api: Arc<dyn MpvApi>,
        app_data: PathBuf,
    ) -> Self {
        Self {
            remote,
            proxy,
            api,
            directory: sound_directory(&app_data),
            state: tokio::sync::Mutex::new(None),
            cleaned_once: AtomicBool::new(false),
        }
    }
}
fn usable(link: &SoundLink, now: u64) -> bool {
    link.expires_at_secs.is_none_or(|expiry| {
        expiry > now.saturating_add(crate::limits::SAI_SOUND_LINK_MARGIN.as_secs())
    })
}
fn now_secs() -> u64 {
    crate::platform::clock::now_utc()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

async fn link_for<'a>(
    state: &'a mut Option<CachedLink>,
    remote: &dyn PlaybackRemote,
    account: &str,
    entry: &EntryId,
    now: u64,
) -> Result<&'a SoundLink, DomainError> {
    let valid = state.as_ref().is_some_and(|cached| {
        cached.account == account && cached.entry == *entry && usable(&cached.link, now)
    });
    if !valid {
        let link = remote.sound_link(account, entry).await?;
        *state = Some(CachedLink {
            account: account.to_owned(),
            entry: entry.clone(),
            link,
        });
    }
    state
        .as_ref()
        .map(|cached| &cached.link)
        .ok_or(DomainError::SourceUnreadable)
}

impl DesktopSoundSource {
    async fn with_stream<T, F, Fut>(
        &self,
        state: &mut Option<CachedLink>,
        account: &str,
        entry: &EntryId,
        run: F,
    ) -> Result<T, DomainError>
    where
        F: Fn(String) -> Fut,
        Fut: std::future::Future<Output = Result<T, decode::DecodeError>>,
    {
        for attempt in 0..=1 {
            let link = link_for(state, self.remote.as_ref(), account, entry, now_secs()).await?;
            if !usable(link, now_secs()) {
                *state = None;
                if attempt == 0 {
                    continue;
                }
                return Err(DomainError::AuthExpired);
            }
            let stream = self
                .proxy
                .register_background(SecretText::new(link.url.clone()))
                .ok_or(DomainError::SourceUnreadable)?;
            let result = run(stream.url.clone()).await;
            let refused = self.proxy.last_stream_failure(stream.stream_id())
                == Some(UpstreamFailureClass::AuthExpired);
            drop(stream);
            if let Ok(value) = result {
                return Ok(value);
            }
            if refused && attempt == 0 {
                *state = None;
                continue;
            }
            return Err(if refused {
                DomainError::AuthExpired
            } else {
                DomainError::SourceUnreadable
            });
        }
        Err(DomainError::SourceUnreadable)
    }
}

impl SoundSource for DesktopSoundSource {
    // reuse-ignore: SoundSource trait implementation for desktop length probing.
    fn length_ms<'a>(
        &'a self,
        account: &'a str,
        entry: &'a EntryId,
        track: Option<&'a str>,
    ) -> PinFuture<'a, Result<u64, DomainError>> {
        Box::pin(async move {
            let mut state = self.state.lock().await;
            self.with_stream(&mut state, account, entry, |url| {
                decode::length(LengthRequest {
                    api: self.api.clone(),
                    url,
                    track: track.map(str::to_owned),
                    allow_file_in_debug: false,
                })
            })
            .await
        })
    }

    // reuse-ignore: SoundSource trait implementation for desktop audio extraction.
    fn piece<'a>(
        &'a self,
        account: &'a str,
        entry: &'a EntryId,
        track: Option<&'a str>,
        piece: Piece,
    ) -> PinFuture<'a, Result<SoundFile, DomainError>> {
        Box::pin(async move {
            let mut state = self.state.lock().await;
            let directory = self.directory.clone();
            let first_piece = !self.cleaned_once.swap(true, Ordering::SeqCst);
            let token =
                crate::platform::token::confirmation_token().ok_or(DomainError::FileFailed)?;
            let path = directory.join(format!("sound-{token}.wav"));
            mypikpak_core::tasks::spawn_blocking(move || {
                if first_piece {
                    clear_files(&directory);
                }
                std::fs::create_dir_all(directory)
            })
            .await
            .map_err(|_| DomainError::FileFailed)?
            .map_err(|_| DomainError::FileFailed)?;
            self.with_stream(&mut state, account, entry, |url| {
                decode::decode(DecodeRequest {
                    api: self.api.clone(),
                    url,
                    output: path.clone(),
                    piece,
                    track: track.map(str::to_owned),
                    allow_file_in_debug: false,
                })
            })
            .await?;
            Ok(SoundFile { piece, path })
        })
    }
    fn clear(&self) -> PinFuture<'_, ()> {
        Box::pin(async move {
            clear_directory(self.directory.clone()).await;
        })
    }
}
pub(super) fn sound_directory(app_data: &std::path::Path) -> PathBuf {
    app_data.join("subtitle-ai-sound")
}

/// Removes stale sound files without loading the playback library.
pub async fn clear_sound_files(app_data: PathBuf) {
    clear_directory(sound_directory(&app_data)).await;
}

async fn clear_directory(directory: PathBuf) {
    let _ = mypikpak_core::tasks::spawn_blocking(move || clear_files(&directory)).await;
}
fn is_sound_work_file(name: &str) -> bool {
    let Some(rest) = name.strip_prefix("sound-") else {
        return false;
    };
    let Some(rest) = rest
        .strip_suffix(".wav")
        .or_else(|| rest.strip_suffix(".json"))
    else {
        return false;
    };
    let token = match rest.split_once(".part-") {
        Some((token, index)) => {
            if index.is_empty() || !index.bytes().all(|b| b.is_ascii_digit()) {
                return false;
            }
            token
        }
        None => rest,
    };
    token.len() == 64 && token.bytes().all(|b| b.is_ascii_hexdigit())
}

fn clear_files(directory: &std::path::Path) {
    if let Ok(entries) = std::fs::read_dir(directory) {
        for entry in entries.flatten() {
            let name = entry.file_name();
            if is_sound_work_file(&name.to_string_lossy()) {
                let _ = std::fs::remove_file(entry.path());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wiring::stream_proxy::standins::NoContent;

    struct Remote(std::sync::atomic::AtomicUsize);
    impl PlaybackRemote for Remote {
        fn sound_link<'a>(
            &'a self,
            _: &'a str,
            _: &'a EntryId,
        ) -> PinFuture<'a, Result<SoundLink, DomainError>> {
            Box::pin(async move {
                let n = self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                Ok(SoundLink {
                    url: format!("https://example.invalid/{n}"),
                    expires_at_secs: Some(if n == 0 { 100 } else { 1000 }),
                })
            })
        }
        fn resolve<'a>(
            &'a self,
            _: &'a str,
            _: &'a EntryId,
        ) -> PinFuture<'a, Result<mypikpak_core::playback::ports::MediaDescriptor, DomainError>>
        {
            Box::pin(async { Err(DomainError::UnsupportedCapability) })
        }
        fn refresh<'a>(
            &'a self,
            _: &'a str,
            _: &'a EntryId,
            _: &'a str,
        ) -> PinFuture<'a, Result<mypikpak_domain::playback::StreamGrant, DomainError>> {
            Box::pin(async { Err(DomainError::UnsupportedCapability) })
        }
    }

    struct FailingRemote;
    impl PlaybackRemote for FailingRemote {
        fn sound_link<'a>(
            &'a self,
            _: &'a str,
            _: &'a EntryId,
        ) -> PinFuture<'a, Result<SoundLink, DomainError>> {
            Box::pin(async { Err(DomainError::SourceUnreadable) })
        }
        fn resolve<'a>(
            &'a self,
            _: &'a str,
            _: &'a EntryId,
        ) -> PinFuture<'a, Result<mypikpak_core::playback::ports::MediaDescriptor, DomainError>>
        {
            Box::pin(async { Err(DomainError::UnsupportedCapability) })
        }
        fn refresh<'a>(
            &'a self,
            _: &'a str,
            _: &'a EntryId,
            _: &'a str,
        ) -> PinFuture<'a, Result<mypikpak_domain::playback::StreamGrant, DomainError>> {
            Box::pin(async { Err(DomainError::UnsupportedCapability) })
        }
    }

    struct NoMpv;
    impl MpvApi for NoMpv {
        unsafe fn create(&self) -> *mut crate::platform::mpv::ffi::MpvHandle {
            std::ptr::null_mut()
        }
        unsafe fn initialize(
            &self,
            _: *mut crate::platform::mpv::ffi::MpvHandle,
        ) -> std::os::raw::c_int {
            -1
        }
        unsafe fn terminate_destroy(&self, _: *mut crate::platform::mpv::ffi::MpvHandle) {}
        unsafe fn set_property_string(
            &self,
            _: *mut crate::platform::mpv::ffi::MpvHandle,
            _: *const std::os::raw::c_char,
            _: *const std::os::raw::c_char,
        ) -> std::os::raw::c_int {
            -1
        }
        unsafe fn set_property(
            &self,
            _: *mut crate::platform::mpv::ffi::MpvHandle,
            _: *const std::os::raw::c_char,
            _: std::os::raw::c_int,
            _: *const std::os::raw::c_void,
        ) -> std::os::raw::c_int {
            -1
        }
        unsafe fn command(
            &self,
            _: *mut crate::platform::mpv::ffi::MpvHandle,
            _: *const *const std::os::raw::c_char,
        ) -> std::os::raw::c_int {
            -1
        }
        unsafe fn command_node_async(
            &self,
            _: *mut crate::platform::mpv::ffi::MpvHandle,
            _: u64,
            _: *const crate::platform::mpv::ffi::MpvNode,
        ) -> std::os::raw::c_int {
            -1
        }
        unsafe fn observe_property(
            &self,
            _: *mut crate::platform::mpv::ffi::MpvHandle,
            _: u64,
            _: *const std::os::raw::c_char,
            _: std::os::raw::c_int,
        ) -> std::os::raw::c_int {
            -1
        }
        unsafe fn wait_event(
            &self,
            _: *mut crate::platform::mpv::ffi::MpvHandle,
            _: f64,
        ) -> *const crate::platform::mpv::ffi::MpvEvent {
            std::ptr::null()
        }
        unsafe fn error_string(&self, _: std::os::raw::c_int) -> *const std::os::raw::c_char {
            c"".as_ptr()
        }
        unsafe fn free(&self, _: *mut std::os::raw::c_void) {}
        unsafe fn free_node_contents(&self, _: *mut crate::platform::mpv::ffi::MpvNode) {}
        fn client_api_version(&self) -> u64 {
            crate::platform::mpv::ffi::EXPECTED_CLIENT_API_VERSION
        }
    }

    #[tokio::test]
    async fn sai_r5_an_expired_link_is_asked_once_more() {
        let remote = Remote(std::sync::atomic::AtomicUsize::new(0));
        let mut cached = None;
        let entry = EntryId("entry".into());
        assert!(usable(
            link_for(&mut cached, &remote, "account", &entry, 39)
                .await
                .unwrap(),
            39
        ));
        assert!(usable(
            link_for(&mut cached, &remote, "account", &entry, 40)
                .await
                .unwrap(),
            40
        ));
        assert!(usable(
            link_for(&mut cached, &remote, "account", &entry, 41)
                .await
                .unwrap(),
            41
        ));
        assert_eq!(remote.0.load(std::sync::atomic::Ordering::SeqCst), 2);
    }

    #[tokio::test]
    async fn sai_r5_clearing_the_files_keeps_the_link() {
        let dir = tempfile::tempdir().unwrap();
        let source = DesktopSoundSource::new(
            Arc::new(FailingRemote),
            StreamProxy::for_test(Arc::new(NoContent)),
            Arc::new(NoMpv),
            dir.path().to_path_buf(),
        );
        std::fs::create_dir_all(&source.directory).unwrap();
        let token = "0123456789abcdef".repeat(4);
        let path = source.directory.join(format!("sound-{token}.wav"));
        std::fs::write(&path, b"audio").unwrap();

        let mut held = source.state.lock().await;
        *held = Some(CachedLink {
            account: "account".into(),
            entry: EntryId("entry".into()),
            link: SoundLink {
                url: "https://example.invalid/kept".into(),
                expires_at_secs: Some(now_secs() + 600),
            },
        });
        source.clear().await;
        assert!(!path.exists());
        assert_eq!(
            held.as_ref().map(|cached| cached.link.url.as_str()),
            Some("https://example.invalid/kept")
        );
    }

    #[tokio::test]
    async fn sai_r8_files_of_an_earlier_run_go_at_the_first_piece() {
        let dir = tempfile::tempdir().unwrap();
        let source = DesktopSoundSource::new(
            Arc::new(FailingRemote),
            StreamProxy::for_test(Arc::new(NoContent)),
            Arc::new(NoMpv),
            dir.path().to_path_buf(),
        );
        std::fs::create_dir_all(&source.directory).unwrap();
        let leftover = source
            .directory
            .join(format!("sound-{}.wav", "a".repeat(64)));
        std::fs::write(&leftover, b"old").unwrap();
        let other = source.directory.join("film.wav");
        std::fs::write(&other, b"keep").unwrap();

        let entry = EntryId("entry".into());
        let piece = Piece {
            start_ms: 0,
            length_ms: 1000,
        };
        assert!(source.piece("account", &entry, None, piece).await.is_err());
        assert!(!leftover.exists());
        assert!(other.exists());

        let later = source
            .directory
            .join(format!("sound-{}.wav", "b".repeat(64)));
        std::fs::write(&later, b"later").unwrap();
        assert!(source.piece("account", &entry, None, piece).await.is_err());
        assert!(later.exists());
    }

    #[test]
    fn sai_r8_sound_files_have_no_film_name_and_are_cleared() {
        let dir = tempfile::tempdir().unwrap();
        let token = "0123456789abcdef".repeat(4);
        let path = dir.path().join(format!("sound-{token}.wav"));
        let json = dir.path().join(format!("sound-{token}.json"));
        let part_wav = dir.path().join(format!("sound-{token}.part-0.wav"));
        let part_json = dir.path().join(format!("sound-{token}.part-12.json"));
        for file in [&path, &json, &part_wav, &part_json] {
            std::fs::write(file, b"work").unwrap();
        }
        let other = dir.path().join("film.wav");
        std::fs::write(&other, b"keep").unwrap();
        let other_sound = dir.path().join("sound-film.wav");
        std::fs::write(&other_sound, b"keep").unwrap();
        let bad_part = dir.path().join(format!("sound-{token}.part-abc.json"));
        std::fs::write(&bad_part, b"keep").unwrap();
        assert!(!path.to_string_lossy().contains("film"));
        clear_files(dir.path());
        for file in [&path, &json, &part_wav, &part_json] {
            assert!(!file.exists(), "should be cleared: {file:?}");
        }
        assert!(other.exists());
        assert!(other_sound.exists());
        assert!(bad_part.exists());
    }
}
