#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
// Cryptographic primitive tests for the OSS signer use only published vectors
// and synthetic payloads.

use mypikpak_provider_pikpak::transport::oss::{base64_encode, content_md5, hmac_sha1, sha1};

// --- crypto primitives against published vectors -----------------------------

#[test]
fn sha1_and_hmac_match_published_vectors() {
    fn hex(bytes: &[u8]) -> String {
        bytes.iter().map(|byte| format!("{byte:02x}")).collect()
    }
    assert_eq!(
        hex(&sha1(b"abc")),
        "a9993e364706816aba3e25717850c26c9cd0d89d"
    );
    assert_eq!(hex(&sha1(b"")), "da39a3ee5e6b4b0d3255bfef95601890afd80709");
    // RFC 2202 case 1 for HMAC-SHA1 (key = 20 x 0x0b, data = "Hi There").
    let key = [0x0bu8; 20];
    assert_eq!(
        hex(&hmac_sha1(&key, b"Hi There")),
        "b617318655057264e28bc0b6fb378c8ef146be00"
    );
    // RFC 2202 case 2 (key = "Jefe", data = "what do ya want for nothing?").
    assert_eq!(
        hex(&hmac_sha1(b"Jefe", b"what do ya want for nothing?")),
        "effcdf6ae5eb2fa2d27416d5f184df9c259a7c79"
    );
}
#[test]
fn base64_matches_rfc4648_vectors() {
    assert_eq!(base64_encode(b""), "");
    assert_eq!(base64_encode(b"f"), "Zg==");
    assert_eq!(base64_encode(b"fo"), "Zm8=");
    assert_eq!(base64_encode(b"foo"), "Zm9v");
    assert_eq!(base64_encode(b"foob"), "Zm9vYg==");
    assert_eq!(base64_encode(b"fooba"), "Zm9vYmE=");
    assert_eq!(base64_encode(b"foobar"), "Zm9vYmFy");
}

#[test]
fn content_md5_uses_the_base64_wire_form() {
    // Pre-computed: base64(MD5("synthetic-body-bytes")).
    assert_eq!(
        content_md5(b"synthetic-body-bytes"),
        "RhudetZ+3RK/p6JTalnFIQ=="
    );
}
