//! Windowless libmpv sound extraction.

use super::{
    ffi::{
        MPV_END_FILE_REASON_EOF, MPV_EVENT_END_FILE, MPV_EVENT_FILE_LOADED,
        MPV_EVENT_PROPERTY_CHANGE, MPV_EVENT_SHUTDOWN, MPV_FORMAT_DOUBLE, MpvApi, MpvEvent,
        MpvEventEndFile, MpvEventProperty, MpvHandle, cstr_to_string,
    },
    player::fixed_options,
};
use mypikpak_core::playback::subtitle_ai::Piece;
use std::{
    ffi::CString,
    io::{Read, Seek, SeekFrom},
    ops::ControlFlow,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

struct Handle {
    api: Arc<dyn MpvApi>,
    raw: *mut MpvHandle,
}
impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: the worker exclusively owns this handle and no event pointer survives it.
        unsafe { self.api.terminate_destroy(self.raw) };
    }
}
struct Cancel(Arc<AtomicBool>);
impl Drop for Cancel {
    fn drop(&mut self) {
        self.0.store(true, Ordering::SeqCst);
    }
}

/// Sound extraction or WAV validation failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DecodeError;

/// Request to decode one audio piece into a mono 16 kHz PCM WAV file.
pub struct DecodeRequest {
    pub api: Arc<dyn MpvApi>,
    pub url: String,
    pub output: PathBuf,
    pub piece: Piece,
    pub track: Option<String>,
    pub allow_file_in_debug: bool,
}

/// Request to read a film's length in milliseconds without writing any file.
pub struct LengthRequest {
    pub api: Arc<dyn MpvApi>,
    pub url: String,
    pub track: Option<String>,
    pub allow_file_in_debug: bool,
}

struct DecodeJob<'a> {
    api: Arc<dyn MpvApi>,
    url: &'a str,
    output: &'a Path,
    piece: Piece,
    track: Option<&'a str>,
    allow_file: bool,
    cancelled: &'a AtomicBool,
}

struct LengthJob<'a> {
    api: Arc<dyn MpvApi>,
    url: &'a str,
    track: Option<&'a str>,
    allow_file: bool,
    cancelled: &'a AtomicBool,
}

/// Decode one piece; dropping this future requests termination of its worker.
// reuse-ignore: writes one piece of sound with libmpv; the port `piece` calls it
pub async fn decode(request: DecodeRequest) -> Result<(), DecodeError> {
    let DecodeRequest {
        api,
        url,
        output,
        piece,
        track,
        allow_file_in_debug,
    } = request;
    let cancelled = Arc::new(AtomicBool::new(false));
    let _cancel = Cancel(cancelled.clone());
    mypikpak_core::tasks::spawn_blocking(move || {
        let result = decode_blocking(DecodeJob {
            api,
            url: &url,
            output: &output,
            piece,
            track: track.as_deref(),
            allow_file: allow_file_in_debug,
            cancelled: &cancelled,
        });
        if result.is_err() || cancelled.load(Ordering::SeqCst) {
            let _ = std::fs::remove_file(&output);
        }
        result
    })
    .await
    .map_err(|_| DecodeError)?
}

/// Read a film's length in milliseconds without creating any sound file.
pub async fn length(request: LengthRequest) -> Result<u64, DecodeError> {
    let LengthRequest {
        api,
        url,
        track,
        allow_file_in_debug,
    } = request;
    let cancelled = Arc::new(AtomicBool::new(false));
    let _cancel = Cancel(cancelled.clone());
    mypikpak_core::tasks::spawn_blocking(move || {
        length_blocking(LengthJob {
            api,
            url: &url,
            track: track.as_deref(),
            allow_file: allow_file_in_debug,
            cancelled: &cancelled,
        })
    })
    .await
    .map_err(|_| DecodeError)?
}

// reuse-ignore: windowless libmpv handle setup; Player::command owns a locked playback session.
fn open_and_load(
    api: Arc<dyn MpvApi>,
    url: &str,
    extra_options: Vec<(String, String)>,
    track: Option<&str>,
    allow_file: bool,
    before_load: impl FnOnce(&Handle) -> Result<(), DecodeError>,
) -> Result<Handle, DecodeError> {
    // SAFETY: the API owns the returned handle until the guard destroys it.
    let raw = unsafe { api.create() };
    if raw.is_null() {
        return Err(DecodeError);
    }
    let handle = Handle { api, raw };
    let mut options: Vec<(String, String)> = fixed_options(allow_file)
        .into_iter()
        // `audio-stream-silence` would write silence without an end into the file.
        .filter(|(name, _)| {
            !matches!(
                *name,
                "vo" | "gpu-api" | "keep-open" | "idle" | "audio-stream-silence"
            )
        })
        .map(|(k, v)| (k.into(), v.into()))
        .collect();
    options.extend([("vid".into(), "no".into()), ("sid".into(), "no".into())]);
    options.extend(extra_options);
    if let Some(track) = track {
        options.push(("aid".into(), track.into()));
    }
    options.push(("http-proxy".into(), String::new()));
    for (name, value) in options {
        let name = CString::new(name).map_err(|_| DecodeError)?;
        let value = CString::new(value).map_err(|_| DecodeError)?;
        // SAFETY: valid handle and strings for the duration of the call.
        if unsafe {
            handle
                .api
                .set_property_string(raw, name.as_ptr(), value.as_ptr())
        } < 0
        {
            return Err(DecodeError);
        }
    }
    // SAFETY: this handle has not been initialized yet.
    if unsafe { handle.api.initialize(raw) } < 0 {
        return Err(DecodeError);
    }
    before_load(&handle)?;
    let url = CString::new(url).map_err(|_| DecodeError)?;
    let args = [c"loadfile".as_ptr(), url.as_ptr(), std::ptr::null()];
    // SAFETY: the argument array and strings remain valid for the call.
    if unsafe { handle.api.command(raw, args.as_ptr()) } < 0 {
        return Err(DecodeError);
    }
    Ok(handle)
}

fn wait_for_events<T>(
    handle: &Handle,
    cancelled: &AtomicBool,
    mut on_event: impl FnMut(&MpvEvent) -> ControlFlow<Result<T, DecodeError>>,
) -> Result<T, DecodeError> {
    let deadline =
        crate::platform::clock::monotonic_now() + crate::limits::SAI_SOUND_DECODE_TIMEOUT;
    loop {
        if cancelled.load(Ordering::SeqCst) || crate::platform::clock::monotonic_now() >= deadline {
            return Err(DecodeError);
        }
        // SAFETY: only this worker waits on the handle; the event is read before the next wait.
        let event = unsafe {
            handle
                .api
                .wait_event(
                    handle.raw,
                    crate::limits::SAI_SOUND_EVENT_WAIT.as_secs_f64(),
                )
                .as_ref()
        };
        let Some(event) = event else {
            return Err(DecodeError);
        };
        if event.event_id == MPV_EVENT_SHUTDOWN {
            return Err(DecodeError);
        }
        if let ControlFlow::Break(result) = on_event(event) {
            return result;
        }
    }
}

fn parse_duration_ms(secs: f64) -> Result<u64, DecodeError> {
    if !secs.is_finite() || secs <= 0.0 {
        return Err(DecodeError);
    }
    let ms = (secs * 1000.0).round() as u64;
    if ms == 0 { Err(DecodeError) } else { Ok(ms) }
}

// reuse-ignore: windowless libmpv PCM audio extraction, distinct from playback session construction.
fn decode_blocking(job: DecodeJob<'_>) -> Result<(), DecodeError> {
    let DecodeJob {
        api,
        url,
        output,
        piece,
        track,
        allow_file,
        cancelled,
    } = job;
    let extra = vec![
        ("ao".into(), "pcm".into()),
        (
            "ao-pcm-file".into(),
            output.to_str().ok_or(DecodeError)?.into(),
        ),
        ("audio-samplerate".into(), "16000".into()),
        ("audio-channels".into(), "mono".into()),
        ("audio-format".into(), "s16".into()),
        (
            "start".into(),
            format!("{:.3}", piece.start_ms as f64 / 1000.0),
        ),
        (
            "length".into(),
            format!("{:.3}", piece.length_ms as f64 / 1000.0),
        ),
    ];
    let most_bytes = piece.length_ms * crate::limits::SAI_WAV_BYTES_PER_MS
        + crate::limits::SAI_SOUND_SPARE_BYTES;
    let handle = open_and_load(api, url, extra, track, allow_file, |_| Ok(()))?;
    wait_for_events(&handle, cancelled, |event| {
        // A piece has a known size: a longer file must never fill the disk.
        if std::fs::metadata(output).is_ok_and(|file| file.len() > most_bytes) {
            return ControlFlow::Break(Err(DecodeError));
        }
        if event.event_id == MPV_EVENT_END_FILE {
            if event.data.is_null() {
                return ControlFlow::Break(Err(DecodeError));
            }
            // SAFETY: end-file events carry an MpvEventEndFile until the next wait.
            let end = unsafe { &*(event.data as *const MpvEventEndFile) };
            if end.reason != MPV_END_FILE_REASON_EOF || end.error < 0 {
                return ControlFlow::Break(Err(DecodeError));
            }
            return ControlFlow::Break(Ok(()));
        }
        ControlFlow::Continue(())
    })?;
    drop(handle);
    validate_wav(output)
}

// reuse-ignore: windowless libmpv duration probe; Player::observe_property owns a locked playback session.
fn length_blocking(job: LengthJob<'_>) -> Result<u64, DecodeError> {
    let LengthJob {
        api,
        url,
        track,
        allow_file,
        cancelled,
    } = job;
    let extra = vec![("ao".into(), "null".into()), ("pause".into(), "yes".into())];
    let handle = open_and_load(api, url, extra, track, allow_file, |handle| {
        // SAFETY: valid initialized handle and static NUL-terminated property name.
        if unsafe {
            handle
                .api
                .observe_property(handle.raw, 0, c"duration".as_ptr(), MPV_FORMAT_DOUBLE)
        } < 0
        {
            return Err(DecodeError);
        }
        Ok(())
    })?;
    let mut file_loaded = false;
    let mut duration_ms = None;
    let result = wait_for_events(&handle, cancelled, |event| match event.event_id {
        MPV_EVENT_FILE_LOADED => {
            file_loaded = true;
            if let Some(ms) = duration_ms {
                ControlFlow::Break(Ok(ms))
            } else {
                ControlFlow::Continue(())
            }
        }
        MPV_EVENT_PROPERTY_CHANGE if !event.data.is_null() => {
            // SAFETY: property-change events carry an MpvEventProperty until the next wait.
            let prop = unsafe { &*(event.data as *const MpvEventProperty) };
            // SAFETY: `prop.name` is a valid C string in MpvEventProperty.
            let name = unsafe { cstr_to_string(prop.name) };
            if name == "duration" && prop.format == MPV_FORMAT_DOUBLE && !prop.data.is_null() {
                // SAFETY: `prop.data` points to `f64` for `MPV_FORMAT_DOUBLE`.
                let secs = unsafe { *(prop.data as *const f64) };
                match parse_duration_ms(secs) {
                    Ok(ms) => {
                        duration_ms = Some(ms);
                        if file_loaded {
                            ControlFlow::Break(Ok(ms))
                        } else {
                            ControlFlow::Continue(())
                        }
                    }
                    Err(err) => ControlFlow::Break(Err(err)),
                }
            } else {
                ControlFlow::Continue(())
            }
        }
        MPV_EVENT_END_FILE => ControlFlow::Break(Err(DecodeError)),
        _ => ControlFlow::Continue(()),
    });
    drop(handle);
    result
}

/// Mono, 16 kHz, 16 bit PCM. libmpv writes the extensible tag 0xFFFE, the cut
/// pieces have the plain tag 1.
pub fn is_speech_format(fmt: &[u8; 16]) -> bool {
    matches!(u16::from_le_bytes([fmt[0], fmt[1]]), 1 | 0xFFFE)
        && u16::from_le_bytes([fmt[2], fmt[3]]) == 1
        && u32::from_le_bytes([fmt[4], fmt[5], fmt[6], fmt[7]]) == 16_000
        && u16::from_le_bytes([fmt[14], fmt[15]]) == 16
}

/// Check RIFF chunks without loading the audio into memory.
// reuse-ignore: checks the chunks of a finished file; wav_header writes the header of a new one
pub fn validate_wav(path: &Path) -> Result<(), DecodeError> {
    let mut f = std::fs::File::open(path).map_err(|_| DecodeError)?;
    let size = f.metadata().map_err(|_| DecodeError)?.len();
    let mut header = [0u8; 12];
    f.read_exact(&mut header).map_err(|_| DecodeError)?;
    if &header[0..4] != b"RIFF" || &header[8..12] != b"WAVE" {
        return Err(DecodeError);
    }
    let riff_end = u32::from_le_bytes(header[4..8].try_into().map_err(|_| DecodeError)?) as u64 + 8;
    if riff_end > size || riff_end < 12 {
        return Err(DecodeError);
    }
    let mut pos = 12u64;
    let mut format = false;
    let mut data = false;
    while pos + 8 <= riff_end {
        let mut chunk = [0u8; 8];
        f.read_exact(&mut chunk).map_err(|_| DecodeError)?;
        let len = u32::from_le_bytes(chunk[4..8].try_into().map_err(|_| DecodeError)?) as u64;
        let end = pos
            .checked_add(8)
            .and_then(|v| v.checked_add(len))
            .ok_or(DecodeError)?;
        if end > riff_end {
            return Err(DecodeError);
        }
        if &chunk[..4] == b"fmt " && len >= 16 {
            let mut fmt = [0u8; 16];
            f.read_exact(&mut fmt).map_err(|_| DecodeError)?;
            format = is_speech_format(&fmt);
        } else if &chunk[..4] == b"data" && len > 0 {
            data = true;
        }
        pos = end + (len & 1);
        if pos > riff_end {
            return Err(DecodeError);
        }
        f.seek(SeekFrom::Start(pos)).map_err(|_| DecodeError)?;
    }
    if format && data {
        Ok(())
    } else {
        Err(DecodeError)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;
    use std::ffi::CStr;
    use std::os::raw::{c_char, c_int, c_void};
    use std::sync::{
        Mutex,
        atomic::{AtomicUsize, Ordering},
    };

    enum ScriptEvent {
        FileLoaded,
        Duration(f64),
        EndFile,
    }

    struct ScriptedApi {
        options: Mutex<Vec<(String, String)>>,
        events: Mutex<VecDeque<ScriptEvent>>,
        observed: Mutex<Vec<(u64, String, c_int)>>,
        terminates: AtomicUsize,
        current_event: Mutex<CurrentEvent>,
    }

    struct CurrentEvent {
        event: MpvEvent,
        prop: MpvEventProperty,
        value: f64,
    }

    // SAFETY: only accessed under `current_event` mutex inside tests.
    unsafe impl Send for ScriptedApi {}
    // SAFETY: same as above.
    unsafe impl Sync for ScriptedApi {}

    impl ScriptedApi {
        fn new(events: Vec<ScriptEvent>) -> Arc<Self> {
            Arc::new(Self {
                options: Mutex::default(),
                events: Mutex::new(events.into()),
                observed: Mutex::default(),
                terminates: AtomicUsize::new(0),
                current_event: Mutex::new(CurrentEvent {
                    event: MpvEvent {
                        event_id: 0,
                        error: 0,
                        reply_userdata: 0,
                        data: std::ptr::null_mut(),
                    },
                    prop: MpvEventProperty {
                        name: std::ptr::null(),
                        format: MPV_FORMAT_DOUBLE,
                        data: std::ptr::null_mut(),
                    },
                    value: 0.0,
                }),
            })
        }
    }

    impl MpvApi for ScriptedApi {
        unsafe fn create(&self) -> *mut MpvHandle {
            std::ptr::dangling_mut::<MpvHandle>()
        }
        unsafe fn initialize(&self, _: *mut MpvHandle) -> c_int {
            0
        }
        unsafe fn terminate_destroy(&self, _: *mut MpvHandle) {
            self.terminates.fetch_add(1, Ordering::SeqCst);
        }
        unsafe fn set_property_string(
            &self,
            _: *mut MpvHandle,
            name: *const c_char,
            value: *const c_char,
        ) -> c_int {
            // SAFETY: caller passes valid NUL-terminated C strings.
            let name = unsafe { CStr::from_ptr(name) }
                .to_string_lossy()
                .into_owned();
            // SAFETY: caller passes valid NUL-terminated C strings.
            let value = unsafe { CStr::from_ptr(value) }
                .to_string_lossy()
                .into_owned();
            self.options.lock().unwrap().push((name, value));
            0
        }
        unsafe fn set_property(
            &self,
            _: *mut MpvHandle,
            _: *const c_char,
            _: c_int,
            _: *const c_void,
        ) -> c_int {
            0
        }
        unsafe fn command(&self, _: *mut MpvHandle, _: *const *const c_char) -> c_int {
            0
        }
        unsafe fn command_node_async(&self, _: *mut MpvHandle, _: u64, _: *const MpvNode) -> c_int {
            -1
        }
        unsafe fn observe_property(
            &self,
            _: *mut MpvHandle,
            ud: u64,
            name: *const c_char,
            format: c_int,
        ) -> c_int {
            // SAFETY: caller passes a valid NUL-terminated C string.
            let name = unsafe { CStr::from_ptr(name) }
                .to_string_lossy()
                .into_owned();
            self.observed.lock().unwrap().push((ud, name, format));
            0
        }
        unsafe fn wait_event(&self, _: *mut MpvHandle, _: f64) -> *const MpvEvent {
            let next = self.events.lock().unwrap().pop_front();
            let mut cur = self.current_event.lock().unwrap();
            match next {
                Some(ScriptEvent::FileLoaded) => {
                    cur.event = MpvEvent {
                        event_id: MPV_EVENT_FILE_LOADED,
                        error: 0,
                        reply_userdata: 0,
                        data: std::ptr::null_mut(),
                    };
                }
                Some(ScriptEvent::Duration(secs)) => {
                    cur.value = secs;
                    cur.prop = MpvEventProperty {
                        name: c"duration".as_ptr(),
                        format: MPV_FORMAT_DOUBLE,
                        data: (&mut cur.value as *mut f64).cast::<c_void>(),
                    };
                    cur.event = MpvEvent {
                        event_id: MPV_EVENT_PROPERTY_CHANGE,
                        error: 0,
                        reply_userdata: 0,
                        data: (&mut cur.prop as *mut MpvEventProperty).cast::<c_void>(),
                    };
                }
                Some(ScriptEvent::EndFile) => {
                    cur.event = MpvEvent {
                        event_id: MPV_EVENT_END_FILE,
                        error: 0,
                        reply_userdata: 0,
                        data: std::ptr::null_mut(),
                    };
                }
                None => {
                    cur.event = MpvEvent {
                        event_id: 0,
                        error: 0,
                        reply_userdata: 0,
                        data: std::ptr::null_mut(),
                    };
                }
            }
            &cur.event
        }
        unsafe fn error_string(&self, _: c_int) -> *const c_char {
            c"".as_ptr()
        }
        unsafe fn free(&self, _: *mut c_void) {}
        unsafe fn free_node_contents(&self, _: *mut MpvNode) {}
        fn client_api_version(&self) -> u64 {
            super::super::ffi::EXPECTED_CLIENT_API_VERSION
        }
    }

    use super::super::ffi::{MpvEvent, MpvNode};

    #[tokio::test]
    async fn sai_r5_the_length_is_read_without_a_sound_file() {
        let api = ScriptedApi::new(vec![ScriptEvent::Duration(12.345), ScriptEvent::FileLoaded]);
        let ms = length(LengthRequest {
            api: api.clone(),
            url: "http://127.0.0.1:1/stream".into(),
            track: Some("2".into()),
            allow_file_in_debug: false,
        })
        .await
        .unwrap();
        assert_eq!(ms, 12_345);
        assert_eq!(api.terminates.load(Ordering::SeqCst), 1);
        assert_eq!(
            *api.observed.lock().unwrap(),
            vec![(0, "duration".into(), MPV_FORMAT_DOUBLE)]
        );
        let options = api.options.lock().unwrap().clone();
        for needed in [
            ("ao", "null"),
            ("vid", "no"),
            ("sid", "no"),
            ("pause", "yes"),
            ("aid", "2"),
            ("http-proxy", ""),
        ] {
            assert!(
                options.iter().any(|(k, v)| k == needed.0 && v == needed.1),
                "missing option {needed:?} in {options:?}"
            );
        }
        assert!(
            !options.iter().any(|(k, _)| k == "ao-pcm-file"),
            "length must not write a sound file"
        );

        let after_load =
            ScriptedApi::new(vec![ScriptEvent::FileLoaded, ScriptEvent::Duration(2.5)]);
        assert_eq!(
            length(LengthRequest {
                api: after_load,
                url: "http://127.0.0.1:1/stream".into(),
                track: None,
                allow_file_in_debug: false,
            })
            .await,
            Ok(2_500)
        );

        for bad in [0.0, -3.0, f64::NAN, f64::INFINITY] {
            let api = ScriptedApi::new(vec![ScriptEvent::FileLoaded, ScriptEvent::Duration(bad)]);
            assert!(
                length(LengthRequest {
                    api: api.clone(),
                    url: "http://127.0.0.1:1/stream".into(),
                    track: None,
                    allow_file_in_debug: false,
                })
                .await
                .is_err(),
                "must refuse duration {bad}"
            );
            assert_eq!(api.terminates.load(Ordering::SeqCst), 1);
        }

        let ended = ScriptedApi::new(vec![ScriptEvent::EndFile]);
        assert!(
            length(LengthRequest {
                api: ended,
                url: "http://127.0.0.1:1/stream".into(),
                track: None,
                allow_file_in_debug: false,
            })
            .await
            .is_err()
        );
    }

    #[tokio::test]
    async fn sai_r5_a_sound_file_never_grows_without_an_end() {
        let dir = tempfile::tempdir().unwrap();
        let output = dir.path().join("sound.wav");
        let piece = Piece {
            start_ms: 0,
            length_ms: 1_000,
        };
        let most = piece.length_ms * crate::limits::SAI_WAV_BYTES_PER_MS
            + crate::limits::SAI_SOUND_SPARE_BYTES;
        std::fs::File::create(&output)
            .unwrap()
            .set_len(most + 1)
            .unwrap();
        // The program goes on without an end: only the size ends the work.
        let api = ScriptedApi::new(Vec::new());
        let result = decode(DecodeRequest {
            api: api.clone(),
            url: "http://127.0.0.1:1/stream".into(),
            output: output.clone(),
            piece,
            track: None,
            allow_file_in_debug: false,
        })
        .await;
        assert_eq!(result, Err(DecodeError));
        assert!(!output.exists());
        assert_eq!(api.terminates.load(Ordering::SeqCst), 1);
        let options = api.options.lock().unwrap();
        assert!(options.iter().all(|(k, _)| k != "audio-stream-silence"));
    }

    #[cfg(debug_assertions)]
    #[tokio::test]
    async fn sai_r5_native_decodes_own_wav() {
        let Ok(api) = super::super::lib::MpvLib::load_from_current_exe() else {
            return;
        };
        let dir = tempfile::tempdir().unwrap();
        let input = dir.path().join("input.wav");
        let output = dir.path().join("output.wav");
        let mut wav = Vec::new();
        wav.extend_from_slice(b"RIFF");
        wav.extend_from_slice(&(36u32 + 32000).to_le_bytes());
        wav.extend_from_slice(b"WAVEfmt ");
        wav.extend_from_slice(&16u32.to_le_bytes());
        wav.extend_from_slice(&1u16.to_le_bytes());
        wav.extend_from_slice(&1u16.to_le_bytes());
        wav.extend_from_slice(&16000u32.to_le_bytes());
        wav.extend_from_slice(&32000u32.to_le_bytes());
        wav.extend_from_slice(&2u16.to_le_bytes());
        wav.extend_from_slice(&16u16.to_le_bytes());
        wav.extend_from_slice(b"data");
        wav.extend_from_slice(&32000u32.to_le_bytes());
        wav.resize(32044, 0);
        std::fs::write(&input, wav).unwrap();
        let ms = super::length(super::LengthRequest {
            api: api.clone(),
            url: input.to_string_lossy().into_owned(),
            track: None,
            allow_file_in_debug: true,
        })
        .await
        .unwrap();
        assert_eq!(ms, 1000);
        super::decode(super::DecodeRequest {
            api,
            url: input.to_string_lossy().into_owned(),
            output: output.clone(),
            piece: mypikpak_core::playback::subtitle_ai::Piece {
                start_ms: 0,
                length_ms: 500,
            },
            track: None,
            allow_file_in_debug: true,
        })
        .await
        .unwrap();
        assert!(super::validate_wav(&output).is_ok());
    }
    #[test]
    fn sai_r5_a_broken_sound_file_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("broken.wav");
        std::fs::write(&path, b"RIFF\x04\0\0\0WAVE").unwrap();
        assert!(super::validate_wav(&path).is_err());
    }

    #[test]
    fn sai_r5_the_header_libmpv_writes_is_accepted() {
        // The first 16 bytes of `fmt ` in a file of libmpv: tag 0xFFFE, mono, 16 kHz, 16 bit.
        let libmpv = [
            0xfe, 0xff, 1, 0, 0x80, 0x3e, 0, 0, 0, 0x7d, 0, 0, 2, 0, 16, 0,
        ];
        assert!(is_speech_format(&libmpv));
        let mut plain = libmpv;
        plain[..2].copy_from_slice(&1u16.to_le_bytes());
        assert!(is_speech_format(&plain));
        for (at, value) in [(0, 3), (2, 2), (4, 0x44), (14, 24)] {
            let mut other = plain;
            other[at] = value;
            assert!(!is_speech_format(&other), "byte {at} = {value}");
        }
    }
}
