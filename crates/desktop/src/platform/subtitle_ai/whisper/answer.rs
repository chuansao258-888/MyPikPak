//! Byte-level parser for `whisper-cli -ojf` JSON output.
//!
//! Whisper can split a multi-byte UTF-8 sign across neighbouring BPE tokens,
//! producing invalid UTF-8 inside token `"text"` values. Parsing from raw bytes
//! lets us join those bytes back into whole signs without dropping any line.

use mypikpak_core::playback::subtitle_ai::{HeardLine, LanguageCode, SignTime};
use mypikpak_domain::error::DomainError;

/// Parsed result of one `whisper-cli -ojf` JSON file.
#[derive(Clone, Debug, PartialEq)]
pub struct Answer {
    pub language: LanguageCode,
    pub lines: Vec<HeardLine>,
}

/// Parses a `-ojf` JSON file from raw bytes and shifts all times by
/// `piece_start_ms` so every line and sign uses film time (SAI-R10).
pub fn parse(bytes: &[u8], piece_start_ms: u64) -> Result<Answer, DomainError> {
    let mut reader = JsonReader::new(bytes);
    reader.skip_ws();
    reader.expect_byte(b'{')?;

    let mut language: Option<String> = None;
    let mut segments: Vec<RawSegment> = Vec::new();
    let mut first = true;
    loop {
        reader.skip_ws();
        if reader.take_byte(b'}') {
            break;
        }
        if !first {
            reader.expect_byte(b',')?;
            reader.skip_ws();
        }
        first = false;
        let key = reader.read_string_bytes()?;
        reader.skip_ws();
        reader.expect_byte(b':')?;
        reader.skip_ws();
        match key.as_slice() {
            b"result" => language = reader.read_result_language()?,
            b"transcription" => segments = reader.read_transcription()?,
            _ => reader.skip_value()?,
        }
    }
    reader.skip_ws();
    if !reader.is_eof() {
        return Err(DomainError::InvalidInput);
    }

    let language = language
        .as_deref()
        .ok_or(DomainError::InvalidInput)
        .and_then(LanguageCode::parse)?;
    let lines = segments
        .into_iter()
        .filter_map(|seg| build_line(seg, piece_start_ms))
        .collect();
    Ok(Answer { language, lines })
}

struct RawOffsets {
    from: u64,
    to: u64,
}

struct RawToken {
    text: Vec<u8>,
    offsets: RawOffsets,
    p: f64,
}

struct RawSegment {
    offsets: RawOffsets,
    text: Vec<u8>,
    tokens: Vec<RawToken>,
}

fn is_special_token(text: &[u8]) -> bool {
    text.starts_with(b"[_") && text.ends_with(b"]")
}

// reuse-ignore: Converts raw whisper-cli BPE tokens (joining split UTF-8 bytes) into a HeardLine; distinct from core lines::prepare.
fn build_line(seg: RawSegment, piece_start_ms: u64) -> Option<HeardLine> {
    let text = String::from_utf8_lossy(&seg.text).trim().to_owned();
    if text.is_empty() {
        return None;
    }

    let mut signs: Vec<SignTime> = Vec::new();
    let mut pending_bytes: Vec<u8> = Vec::new();
    let mut pending_start: Option<u64> = None;
    let mut pending_end: u64 = 0;
    let mut log_p_sum: f64 = 0.0;
    let mut log_p_count: u64 = 0;

    for token in seg.tokens {
        if is_special_token(&token.text) {
            continue;
        }
        let prob = if token.p.is_finite() {
            token.p.max(f64::MIN_POSITIVE)
        } else {
            f64::MIN_POSITIVE
        };
        log_p_sum += prob.ln();
        log_p_count += 1;

        if pending_start.is_none() {
            pending_start = Some(token.offsets.from);
        }
        pending_end = pending_end.max(token.offsets.to);
        pending_bytes.extend_from_slice(&token.text);

        let chars = drain_complete_chars(&mut pending_bytes);
        if !chars.is_empty() {
            let start = piece_start_ms.saturating_add(pending_start.unwrap_or(seg.offsets.from));
            let end = piece_start_ms.saturating_add(pending_end).max(start);
            push_timed_chars(&mut signs, &chars, start, end);
            pending_start = if pending_bytes.is_empty() {
                None
            } else {
                Some(token.offsets.from)
            };
            pending_end = if pending_bytes.is_empty() {
                0
            } else {
                token.offsets.to
            };
        }
    }

    let confidence = if log_p_count > 0 {
        (log_p_sum / log_p_count as f64) as f32
    } else {
        f32::NEG_INFINITY
    };
    let start_ms = piece_start_ms.saturating_add(seg.offsets.from);
    let end_ms = piece_start_ms.saturating_add(seg.offsets.to).max(start_ms);
    move_into_line(&mut signs, start_ms, end_ms);

    Some(HeardLine {
        start_ms,
        end_ms,
        text,
        confidence,
        signs,
    })
}

/// With `--vad` whisper-cli gives the line in film time, but its tokens in the
/// time of the sound without the silence. Such signs are laid over the line.
fn move_into_line(signs: &mut [SignTime], start_ms: u64, end_ms: u64) {
    let (Some(from), Some(to)) = (
        signs.first().map(|sign| sign.start_ms),
        signs.iter().map(|sign| sign.end_ms).max(),
    ) else {
        return;
    };
    if from >= start_ms && to <= end_ms {
        return;
    }
    let (length, heard) = (end_ms - start_ms, to.saturating_sub(from).max(1));
    let at = |ms: u64| start_ms + ms.saturating_sub(from).min(heard) * length / heard;
    for sign in signs {
        (sign.start_ms, sign.end_ms) = (at(sign.start_ms), at(sign.end_ms));
    }
}

/// Extracts all complete UTF-8 characters from `buf`, leaving any trailing
/// incomplete multi-byte sequence in `buf` for the next token.
fn drain_complete_chars(buf: &mut Vec<u8>) -> Vec<char> {
    let mut chars = Vec::new();
    let mut offset = 0;
    while offset < buf.len() {
        match std::str::from_utf8(&buf[offset..]) {
            Ok(valid) => {
                chars.extend(valid.chars());
                offset = buf.len();
                break;
            }
            Err(err) => {
                let valid_up_to = err.valid_up_to();
                if valid_up_to > 0
                    && let Ok(valid) = std::str::from_utf8(&buf[offset..offset + valid_up_to])
                {
                    chars.extend(valid.chars());
                }
                offset += valid_up_to;
                match err.error_len() {
                    Some(bad_len) => {
                        offset += bad_len;
                    }
                    None => break,
                }
            }
        }
    }
    buf.drain(..offset);
    chars
}

fn push_timed_chars(out: &mut Vec<SignTime>, chars: &[char], start_ms: u64, end_ms: u64) {
    let length = end_ms.saturating_sub(start_ms);
    let count = chars.len().max(1) as u64;
    let at = |index: usize| start_ms.saturating_add(length.saturating_mul(index as u64) / count);
    for (index, &sign) in chars.iter().enumerate() {
        out.push(SignTime {
            sign,
            start_ms: at(index),
            end_ms: at(index + 1),
        });
    }
}

struct JsonReader<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> JsonReader<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        let start = if bytes.starts_with(b"\xEF\xBB\xBF") {
            3
        } else {
            0
        };
        Self { bytes, pos: start }
    }

    fn is_eof(&self) -> bool {
        self.pos >= self.bytes.len()
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn next_byte(&mut self) -> Result<u8, DomainError> {
        let byte = self.peek().ok_or(DomainError::InvalidInput)?;
        self.pos += 1;
        Ok(byte)
    }

    fn take_byte(&mut self, expected: u8) -> bool {
        if self.peek() == Some(expected) {
            self.pos += 1;
            true
        } else {
            false
        }
    }

    fn expect_byte(&mut self, expected: u8) -> Result<(), DomainError> {
        if self.next_byte()? == expected {
            Ok(())
        } else {
            Err(DomainError::InvalidInput)
        }
    }

    fn skip_ws(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\t' | b'\r' | b'\n')) {
            self.pos += 1;
        }
    }

    fn read_result_language(&mut self) -> Result<Option<String>, DomainError> {
        self.expect_byte(b'{')?;
        let mut language = None;
        let mut first = true;
        loop {
            self.skip_ws();
            if self.take_byte(b'}') {
                break;
            }
            if !first {
                self.expect_byte(b',')?;
                self.skip_ws();
            }
            first = false;
            let key = self.read_string_bytes()?;
            self.skip_ws();
            self.expect_byte(b':')?;
            self.skip_ws();
            if key == b"language" {
                let raw = self.read_string_bytes()?;
                language = Some(String::from_utf8(raw).map_err(|_| DomainError::InvalidInput)?);
            } else {
                self.skip_value()?;
            }
        }
        Ok(language)
    }

    fn read_transcription(&mut self) -> Result<Vec<RawSegment>, DomainError> {
        self.expect_byte(b'[')?;
        let mut segments = Vec::new();
        let mut first = true;
        loop {
            self.skip_ws();
            if self.take_byte(b']') {
                break;
            }
            if !first {
                self.expect_byte(b',')?;
                self.skip_ws();
            }
            first = false;
            segments.push(self.read_segment()?);
        }
        Ok(segments)
    }

    fn read_segment(&mut self) -> Result<RawSegment, DomainError> {
        self.expect_byte(b'{')?;
        let mut offsets: Option<RawOffsets> = None;
        let mut text: Option<Vec<u8>> = None;
        let mut tokens: Vec<RawToken> = Vec::new();
        let mut first = true;
        loop {
            self.skip_ws();
            if self.take_byte(b'}') {
                break;
            }
            if !first {
                self.expect_byte(b',')?;
                self.skip_ws();
            }
            first = false;
            let key = self.read_string_bytes()?;
            self.skip_ws();
            self.expect_byte(b':')?;
            self.skip_ws();
            match key.as_slice() {
                b"offsets" => offsets = Some(self.read_offsets()?),
                b"text" => text = Some(self.read_string_bytes()?),
                b"tokens" => tokens = self.read_tokens()?,
                _ => self.skip_value()?,
            }
        }
        Ok(RawSegment {
            offsets: offsets.ok_or(DomainError::InvalidInput)?,
            text: text.ok_or(DomainError::InvalidInput)?,
            tokens,
        })
    }

    fn read_tokens(&mut self) -> Result<Vec<RawToken>, DomainError> {
        self.expect_byte(b'[')?;
        let mut tokens = Vec::new();
        let mut first = true;
        loop {
            self.skip_ws();
            if self.take_byte(b']') {
                break;
            }
            if !first {
                self.expect_byte(b',')?;
                self.skip_ws();
            }
            first = false;
            tokens.push(self.read_token()?);
        }
        Ok(tokens)
    }

    fn read_token(&mut self) -> Result<RawToken, DomainError> {
        self.expect_byte(b'{')?;
        let mut text: Option<Vec<u8>> = None;
        let mut offsets: Option<RawOffsets> = None;
        let mut p: Option<f64> = None;
        let mut first = true;
        loop {
            self.skip_ws();
            if self.take_byte(b'}') {
                break;
            }
            if !first {
                self.expect_byte(b',')?;
                self.skip_ws();
            }
            first = false;
            let key = self.read_string_bytes()?;
            self.skip_ws();
            self.expect_byte(b':')?;
            self.skip_ws();
            match key.as_slice() {
                b"text" => text = Some(self.read_string_bytes()?),
                b"offsets" => offsets = Some(self.read_offsets()?),
                b"p" => p = Some(self.read_number_f64()?),
                _ => self.skip_value()?,
            }
        }
        Ok(RawToken {
            text: text.ok_or(DomainError::InvalidInput)?,
            offsets: offsets.ok_or(DomainError::InvalidInput)?,
            p: p.ok_or(DomainError::InvalidInput)?,
        })
    }

    fn read_offsets(&mut self) -> Result<RawOffsets, DomainError> {
        self.expect_byte(b'{')?;
        let mut from: Option<u64> = None;
        let mut to: Option<u64> = None;
        let mut first = true;
        loop {
            self.skip_ws();
            if self.take_byte(b'}') {
                break;
            }
            if !first {
                self.expect_byte(b',')?;
                self.skip_ws();
            }
            first = false;
            let key = self.read_string_bytes()?;
            self.skip_ws();
            self.expect_byte(b':')?;
            self.skip_ws();
            match key.as_slice() {
                b"from" => from = Some(self.read_offset_ms()?),
                b"to" => to = Some(self.read_offset_ms()?),
                _ => self.skip_value()?,
            }
        }
        Ok(RawOffsets {
            from: from.ok_or(DomainError::InvalidInput)?,
            to: to.ok_or(DomainError::InvalidInput)?,
        })
    }

    fn read_offset_ms(&mut self) -> Result<u64, DomainError> {
        let value = self.read_number_f64()?;
        if !value.is_finite() {
            return Err(DomainError::InvalidInput);
        }
        Ok(if value <= 0.0 {
            0
        } else {
            value.round() as u64
        })
    }

    fn read_number_f64(&mut self) -> Result<f64, DomainError> {
        let start = self.pos;
        self.consume_number()?;
        let slice = std::str::from_utf8(&self.bytes[start..self.pos])
            .map_err(|_| DomainError::InvalidInput)?;
        slice.parse::<f64>().map_err(|_| DomainError::InvalidInput)
    }

    fn consume_number(&mut self) -> Result<(), DomainError> {
        self.take_byte(b'-');
        match self.next_byte()? {
            b'0' => {}
            b'1'..=b'9' => {
                while matches!(self.peek(), Some(b'0'..=b'9')) {
                    self.pos += 1;
                }
            }
            _ => return Err(DomainError::InvalidInput),
        }
        if self.take_byte(b'.') {
            let mut saw_digit = false;
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.pos += 1;
                saw_digit = true;
            }
            if !saw_digit {
                return Err(DomainError::InvalidInput);
            }
        }
        if self.take_byte(b'e') || self.take_byte(b'E') {
            if !self.take_byte(b'+') {
                self.take_byte(b'-');
            }
            let mut saw_digit = false;
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.pos += 1;
                saw_digit = true;
            }
            if !saw_digit {
                return Err(DomainError::InvalidInput);
            }
        }
        Ok(())
    }

    /// Reads a JSON string literal into raw bytes, preserving arbitrary non-ASCII
    /// bytes while decoding standard JSON escapes including `\uXXXX` surrogates.
    fn read_string_bytes(&mut self) -> Result<Vec<u8>, DomainError> {
        self.expect_byte(b'"')?;
        let mut out = Vec::new();
        loop {
            let byte = self.next_byte()?;
            match byte {
                b'"' => return Ok(out),
                b'\\' => match self.next_byte()? {
                    b'"' => out.push(b'"'),
                    b'\\' => out.push(b'\\'),
                    b'/' => out.push(b'/'),
                    b'b' => out.push(0x08),
                    b'f' => out.push(0x0C),
                    b'n' => out.push(b'\n'),
                    b'r' => out.push(b'\r'),
                    b't' => out.push(b'\t'),
                    b'u' => {
                        let code = self.read_hex4()?;
                        let ch = if (0xD800..=0xDBFF).contains(&code) {
                            self.expect_byte(b'\\')?;
                            self.expect_byte(b'u')?;
                            let low = self.read_hex4()?;
                            if !(0xDC00..=0xDFFF).contains(&low) {
                                return Err(DomainError::InvalidInput);
                            }
                            let scalar =
                                0x10000 + (((code as u32 - 0xD800) << 10) | (low as u32 - 0xDC00));
                            char::from_u32(scalar).ok_or(DomainError::InvalidInput)?
                        } else {
                            char::from_u32(code as u32).ok_or(DomainError::InvalidInput)?
                        };
                        let mut encoded = [0u8; 4];
                        out.extend_from_slice(ch.encode_utf8(&mut encoded).as_bytes());
                    }
                    _ => return Err(DomainError::InvalidInput),
                },
                0x00..=0x1F => return Err(DomainError::InvalidInput),
                other => out.push(other),
            }
        }
    }

    fn read_hex4(&mut self) -> Result<u16, DomainError> {
        let mut value: u16 = 0;
        for _ in 0..4 {
            let digit = match self.next_byte()? {
                b @ b'0'..=b'9' => (b - b'0') as u16,
                b @ b'a'..=b'f' => (b - b'a' + 10) as u16,
                b @ b'A'..=b'F' => (b - b'A' + 10) as u16,
                _ => return Err(DomainError::InvalidInput),
            };
            value = (value << 4) | digit;
        }
        Ok(value)
    }

    fn skip_value(&mut self) -> Result<(), DomainError> {
        match self.peek().ok_or(DomainError::InvalidInput)? {
            b'"' => {
                let _ = self.read_string_bytes()?;
                Ok(())
            }
            b'{' => {
                self.pos += 1;
                let mut first = true;
                loop {
                    self.skip_ws();
                    if self.take_byte(b'}') {
                        return Ok(());
                    }
                    if !first {
                        self.expect_byte(b',')?;
                        self.skip_ws();
                    }
                    first = false;
                    let _ = self.read_string_bytes()?;
                    self.skip_ws();
                    self.expect_byte(b':')?;
                    self.skip_ws();
                    self.skip_value()?;
                }
            }
            b'[' => {
                self.pos += 1;
                let mut first = true;
                loop {
                    self.skip_ws();
                    if self.take_byte(b']') {
                        return Ok(());
                    }
                    if !first {
                        self.expect_byte(b',')?;
                        self.skip_ws();
                    }
                    first = false;
                    self.skip_value()?;
                }
            }
            b't' => self.expect_literal(b"true"),
            b'f' => self.expect_literal(b"false"),
            b'n' => self.expect_literal(b"null"),
            b'-' | b'0'..=b'9' => self.consume_number(),
            _ => Err(DomainError::InvalidInput),
        }
    }

    fn expect_literal(&mut self, literal: &[u8]) -> Result<(), DomainError> {
        let end = self.pos.saturating_add(literal.len());
        if self.bytes.get(self.pos..end) == Some(literal) {
            self.pos = end;
            Ok(())
        } else {
            Err(DomainError::InvalidInput)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sai_r10_a_sign_split_over_two_tokens_is_whole() {
        // UTF-8 for "朝" is [0xE6, 0x9C, 0x9D], split across two neighbouring tokens.
        let mut raw = Vec::new();
        raw.extend_from_slice(
            r#"{"result":{"language":"ja"},"transcription":[{"offsets":{"from":100,"to":900},"text":"朝だ","tokens":["#.as_bytes(),
        );
        raw.extend_from_slice(br#"{"text":"[_BEG_]","offsets":{"from":0,"to":0},"p":0.99},"#);
        raw.extend_from_slice(br#"{"text":""#);
        raw.extend_from_slice(&[0xE6, 0x9C]);
        raw.extend_from_slice(br#"","offsets":{"from":100,"to":250},"p":0.5},"#);
        raw.extend_from_slice(br#"{"text":""#);
        raw.extend_from_slice(&[0x9D]);
        raw.extend_from_slice(br#"","offsets":{"from":250,"to":400},"p":0.8},"#);
        raw.extend_from_slice(
            r#"{"text":"だ","offsets":{"from":400,"to":900},"p":0.9},"#.as_bytes(),
        );
        raw.extend_from_slice(br#"{"text":"[_TT_100]","offsets":{"from":900,"to":900},"p":0.99}"#);
        raw.extend_from_slice(br#"]}]} "#);

        let answer = parse(&raw, 0).unwrap();
        assert_eq!(answer.language.as_str(), "ja");
        assert_eq!(answer.lines.len(), 1);
        let line = &answer.lines[0];
        assert_eq!(line.text, "朝だ");
        assert_eq!(
            line.signs,
            vec![
                SignTime {
                    sign: '朝',
                    start_ms: 100,
                    end_ms: 400,
                },
                SignTime {
                    sign: 'だ',
                    start_ms: 400,
                    end_ms: 900,
                },
            ]
        );
        let expected_conf = ((0.5_f64.ln() + 0.8_f64.ln() + 0.9_f64.ln()) / 3.0) as f32;
        assert!((line.confidence - expected_conf).abs() < 1e-5);
    }

    #[test]
    fn sai_r10_times_are_those_of_the_film() {
        let raw = r#"{
            "systeminfo": "ignored",
            "result": {"language": "ja"},
            "transcription": [
                {
                    "offsets": {"from": 200, "to": 1400},
                    "text": "はい",
                    "tokens": [
                        {"text": "[_BEG_]", "offsets": {"from": 0, "to": 0}, "p": 0.99},
                        {"text": "は", "offsets": {"from": 200, "to": 600}, "p": 0.9},
                        {"text": "い", "offsets": {"from": 600, "to": 1400}, "p": 0.95}
                    ]
                }
            ]
        }"#
        .as_bytes();
        let answer = parse(raw, 60_000).unwrap();
        assert_eq!(answer.lines.len(), 1);
        let line = &answer.lines[0];
        assert_eq!(line.start_ms, 60_200);
        assert_eq!(line.end_ms, 61_400);
        assert_eq!(line.signs[0].start_ms, 60_200);
        assert_eq!(line.signs[0].end_ms, 60_600);
        assert_eq!(line.signs[1].start_ms, 60_600);
        assert_eq!(line.signs[1].end_ms, 61_400);
    }

    #[test]
    fn sai_r10_signs_of_a_file_heard_without_its_silence_are_laid_over_the_line() {
        // Real numbers of whisper-cli --vad: the line in film time, the tokens 12 s before it.
        let raw = r#"{"result":{"language":"ja"},"transcription":[{
            "offsets":{"from":50180,"to":52320},"text":"二三日",
            "tokens":[
                {"text":"二","offsets":{"from":39720,"to":40254},"p":0.9},
                {"text":"三","offsets":{"from":40254,"to":40788},"p":0.9},
                {"text":"日","offsets":{"from":40788,"to":41860},"p":0.9}
            ]}]}"#
            .as_bytes();
        let answer = parse(raw, 60_000).unwrap();
        let line = &answer.lines[0];
        let times: Vec<(u64, u64)> = line
            .signs
            .iter()
            .map(|sign| (sign.start_ms, sign.end_ms))
            .collect();
        assert_eq!(
            times,
            [(110_180, 110_714), (110_714, 111_248), (111_248, 112_320)]
        );
        assert_eq!((line.start_ms, line.end_ms), (110_180, 112_320));
    }

    #[test]
    fn invalid_json_or_missing_language_is_an_error() {
        assert_eq!(parse(b"not json", 0), Err(DomainError::InvalidInput));
        assert_eq!(
            parse(br#"{"transcription":[]}"#, 0),
            Err(DomainError::InvalidInput)
        );
    }

    #[test]
    fn empty_segments_are_skipped_and_escapes_decode() {
        let raw = br#"{
            "result": {"language": "en"},
            "transcription": [
                {"offsets": {"from": 0, "to": 100}, "text": "   ", "tokens": []},
                {
                    "offsets": {"from": 100, "to": 500},
                    "text": "\"hi\" \u0021",
                    "tokens": [
                        {"text": "\"hi\" \u0021", "offsets": {"from": 100, "to": 500}, "p": 1.0}
                    ]
                }
            ]
        }"#;
        let answer = parse(raw, 0).unwrap();
        assert_eq!(answer.language.as_str(), "en");
        assert_eq!(answer.lines.len(), 1);
        assert_eq!(answer.lines[0].text, "\"hi\" !");
        assert_eq!(answer.lines[0].signs.len(), 6);
    }
}
