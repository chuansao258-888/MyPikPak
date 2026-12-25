#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
use mypikpak_core::clipboard::{
    FOCUS_READ_INTERVAL_MS, FocusThrottle, MAX_CLIPBOARD_CHARS, normalize_share_code,
    parse_share_link,
};

/// CLIP-1 matcher recognizes share url and passcode.
#[test]
fn clip_1_matcher_recognizes_share_url_and_passcode() {
    let hit = parse_share_link("https://mypikpak.com/s/AbCdEfGhIj0123456789").unwrap();
    assert_eq!(hit.url, "https://mypikpak.com/s/AbCdEfGhIj0123456789");
    assert_eq!(hit.passcode, None);

    // Official share text shape: `…\n密码: <code>\n…` (OFFICIAL bundle i18n key
    // share-with-passcode-to-clipboard, 4–10 alphanumerics).
    let hit = parse_share_link(
        "我跟你分享了我的 PikPak 文件，点击链接即可下载:\n\
         https://mypikpak.com/s/ZH39xK2mQp7LdVb4Tn8RwC\n\
         密码: k7f2\n复制这段内容后打开 PikPak-App，畅享极速秒播",
    )
    .unwrap();
    assert_eq!(hit.passcode.as_deref(), Some("k7f2"));

    // Labeled variants (提取码 / passcode / full-width colon) and our own
    // clipboard_payload bare-line form (url "\n" passcode).
    for (text, code) in [
        ("https://mypikpak.com/s/ID1 提取码：ABCD12", "ABCD12"),
        ("https://mypikpak.com/s/ID2 passcode: Zx9Q2w", "Zx9Q2w"),
        ("https://mypikpak.com/s/ID3\n4Kx9Qz", "4Kx9Qz"),
    ] {
        let hit = parse_share_link(text).unwrap();
        assert_eq!(hit.passcode.as_deref(), Some(code), "{text}");
    }

    // Host whitelist + query/fragment stripping + case normalization, matching
    // the official openExternal guard `^https://((www|dev|stg)\.)?mypikpak\.[a-z]+`.
    let hit = parse_share_link("HTTPS://WWW.MyPikPak.COM/s/X9kLm2Qp8Zr4Tn6Wv0Bs?parent_name=a#c")
        .unwrap();
    assert_eq!(hit.url, "https://www.mypikpak.com/s/X9kLm2Qp8Zr4Tn6Wv0Bs");
    for host in ["dev.mypikpak.com", "stg.mypikpak.com", "mypikpak.cn"] {
        assert!(
            parse_share_link(&format!("https://{host}/s/QW4Er8Ty")).is_some(),
            "{host}"
        );
    }

    // Trailing sentence punctuation is not part of the code.
    let hit = parse_share_link("看看这个 https://mypikpak.com/s/JK8Lp2Qw9Zr. 很好").unwrap();
    assert_eq!(hit.url, "https://mypikpak.com/s/JK8Lp2Qw9Zr");

    // First whitelisted share link wins even when an unrelated URL precedes it.
    let hit =
        parse_share_link("参考 https://example.invalid/page 和 https://mypikpak.com/s/LK9JH2GFDSA")
            .unwrap();
    assert_eq!(hit.url, "https://mypikpak.com/s/LK9JH2GFDSA");

    // Negative shapes: never matched, passcode is not invented from them.
    for text in [
        "http://mypikpak.com/s/INSECURE123456",
        "https://mypikpak.com.evil.tld/s/ABCDEF123456",
        "https://evil.tld/mypikpak.com/s/ABCDEF123456",
        "https://mypikpak.com@evil.tld/s/ABCDEF123456",
        "https://mypikpak.com:8080/s/ABCDEF123456",
        "https://mypikpak1.com/s/ABCDEF123456",
        "https://mypikpak.com/share/ABCDEF123456",
        "https://mypikpak.com/s/",
        "https://mypikpak.com/s/abc%20def",
        "",
        "普通文本没有链接",
    ] {
        assert_eq!(parse_share_link(text), None, "{text}");
    }

    // Oversized text is rejected before matching.
    let big = format!("{}{}{}", "x", "y".repeat(MAX_CLIPBOARD_CHARS), "/s/ABCD");
    assert_eq!(parse_share_link(&big), None);

    // Passcode bounds: 4–10 alphanumerics only (official placeholder rule).
    for (text, expected) in [
        ("https://mypikpak.com/s/ID\nabc", None),
        ("https://mypikpak.com/s/ID\n12345678901", None),
        ("https://mypikpak.com/s/ID 密码: ab-cd", None),
        ("https://mypikpak.com/s/ID\n1234", Some("1234")),
        ("https://mypikpak.com/s/ID\n1234567890", Some("1234567890")),
    ] {
        let hit = parse_share_link(text).unwrap();
        assert_eq!(
            hit.passcode.as_deref(),
            expected,
            "passcode bounds for {text:?}"
        );
    }
}

/// CLIP-1 focus throttle suppresses repeat reads (gate logic; the desktop
/// suite proves the command-level gate).
#[test]
fn clip_1_focus_throttle_suppresses_repeat_reads() {
    let mut throttle = FocusThrottle::new(FOCUS_READ_INTERVAL_MS);
    assert!(throttle.allow(10_000));
    assert!(
        !throttle.allow(11_999),
        "repeat within 2s must be suppressed"
    );
    assert!(throttle.allow(12_000));
    // Non-monotonic clocks must not widen the gate.
    assert!(!throttle.allow(11_500));
}

/// LC-25: bare code, link, link with query, text with link normalize to the
/// bare code; foreign hosts and malformed inputs return `None`.
#[test]
fn lc25_normalize_share_code_accepts_links_and_rejects_foreign_hosts() {
    for (input, expected) in [
        ("AbCdEfGhIj0123456789", Some("AbCdEfGhIj0123456789")),
        ("  DEMO-external  ", Some("DEMO-external")),
        (
            "https://mypikpak.com/s/AbCdEfGhIj0123456789",
            Some("AbCdEfGhIj0123456789"),
        ),
        (
            "HTTPS://WWW.MyPikPak.COM/s/X9kLm2Qp8Zr4Tn6Wv0Bs?parent_name=a#c",
            Some("X9kLm2Qp8Zr4Tn6Wv0Bs"),
        ),
        (
            "我跟你分享了我的 PikPak 文件，点击链接即可下载:\n\
             https://mypikpak.com/s/ZH39xK2mQp7LdVb4Tn8RwC\n\
             密码: k7f2",
            Some("ZH39xK2mQp7LdVb4Tn8RwC"),
        ),
        ("https://evil.invalid/s/ABCDEF123456", None),
        ("https://mypikpak.com.evil.tld/s/ABCDEF123456", None),
        ("http://mypikpak.com/s/ABCDEF123456", None),
        ("https://mypikpak.com/share/ABCDEF123456", None),
        ("", None),
    ] {
        assert_eq!(
            normalize_share_code(input).as_deref(),
            expected,
            "input={input:?}"
        );
    }
}
