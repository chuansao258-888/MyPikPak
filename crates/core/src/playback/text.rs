use encoding_rs::{GBK, UTF_16BE, UTF_16LE};
use mypikpak_domain::{error::DomainError, playback::SessionKey};

use super::{PlaybackService, ports::TextRead};

pub fn decode_text(bytes: &[u8], truncated: bool) -> Result<TextRead, DomainError> {
    let (text, encoding) = if let Some(rest) = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        (decode_utf8(rest)?, "UTF-8")
    } else if let Some(rest) = bytes.strip_prefix(&[0xFF, 0xFE]) {
        (decode_without_errors(UTF_16LE, rest)?, "UTF-16LE")
    } else if let Some(rest) = bytes.strip_prefix(&[0xFE, 0xFF]) {
        (decode_without_errors(UTF_16BE, rest)?, "UTF-16BE")
    } else if let Ok(text) = std::str::from_utf8(bytes) {
        (text.to_owned(), "UTF-8")
    } else {
        (decode_without_errors(GBK, bytes)?, "GB18030")
    };
    Ok(TextRead {
        text,
        truncated,
        encoding: encoding.to_owned(),
    })
}

fn decode_utf8(bytes: &[u8]) -> Result<String, DomainError> {
    std::str::from_utf8(bytes)
        .map(str::to_owned)
        .map_err(|_| DomainError::SourceUnreadable)
}

fn decode_without_errors(
    encoding: &'static encoding_rs::Encoding,
    bytes: &[u8],
) -> Result<String, DomainError> {
    let (text, _, had_errors) = encoding.decode(bytes);
    if had_errors {
        Err(DomainError::SourceUnreadable)
    } else {
        Ok(text.into_owned())
    }
}

impl PlaybackService {
    pub async fn read_text(
        &self,
        key: &SessionKey,
        expected_session_id: &str,
    ) -> Result<TextRead, DomainError> {
        let (account, epoch, record, entry_id) =
            self.fence_media_read(key, expected_session_id, None)?;
        let content = self
            .media_content
            .as_ref()
            .ok_or(DomainError::UnsupportedCapability)?;
        let cached_grant = record.cached_grant();
        let bytes = match content
            .text_with_grant(&account, &entry_id, cached_grant.as_ref())
            .await
        {
            Ok(bytes) => bytes,
            Err(error) => {
                if matches!(error, DomainError::TransferSourceExpired) {
                    record.clear_cached_grant();
                }
                return Err(error);
            }
        };
        self.verify_media_read_after(key, expected_session_id, &account, epoch, &record)?;
        decode_text(&bytes.bytes, bytes.truncated)
    }
}

#[cfg(test)]
mod tests {
    use super::decode_text;

    #[test]
    fn detects_utf8_utf8_bom_utf16le_and_gb18030() {
        let cases = [
            ("utf8", "你好".as_bytes().to_vec(), "UTF-8", "你好"),
            (
                "utf8-bom",
                [vec![0xEF, 0xBB, 0xBF], "你好".as_bytes().to_vec()].concat(),
                "UTF-8",
                "你好",
            ),
            (
                "utf16le",
                vec![0xFF, 0xFE, 0x60, 0x4F, 0x7D, 0x59],
                "UTF-16LE",
                "你好",
            ),
            ("gb18030", vec![0xC4, 0xE3, 0xBA, 0xC3], "GB18030", "你好"),
        ];
        for (label, bytes, encoding, expected) in cases {
            let read = decode_text(&bytes, false).expect(label);
            assert_eq!(read.encoding, encoding, "{label}");
            assert_eq!(read.text, expected, "{label}");
        }
    }
}
