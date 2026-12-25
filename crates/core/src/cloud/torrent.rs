//! Pure, bounded bencode v1 `.torrent` parser (LC-36).

use std::fmt::Write;

use mypikpak_domain::error::DomainError;

pub use crate::limits::{TORRENT_MAX_BYTES, TORRENT_MAX_DEPTH};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TorrentParseError {
    TooLarge,
    Invalid,
}

impl TorrentParseError {
    pub fn into_domain_error(self) -> DomainError {
        match self {
            TorrentParseError::TooLarge => DomainError::TorrentTooLarge,
            TorrentParseError::Invalid => DomainError::TorrentInvalid,
        }
    }
}

enum Frame<'a> {
    List,
    Dict {
        is_top: bool,
        is_info: bool,
        expecting_key: bool,
        pending_key: Option<&'a [u8]>,
    },
}

/// Parses a bencoded `.torrent` payload without recursion or unbounded
/// allocation, hands the raw top-level `info` dictionary value to the SHA-1
/// of the caller, and returns a `magnet:?xt=urn:btih:<40 hex>` URI.
// reuse-ignore: pure parser of the bytes; pick_torrent is the native open-file dialog
pub fn torrent_to_magnet(
    bytes: &[u8],
    sha1: impl FnOnce(&[u8]) -> [u8; 20],
) -> Result<String, TorrentParseError> {
    if bytes.len() > TORRENT_MAX_BYTES {
        return Err(TorrentParseError::TooLarge);
    }
    if bytes.first() != Some(&b'd') {
        return Err(TorrentParseError::Invalid);
    }

    let mut stack: Vec<Frame<'_>> = Vec::with_capacity(8);
    stack.push(Frame::Dict {
        is_top: true,
        is_info: false,
        expecting_key: true,
        pending_key: None,
    });

    let mut pos = 1usize;
    let mut info_start: Option<usize> = None;
    let mut info_end: Option<usize> = None;
    let mut info_has_pieces = false;
    let mut info_has_name = false;

    while let Some(top) = stack.last_mut() {
        let &byte = bytes.get(pos).ok_or(TorrentParseError::Invalid)?;
        if byte == b'e' {
            if matches!(
                top,
                Frame::Dict {
                    expecting_key: false,
                    ..
                }
            ) {
                return Err(TorrentParseError::Invalid);
            }
            let finished = stack.pop().ok_or(TorrentParseError::Invalid)?;
            pos += 1;
            if matches!(finished, Frame::Dict { is_info: true, .. }) {
                info_end = Some(pos);
            }
            if let Some(Frame::Dict {
                expecting_key,
                pending_key,
                ..
            }) = stack.last_mut()
            {
                *expecting_key = true;
                *pending_key = None;
            }
            continue;
        }

        if let Frame::Dict {
            is_top,
            expecting_key,
            pending_key,
            ..
        } = top
            && *expecting_key
        {
            let key = parse_bytes(bytes, &mut pos)?;
            *expecting_key = false;
            *pending_key = Some(key);
            if *is_top && key == b"info" {
                if info_start.is_some() {
                    return Err(TorrentParseError::Invalid);
                }
                info_start = Some(pos);
            }
            continue;
        }

        let (entering_info, in_info_key) = match top {
            Frame::Dict {
                is_top,
                is_info,
                pending_key,
                ..
            } => (
                *is_top && *pending_key == Some(b"info".as_slice()),
                if *is_info { *pending_key } else { None },
            ),
            Frame::List => (false, None),
        };

        match byte {
            b'd' => {
                if stack.len() >= TORRENT_MAX_DEPTH {
                    return Err(TorrentParseError::Invalid);
                }
                pos += 1;
                stack.push(Frame::Dict {
                    is_top: false,
                    is_info: entering_info,
                    expecting_key: true,
                    pending_key: None,
                });
            }
            b'l' => {
                if entering_info || stack.len() >= TORRENT_MAX_DEPTH {
                    return Err(TorrentParseError::Invalid);
                }
                pos += 1;
                stack.push(Frame::List);
            }
            b'i' => {
                if entering_info {
                    return Err(TorrentParseError::Invalid);
                }
                skip_int(bytes, &mut pos)?;
                reset_dict_key(stack.last_mut());
            }
            b'0'..=b'9' => {
                if entering_info {
                    return Err(TorrentParseError::Invalid);
                }
                let value = parse_bytes(bytes, &mut pos)?;
                if in_info_key == Some(b"pieces".as_slice()) {
                    if value.is_empty() || value.len() % 20 != 0 {
                        return Err(TorrentParseError::Invalid);
                    }
                    info_has_pieces = true;
                } else if (in_info_key == Some(b"name".as_slice())
                    || in_info_key == Some(b"name.utf-8".as_slice()))
                    && !value.is_empty()
                {
                    info_has_name = true;
                }
                reset_dict_key(stack.last_mut());
            }
            _ => return Err(TorrentParseError::Invalid),
        }
    }

    if pos != bytes.len() || !info_has_pieces || !info_has_name {
        return Err(TorrentParseError::Invalid);
    }
    let (Some(start), Some(end)) = (info_start, info_end) else {
        return Err(TorrentParseError::Invalid);
    };
    let info_bytes = bytes.get(start..end).ok_or(TorrentParseError::Invalid)?;
    let mut hex = String::with_capacity(40);
    for byte in sha1(info_bytes) {
        let _ = write!(&mut hex, "{byte:02x}");
    }
    Ok(format!("magnet:?xt=urn:btih:{hex}"))
}

fn reset_dict_key(frame: Option<&mut Frame<'_>>) {
    if let Some(Frame::Dict {
        expecting_key,
        pending_key,
        ..
    }) = frame
    {
        *expecting_key = true;
        *pending_key = None;
    }
}

fn parse_bytes<'a>(bytes: &'a [u8], pos: &mut usize) -> Result<&'a [u8], TorrentParseError> {
    let first = *bytes.get(*pos).ok_or(TorrentParseError::Invalid)?;
    if !first.is_ascii_digit() {
        return Err(TorrentParseError::Invalid);
    }
    let mut len = 0usize;
    let mut digits = 0usize;
    while let Some(&b) = bytes.get(*pos) {
        if b == b':' {
            if digits == 0 {
                return Err(TorrentParseError::Invalid);
            }
            *pos += 1;
            let end = pos.checked_add(len).ok_or(TorrentParseError::Invalid)?;
            let slice = bytes.get(*pos..end).ok_or(TorrentParseError::Invalid)?;
            *pos = end;
            return Ok(slice);
        }
        if !b.is_ascii_digit() {
            return Err(TorrentParseError::Invalid);
        }
        if digits == 1 && first == b'0' {
            return Err(TorrentParseError::Invalid);
        }
        len = len
            .checked_mul(10)
            .and_then(|acc| acc.checked_add(usize::from(b - b'0')))
            .ok_or(TorrentParseError::Invalid)?;
        digits += 1;
        *pos += 1;
    }
    Err(TorrentParseError::Invalid)
}

fn skip_int(bytes: &[u8], pos: &mut usize) -> Result<(), TorrentParseError> {
    if bytes.get(*pos) != Some(&b'i') {
        return Err(TorrentParseError::Invalid);
    }
    *pos += 1;
    let negative = bytes.get(*pos) == Some(&b'-');
    if negative {
        *pos += 1;
    }
    let mut first_digit: Option<u8> = None;
    let mut digits = 0usize;
    while let Some(&b) = bytes.get(*pos) {
        if b == b'e' {
            if digits == 0 {
                return Err(TorrentParseError::Invalid);
            }
            *pos += 1;
            return Ok(());
        }
        if !b.is_ascii_digit() {
            return Err(TorrentParseError::Invalid);
        }
        if let Some(first) = first_digit {
            if first == b'0' {
                return Err(TorrentParseError::Invalid);
            }
        } else {
            if negative && b == b'0' {
                return Err(TorrentParseError::Invalid);
            }
            first_digit = Some(b);
        }
        digits += 1;
        *pos += 1;
    }
    Err(TorrentParseError::Invalid)
}
