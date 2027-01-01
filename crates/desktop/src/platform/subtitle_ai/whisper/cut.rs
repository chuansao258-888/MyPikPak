//! Cuts pieces of a 16 kHz, mono, 16-bit PCM WAV file into separate WAV files
//! beside it without loading the whole source file into memory.

use crate::limits::{
    SAI_WAV_BYTES_PER_MS, SAI_WAV_BYTES_PER_SAMPLE, SAI_WAV_COPY_BUF_BYTES, SAI_WAV_HEADER_BYTES,
};
use mypikpak_core::playback::subtitle_ai::Piece;
use mypikpak_domain::error::DomainError;
use std::{
    fs::File,
    io::{Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
};

pub const SAMPLE_RATE: u32 = 16_000;
pub const CHANNELS: u16 = 1;
pub const BITS_PER_SAMPLE: u16 = 16;

/// A cut piece written to disk beside the source WAV file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CutPiece {
    pub piece: Piece,
    pub path: PathBuf,
}

struct DataRange {
    offset: u64,
    len: u64,
}

/// Cuts each requested `piece` from `source_wav` (times relative to the start
/// of `source_wav`) into a sibling WAV file beside it.
// reuse-ignore: Splits a PCM WAV into sibling piece files; second_pass is its caller.
pub fn cut_pieces(source_wav: &Path, pieces: &[Piece]) -> Result<Vec<CutPiece>, DomainError> {
    let parent = source_wav.parent().unwrap_or_else(|| Path::new("."));
    let stem = source_wav
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("piece");
    let mut source = File::open(source_wav).map_err(|_| DomainError::StorageFailed)?;
    let data = locate_pcm_data(&mut source)?;
    let mut buffer = [0u8; SAI_WAV_COPY_BUF_BYTES];
    let mut out = Vec::with_capacity(pieces.len());

    for (index, &piece) in pieces.iter().enumerate() {
        let start_byte =
            align_sample(piece.start_ms.saturating_mul(SAI_WAV_BYTES_PER_MS)).min(data.len);
        let max_len = data.len.saturating_sub(start_byte);
        let byte_len =
            align_sample(piece.length_ms.saturating_mul(SAI_WAV_BYTES_PER_MS)).min(max_len);
        let byte_len_u32 = u32::try_from(byte_len).map_err(|_| DomainError::InvalidInput)?;

        let path = parent.join(format!("{stem}.part-{index}.wav"));
        let mut target = File::create(&path).map_err(|_| DomainError::StorageFailed)?;
        target
            .write_all(&wav_header(byte_len_u32))
            .map_err(|_| DomainError::StorageFailed)?;

        source
            .seek(SeekFrom::Start(data.offset.saturating_add(start_byte)))
            .map_err(|_| DomainError::StorageFailed)?;
        copy_exact_len(&mut source, &mut target, byte_len, &mut buffer)?;
        target.flush().map_err(|_| DomainError::StorageFailed)?;
        out.push(CutPiece { piece, path });
    }
    Ok(out)
}

fn align_sample(bytes: u64) -> u64 {
    bytes - (bytes % SAI_WAV_BYTES_PER_SAMPLE)
}

// reuse-ignore: Returns PCM data chunk offset and length for seeking; decode::validate_wav only returns ok/err.
fn locate_pcm_data(file: &mut File) -> Result<DataRange, DomainError> {
    let mut riff = [0u8; 12];
    file.read_exact(&mut riff)
        .map_err(|_| DomainError::InvalidInput)?;
    if &riff[0..4] != b"RIFF" || &riff[8..12] != b"WAVE" {
        return Err(DomainError::InvalidInput);
    }

    let mut fmt_ok = false;
    let mut data: Option<DataRange> = None;
    let mut chunk_head = [0u8; 8];
    loop {
        match file.read_exact(&mut chunk_head) {
            Ok(()) => {}
            Err(err) if err.kind() == std::io::ErrorKind::UnexpectedEof => break,
            Err(_) => return Err(DomainError::StorageFailed),
        }
        let id = &chunk_head[0..4];
        let size =
            u32::from_le_bytes([chunk_head[4], chunk_head[5], chunk_head[6], chunk_head[7]]) as u64;
        let pad = size & 1;

        if id == b"fmt " {
            if size < 16 {
                return Err(DomainError::InvalidInput);
            }
            let mut fmt = [0u8; 16];
            file.read_exact(&mut fmt)
                .map_err(|_| DomainError::InvalidInput)?;
            if !crate::platform::mpv::decode::is_speech_format(&fmt) {
                return Err(DomainError::InvalidInput);
            }
            fmt_ok = true;
            let remaining = (size - 16).saturating_add(pad);
            if remaining > 0 {
                file.seek(SeekFrom::Current(remaining as i64))
                    .map_err(|_| DomainError::StorageFailed)?;
            }
        } else if id == b"data" {
            let offset = file
                .stream_position()
                .map_err(|_| DomainError::StorageFailed)?;
            data = Some(DataRange { offset, len: size });
            let skip = size.saturating_add(pad);
            if fmt_ok {
                break;
            }
            file.seek(SeekFrom::Current(skip as i64))
                .map_err(|_| DomainError::StorageFailed)?;
        } else {
            let skip = size.saturating_add(pad);
            file.seek(SeekFrom::Current(skip as i64))
                .map_err(|_| DomainError::StorageFailed)?;
        }
    }

    if !fmt_ok {
        return Err(DomainError::InvalidInput);
    }
    data.ok_or(DomainError::InvalidInput)
}

fn copy_exact_len(
    source: &mut File,
    target: &mut File,
    mut remaining: u64,
    buffer: &mut [u8; SAI_WAV_COPY_BUF_BYTES],
) -> Result<(), DomainError> {
    while remaining > 0 {
        let want = remaining.min(buffer.len() as u64) as usize;
        let read = source
            .read(&mut buffer[..want])
            .map_err(|_| DomainError::StorageFailed)?;
        if read == 0 {
            return Err(DomainError::InvalidInput);
        }
        target
            .write_all(&buffer[..read])
            .map_err(|_| DomainError::StorageFailed)?;
        remaining -= read as u64;
    }
    Ok(())
}

// reuse-ignore: Builds a 44-byte RIFF/WAVE header for writing cut WAV pieces; validate_wav only reads.
pub(super) fn wav_header(data_len: u32) -> [u8; SAI_WAV_HEADER_BYTES] {
    let byte_rate = SAMPLE_RATE * (CHANNELS as u32) * (BITS_PER_SAMPLE as u32 / 8);
    let block_align = CHANNELS * (BITS_PER_SAMPLE / 8);
    let mut header = [0u8; SAI_WAV_HEADER_BYTES];
    header[0..4].copy_from_slice(b"RIFF");
    header[4..8].copy_from_slice(&(36u32.saturating_add(data_len)).to_le_bytes());
    header[8..12].copy_from_slice(b"WAVE");
    header[12..16].copy_from_slice(b"fmt ");
    header[16..20].copy_from_slice(&16u32.to_le_bytes());
    header[20..22].copy_from_slice(&1u16.to_le_bytes());
    header[22..24].copy_from_slice(&CHANNELS.to_le_bytes());
    header[24..28].copy_from_slice(&SAMPLE_RATE.to_le_bytes());
    header[28..32].copy_from_slice(&byte_rate.to_le_bytes());
    header[32..34].copy_from_slice(&block_align.to_le_bytes());
    header[34..36].copy_from_slice(&BITS_PER_SAMPLE.to_le_bytes());
    header[36..40].copy_from_slice(b"data");
    header[40..44].copy_from_slice(&data_len.to_le_bytes());
    header
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write_test_wav(path: &Path, samples: &[i16], with_junk: bool) {
        let mut data = Vec::with_capacity(samples.len() * 2);
        for sample in samples {
            data.extend_from_slice(&sample.to_le_bytes());
        }
        let junk = if with_junk {
            b"JUNK\x04\x00\x00\x00test".as_slice()
        } else {
            b"".as_slice()
        };
        let mut file = File::create(path).unwrap();
        let riff_size = (36 + junk.len() + data.len()) as u32;
        let mut head = wav_header(data.len() as u32);
        head[4..8].copy_from_slice(&riff_size.to_le_bytes());
        file.write_all(&head[0..36]).unwrap();
        file.write_all(junk).unwrap();
        file.write_all(&head[36..44]).unwrap();
        file.write_all(&data).unwrap();
    }

    fn read_samples(path: &Path) -> Vec<i16> {
        let bytes = std::fs::read(path).unwrap();
        assert_eq!(&bytes[0..4], b"RIFF");
        assert_eq!(&bytes[8..12], b"WAVE");
        let data_len = u32::from_le_bytes([bytes[40], bytes[41], bytes[42], bytes[43]]) as usize;
        assert_eq!(bytes.len(), SAI_WAV_HEADER_BYTES + data_len);
        bytes[SAI_WAV_HEADER_BYTES..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| i16::from_le_bytes(*pair))
            .collect()
    }

    #[test]
    fn sai_r10_a_file_of_libmpv_is_cut() {
        let dir = tempfile::tempdir().unwrap();
        let wav = dir.path().join("sound.wav");
        let samples: Vec<i16> = (0..1_600).map(|i| i as i16).collect();
        write_test_wav(&wav, &samples, false);
        let plain = std::fs::read(&wav).unwrap();
        // libmpv: `fmt ` of 40 bytes with the extensible tag.
        let mut file = plain[..36].to_vec();
        file[16..20].copy_from_slice(&40u32.to_le_bytes());
        file[20..22].copy_from_slice(&0xFFFEu16.to_le_bytes());
        file.extend_from_slice(&[0; 24]);
        file.extend_from_slice(&plain[36..]);
        std::fs::write(&wav, file).unwrap();

        let cut = cut_pieces(&wav, &[Piece::between(25, 60)]).unwrap();
        assert_eq!(read_samples(&cut[0].path), samples[400..960]);
    }

    #[test]
    fn sai_r10_a_piece_of_sound_is_cut_out_exactly() {
        let dir = tempfile::tempdir().unwrap();
        let wav = dir.path().join("sound.wav");
        // 100 ms of 16 kHz mono audio = 1,600 samples.
        let samples: Vec<i16> = (0..1_600).map(|i| i as i16).collect();
        write_test_wav(&wav, &samples, true);

        let cut = cut_pieces(&wav, &[Piece::between(25, 60), Piece::between(80, 120)]).unwrap();
        assert_eq!(cut.len(), 2);
        assert_eq!(cut[0].path.parent(), wav.parent());
        assert_eq!(read_samples(&cut[0].path), samples[400..960]);
        assert_eq!(read_samples(&cut[1].path), samples[1_280..1_600]);
    }

    #[test]
    fn wrong_wav_format_is_rejected() {
        let dir = tempfile::tempdir().unwrap();
        let wav = dir.path().join("bad.wav");
        let mut head = wav_header(0);
        // Set sample rate to 44_100 instead of 16_000.
        head[24..28].copy_from_slice(&44_100u32.to_le_bytes());
        std::fs::write(&wav, head).unwrap();
        assert_eq!(
            cut_pieces(&wav, &[Piece::between(0, 10)]),
            Err(DomainError::InvalidInput)
        );
    }
}
