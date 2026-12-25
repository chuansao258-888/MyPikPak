#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
use mypikpak_core::clipboard::{
    ClipboardLinkKind, MagnetLink, extract_magnet_from_args, parse_clipboard_download_link,
    parse_clipboard_download_links, parse_magnet_link, parse_share_link,
};
// CLD-LINK-R3 (2026-12-19): clipboard download links share the unified cap.
use mypikpak_core::cloud::precheck::CLOUD_LINK_MAX_CHARS;

const HASH: &str = "a1b2c3d4e5f60718293a4b5c6d7e8f9012345678";

#[test]
fn cld_link_1d_clipboard_detects_ed2k() {
    let hit = parse_clipboard_download_link(
        "链接：ed2k://|file|clip-demo.mp4|42|ABCDEF0123456789ABCDEF0123456789|/ 复制",
    )
    .unwrap();
    assert_eq!(hit.kind, ClipboardLinkKind::Ed2k);
    assert_eq!(hit.display_name, "clip-demo.mp4 · 42 B");
    assert_eq!(
        hit.uri,
        "ed2k://|file|clip-demo.mp4|42|ABCDEF0123456789ABCDEF0123456789|/"
    );
}

#[test]
fn cld_link_1d_clipboard_ed2k_decoded_name() {
    let hit = parse_clipboard_download_link(
        "ed2k://|file|%E7%94%B5%E5%BD%B1.mp4|1024|0123456789ABCDEF0123456789ABCDEF|/",
    )
    .unwrap();
    assert_eq!(hit.kind, ClipboardLinkKind::Ed2k);
    assert!(hit.display_name.contains("电影.mp4"));
}

#[test]
fn cld_link_1d_clipboard_detects_thunder_decoded() {
    let hit =
        parse_clipboard_download_link("thunder://QUFodHRwOi8vZXhhbXBsZS5jb20vc2FtcGxlLmJpblpa")
            .unwrap();
    assert_eq!(hit.kind, ClipboardLinkKind::Thunder);
    assert_eq!(hit.uri, "http://example.com/sample.bin");
    assert_eq!(hit.display_name, "example.com");
}

#[test]
fn cld_link_1d_clipboard_detects_ftp() {
    let hit = parse_clipboard_download_link("ftp://files.example.org/sample.bin").unwrap();
    assert_eq!(hit.kind, ClipboardLinkKind::Ftp);
    assert_eq!(hit.display_name, "files.example.org");
}

#[test]
fn cld_link_1d_clipboard_ignores_http() {
    assert_eq!(
        parse_clipboard_download_link("https://example.org/file.bin"),
        None
    );
}

/// LC-52: a web address is never detected, also when it carries another link.
#[test]
fn lc52_a_link_inside_a_web_address_is_not_detected() {
    let magnet = format!("magnet:?xt=urn:btih:{HASH}&dn=Inner");
    for inner in [
        magnet.as_str(),
        "ftp://files.example.org/sample.bin",
        "thunder://QUFodHRwOi8vZXhhbXBsZS5jb20vc2FtcGxlLmJpblpa",
    ] {
        for text in [
            format!("https://example.org/open?url={inner}"),
            format!("看这里 HTTP://example.org/{inner} 谢谢"),
        ] {
            assert_eq!(parse_clipboard_download_link(&text), None, "{text}");
            assert!(parse_clipboard_download_links(&text).is_empty(), "{text}");
            assert_eq!(parse_magnet_link(&text), None, "{text}");
            assert_eq!(extract_magnet_from_args([&text]), None, "{text}");
        }
        // The same link next to a web address still counts, once.
        for text in [
            format!("https://example.org/page {inner}"),
            format!("网址 https://example.org/page，{inner}"),
            format!("https://example.org/open?url={inner}\n{inner}"),
        ] {
            assert!(parse_clipboard_download_link(&text).is_some(), "{text}");
            assert_eq!(parse_clipboard_download_links(&text).len(), 1, "{text}");
        }
    }
    // The tracker of a magnet link is a part of the magnet link.
    let tracked = format!("{magnet}&tr=http://tracker.example.org/announce");
    assert_eq!(
        parse_clipboard_download_link(&tracked).unwrap().uri,
        tracked
    );
}

#[test]
fn cld_link_1d_magnet_and_share_detection_regression() {
    let magnet =
        parse_clipboard_download_link(&format!("magnet:?xt=urn:btih:{HASH}&dn=Before")).unwrap();
    assert_eq!(magnet.kind, ClipboardLinkKind::Magnet);
    assert_eq!(magnet.fingerprint, HASH);
    assert_eq!(magnet.display_name, "Before");
    let share =
        parse_share_link("https://mypikpak.com/s/CLIP2DEMO000000000A\n提取码：AB12").unwrap();
    assert_eq!(share.url, "https://mypikpak.com/s/CLIP2DEMO000000000A");
    assert_eq!(share.passcode.as_deref(), Some("AB12"));
}

/// CLIP-2a: a bare magnet URI is recognized with its own fingerprint.
#[test]
fn clip2a_bare_magnet_link_is_parsed() {
    let link = parse_magnet_link(&format!("magnet:?xt=urn:btih:{HASH}&dn=Demo%20Movie")).unwrap();
    assert_eq!(
        link.uri,
        format!("magnet:?xt=urn:btih:{HASH}&dn=Demo%20Movie")
    );
    assert_eq!(link.fingerprint, HASH.to_owned());
    assert_eq!(link.display_name, "Demo Movie");
}

/// CLIP-2a: a magnet embedded in surrounding Chinese or English text is
/// extracted, and the first one wins.
#[test]
fn clip2a_magnet_embedded_in_text_is_extracted() {
    let chinese = format!(
        "《.demo》资源名称：电影示例 磁力链接：magnet:?xt=urn:btih:{HASH}&dn=%E7%94%B5%E5%BD%B1%E7%A4%BA%E4%BE%8B 复制到浏览器打开"
    );
    let link = parse_magnet_link(&chinese).unwrap();
    assert_eq!(link.fingerprint, HASH);
    assert_eq!(link.display_name, "电影示例");

    let english = "Download it now! magnet:?xt=urn:btih:00112233445566778899aabbccddeeff00112233&dn=Big+Buck+Hunter works offline";
    let link = parse_magnet_link(english).unwrap();
    assert_eq!(link.display_name, "Big Buck Hunter");

    // A quoted form inside prose stops at the quote character.
    let quoted = format!("参考 \"magnet:?xt=urn:btih:{HASH}\" 即可");
    let link = parse_magnet_link(&quoted).unwrap();
    assert_eq!(link.uri, format!("magnet:?xt=urn:btih:{HASH}"));

    // Scheme casing is normalized, the rest of the URI is preserved verbatim.
    let upper = parse_magnet_link(&format!("MAGNET:?XT=urn:BTIH:{HASH}&DN=Keep")).unwrap();
    assert_eq!(upper.uri, format!("magnet:?XT=urn:BTIH:{HASH}&DN=Keep"));
    assert_eq!(upper.fingerprint, HASH.to_owned());
    assert_eq!(upper.display_name, "Keep");

    // The first magnet wins when several are present.
    let both = "magnet:?xt=urn:btih:1111111111111111111111111111111111111111 magnet:?xt=urn:btih:2222222222222222222222222222222222222222";
    let link = parse_magnet_link(both).unwrap();
    assert!(link.fingerprint.starts_with("1111"));
}

/// CLIP-2a: multi-line clipboard text (share posts, torrent page copies).
#[test]
fn clip2a_multiline_text_is_searched() {
    let text = format!(
        "资源：示例电影\n类型：HD\n链接：\nmagnet:?xt=urn:btih:{HASH}&dn=%E7%A4%BA%E4%BE%8B\n密码：abcd\n"
    );
    let link = parse_magnet_link(&text).unwrap();
    assert_eq!(
        link.uri,
        format!("magnet:?xt=urn:btih:{HASH}&dn=%E7%A4%BA%E4%BE%8B")
    );
    assert_eq!(link.display_name, "示例");
}

/// CLIP-2a: oversized input is rejected before scanning.
#[test]
fn clip2a_oversized_text_is_rejected() {
    let padded = "x".repeat(CLOUD_LINK_MAX_CHARS - 4);
    let big = format!("{padded} magnet:?xt=urn:btih:{HASH}");
    assert!(big.chars().count() > CLOUD_LINK_MAX_CHARS);
    assert_eq!(parse_magnet_link(&big), None);
    // Exactly at the cap is still scanned.
    let fits = format!(
        "{}magnet:?xt=urn:btih:{HASH}",
        "x".repeat(CLOUD_LINK_MAX_CHARS - 60)
    );
    assert_eq!(fits.chars().count(), CLOUD_LINK_MAX_CHARS);
    assert!(parse_magnet_link(&fits).is_some());
}

/// CLIP-2a: invalid schemes and control characters never produce a hit.
#[test]
fn clip2a_invalid_shapes_are_rejected() {
    for text in [
        "",
        "普通文本没有链接",
        "magnet:",
        "magnet:?",
        "magnetxt=urn:btih:a1b2",
        "http://example.invalid/magnet:xt=urn:btih:a1b2",
        "magnet:?\u{1}xt=urn:btih:a1b2c3d4",
        "magnet:?\u{0}xt=urn:btih:a1b2c3d4",
        "magnet:?xt=urn:btih:a1b2\u{7}c3d4",
        // Break characters close the token before any query key appears.
        "magnet:?\"xt=urn:btih:a1b2",
        "magnet:?<xt=urn:btih:a1b2",
        "magnet:?\u{3000}xt=urn:btih:a1b2",
    ] {
        assert_eq!(parse_magnet_link(text), None, "{text:?}");
    }
    // A query key without `=` is still a magnet payload the official client
    // accepts, so it is kept (CLIP-2a "length > 8" form).
    assert!(parse_magnet_link("magnet:?x").is_some());
}

/// CLIP-2a: `dn=` is percent-decoded, control characters stripped and the
/// label truncated to at most 80 characters.
#[test]
fn clip2a_dn_is_decoded_and_truncated() {
    let link = parse_magnet_link(&format!(
        "magnet:?xt=urn:btih:{HASH}&dn=%E2%9C%93%20%C3%A9%C3%A0%20100%25%20done"
    ))
    .unwrap();
    assert_eq!(link.display_name, "✓ éà 100% done");

    // Malformed escapes stay literal; invalid UTF-8 cannot break the label.
    let link = parse_magnet_link(&format!("magnet:?xt=urn:btih:{HASH}&dn=bad%ZZ%2")).unwrap();
    assert_eq!(link.display_name, "bad%ZZ%2");
    let link = parse_magnet_link(&format!("magnet:?xt=urn:btih:{HASH}&dn=%C0%C8")).unwrap();
    assert!(link.display_name.chars().all(|c| !c.is_control()));

    // Control characters inside the decoded value are dropped, not printed.
    let link = parse_magnet_link(&format!("magnet:?xt=urn:btih:{HASH}&dn=a%0Ab%00c%09d")).unwrap();
    assert_eq!(link.display_name, "abcd");

    // Truncation counts characters, not bytes.
    let long = "标".repeat(120);
    let encoded: String = long
        .as_bytes()
        .iter()
        .map(|byte| format!("%{byte:02X}"))
        .collect();
    let link = parse_magnet_link(&format!("magnet:?xt=urn:btih:{HASH}&dn={encoded}")).unwrap();
    assert_eq!(link.display_name.chars().count(), 80);

    // Empty or whitespace-only dn falls back to the infohash form.
    let link = parse_magnet_link(&format!("magnet:?xt=urn:btih:{HASH}&dn=%20%20")).unwrap();
    assert_eq!(link.display_name, format!("磁力链接 ({}…)", &HASH[..8]));
}

/// CLIP-2a: the fingerprint prefers the lowercase `btih` infohash and otherwise
/// normalizes the whole URI; display falls back to the hash prefix.
#[test]
fn clip2a_fingerprint_is_normalized() {
    // Base32 infohash: letters are folded to lowercase for dedupe.
    let link = parse_magnet_link("magnet:?XT=urn:btih:{INVALID}&dn=x");
    assert!(
        link.is_some(),
        "non-alphanumeric infohash still yields a link"
    );
    let link = link.unwrap();
    assert_eq!(link.fingerprint, link.uri.to_ascii_lowercase());

    let upper =
        parse_magnet_link("magnet:?xt=urn:btih:ABCDEF0123456789ABCDEF0123456789ABCDEF01").unwrap();
    assert_eq!(
        upper.fingerprint,
        "abcdef0123456789abcdef0123456789abcdef01"
    );

    // No btih: the normalized lowercase URI is the fingerprint.
    let link = parse_magnet_link("MAGNET:?xt=urn:ed2k:ABCDEFG").unwrap();
    assert_eq!(link.fingerprint, "magnet:?xt=urn:ed2k:abcdefg");
    assert_eq!(link.display_name, "磁力链接");

    // Base32 hash without `dn` uses the 8-character prefix label.
    let link = parse_magnet_link(&format!("magnet:?xt=urn:btih:{HASH}&tr=udp%3A%2F%2Fa")).unwrap();
    assert_eq!(link.display_name, format!("磁力链接 ({}…)", &HASH[..8]));

    // Identical content with a different URI casing dedupes to one key.
    let a = parse_magnet_link(&format!("magnet:?xt=urn:btih:{}&dn=One", HASH)).unwrap();
    let b = parse_magnet_link(&format!("MAGNET:?XT=urn:BTIH:{}&dn=Two", HASH)).unwrap();
    assert_eq!(a.fingerprint, b.fingerprint);

    // Debug formatting is available for the internal type only; the desktop
    // DTO deliberately carries no raw URI (CLIP-2b).
    let link: MagnetLink = a;
    assert_eq!(link.uri, format!("magnet:?xt=urn:btih:{HASH}&dn=One"));
}

/// MAG-1a: argv scanning skips flags and non-magnet arguments.
#[test]
fn mag1a_args_extraction_skips_flags() {
    let args = [
        "MyPikPak.exe".to_owned(),
        "--flag".to_owned(),
        "-x".to_owned(),
        "C:\\path\\file.txt".to_owned(),
        format!("magnet:?xt=urn:btih:{HASH}&dn=Arg"),
    ];
    let link = extract_magnet_from_args(args.iter().skip(1)).unwrap();
    assert_eq!(link.fingerprint, HASH);
    assert_eq!(link.display_name, "Arg");

    assert_eq!(
        extract_magnet_from_args(["MyPikPak.exe", "--flag", "-x"]),
        None
    );
    assert_eq!(extract_magnet_from_args(Vec::<String>::new()), None);
}

/// MAG-1a: quoted or padded arguments are trimmed before matching.
#[test]
fn mag1a_args_are_trimmed_and_quoted() {
    let link = extract_magnet_from_args([format!("  \"magnet:?xt=urn:btih:{HASH}&dn=Quoted\"  ")])
        .unwrap();
    assert_eq!(link.fingerprint, HASH);
    assert_eq!(link.display_name, "Quoted");

    let link = extract_magnet_from_args([&format!("magnet:?xt=urn:btih:{HASH}")[..]]).unwrap();
    assert_eq!(link.uri, format!("magnet:?xt=urn:btih:{HASH}"));

    // Oversized arguments are rejected like clipboard text.
    let big = format!(
        "magnet:?xt=urn:btih:{HASH}&dn={}",
        "y".repeat(CLOUD_LINK_MAX_CHARS)
    );
    assert_eq!(extract_magnet_from_args([big]), None);
}

/// MAG-1a: a magnet inside a single argument with surrounding text is found.
#[test]
fn mag1a_args_embedded_text_is_extracted() {
    let link = extract_magnet_from_args([format!("open magnet:?xt=urn:btih:{HASH} now")]).unwrap();
    assert_eq!(link.fingerprint, HASH);
}
