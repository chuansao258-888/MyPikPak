//! Windowless libmpv sound extraction.

use super::{
    ffi::{
        MPV_END_FILE_REASON_EOF, MPV_EVENT_END_FILE, MPV_EVENT_SHUTDOWN, MpvApi, MpvEventEndFile,
        MpvHandle,
    },
    player::fixed_options,
};
use mypikpak_core::playback::subtitle_ai::Piece;
use std::{
    ffi::CString,
    io::{Read, Seek, SeekFrom},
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

struct DecodeJob<'a> {
    api: Arc<dyn MpvApi>,
    url: &'a str,
    output: &'a Path,
    piece: Piece,
    track: Option<&'a str>,
    allow_file: bool,
    cancelled: &'a AtomicBool,
}

/// Decode one piece; dropping this future requests termination of its worker.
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
    // SAFETY: the API owns the returned handle until the guard destroys it.
    let raw = unsafe { api.create() };
    if raw.is_null() {
        return Err(DecodeError);
    }
    let handle = Handle { api, raw };
    let mut options: Vec<(String, String)> = fixed_options(allow_file)
        .into_iter()
        .filter(|(name, _)| !matches!(*name, "vo" | "gpu-api" | "keep-open" | "idle"))
        .map(|(k, v)| (k.into(), v.into()))
        .collect();
    options.extend([
        ("vid".into(), "no".into()),
        ("sid".into(), "no".into()),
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
    ]);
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
    let url = CString::new(url).map_err(|_| DecodeError)?;
    let args = [c"loadfile".as_ptr(), url.as_ptr(), std::ptr::null()];
    // SAFETY: the argument array and strings remain valid for the call.
    if unsafe { handle.api.command(raw, args.as_ptr()) } < 0 {
        return Err(DecodeError);
    }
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
                .wait_event(raw, crate::limits::SAI_SOUND_EVENT_WAIT.as_secs_f64())
                .as_ref()
        };
        let Some(event) = event else {
            return Err(DecodeError);
        };
        if event.event_id == MPV_EVENT_SHUTDOWN {
            return Err(DecodeError);
        }
        if event.event_id == MPV_EVENT_END_FILE {
            if event.data.is_null() {
                return Err(DecodeError);
            }
            // SAFETY: end-file events carry an MpvEventEndFile until the next wait.
            let end = unsafe { &*(event.data as *const MpvEventEndFile) };
            if end.reason != MPV_END_FILE_REASON_EOF || end.error < 0 {
                return Err(DecodeError);
            }
            break;
        }
    }
    drop(handle);
    validate_wav(output)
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
            format = u16::from_le_bytes([fmt[0], fmt[1]]) == 1
                && u16::from_le_bytes([fmt[2], fmt[3]]) == 1
                && u32::from_le_bytes([fmt[4], fmt[5], fmt[6], fmt[7]]) == 16000
                && u16::from_le_bytes([fmt[14], fmt[15]]) == 16;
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
}
