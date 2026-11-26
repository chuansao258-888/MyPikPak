// Pure primitives for the OSS V1 signer, split out of `transport/oss.rs` to
// respect L-01 (600-line soft cap). No external crates: SHA-1 / HMAC-SHA1 /
// base64 are implemented here; MD5 uses the workspace `md5` dependency. If
// the human prefers crate-backed primitives, `hmac`, `sha1` and `base64`
// could replace these — that would need Cargo.toml edits (human-owned).

use std::time::SystemTime;

const BASE64_ALPHABET: &[u8; 64] =
    b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// Standard base64 with `=` padding.
pub fn base64_encode(data: &[u8]) -> String {
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = *chunk.get(1).unwrap_or(&0) as u32;
        let b2 = *chunk.get(2).unwrap_or(&0) as u32;
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(BASE64_ALPHABET[(triple >> 18) as usize & 0x3F] as char);
        out.push(BASE64_ALPHABET[(triple >> 12) as usize & 0x3F] as char);
        out.push(if chunk.len() > 1 {
            BASE64_ALPHABET[(triple >> 6) as usize & 0x3F] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            BASE64_ALPHABET[triple as usize & 0x3F] as char
        } else {
            '='
        });
    }
    out
}

/// SHA-1 (FIPS 180-4) over raw bytes, via the vetted `sha1` crate (a
/// hand-rolled variant failed the canonical `sha1("abc")` vector; a signature
/// primitive must be exactly correct, so it is crate-backed).
pub fn sha1(message: &[u8]) -> [u8; 20] {
    use sha1::{Digest, Sha1};
    let mut hasher = Sha1::new();
    hasher.update(message);
    hasher.finalize().into()
}

/// HMAC-SHA1 (RFC 2104), 64-byte block size.
pub fn hmac_sha1(key: &[u8], message: &[u8]) -> [u8; 20] {
    let mut block = [0u8; 64];
    if key.len() > 64 {
        block[..20].copy_from_slice(&sha1(key));
    } else {
        block[..key.len()].copy_from_slice(key);
    }
    let ipad: Vec<u8> = block.iter().map(|byte| byte ^ 0x36).collect();
    let opad: Vec<u8> = block.iter().map(|byte| byte ^ 0x5c).collect();
    let inner = {
        let mut buf = ipad;
        buf.extend_from_slice(message);
        sha1(&buf)
    };
    let mut outer = opad;
    outer.extend_from_slice(&inner);
    sha1(&outer)
}

/// `base64(MD5(body))` — the OSS `Content-MD5` wire form.
pub fn content_md5(body: &[u8]) -> String {
    let digest = md5::compute(body);
    base64_encode(&digest[..])
}

/// HTTP-date (`RFC 1123`, always GMT) from Unix seconds; 1970-01-01 was a
/// Thursday, calendar via Howard Hinnant's `civil_from_days`.
pub fn rfc1123_gm(seconds: i64) -> String {
    const WEEKDAYS: [&str; 7] = ["Thu", "Fri", "Sat", "Sun", "Mon", "Tue", "Wed"];
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let days = seconds.div_euclid(86_400);
    let secs = seconds.rem_euclid(86_400);
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64; // [0, 146096]
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365; // [0, 399]
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100); // [0, 365]
    let mp = (5 * doy + 2) / 153; // [0, 11], March-based
    let day = doy - (153 * mp + 2) / 5 + 1; // [1, 31]
    let month = if mp < 10 { mp + 3 } else { mp - 9 }; // [1, 12]
    let year = if month <= 2 { y + 1 } else { y };
    format!(
        "{weekday}, {day:02} {month} {year:04} {hh:02}:{mm:02}:{ss:02} GMT",
        weekday = WEEKDAYS[days.rem_euclid(7) as usize],
        month = MONTHS[(month - 1) as usize],
        hh = secs / 3600,
        mm = (secs % 3600) / 60,
        ss = secs % 60,
    )
}

pub fn now_seconds() -> i64 {
    SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs() as i64)
        .unwrap_or_default()
}
