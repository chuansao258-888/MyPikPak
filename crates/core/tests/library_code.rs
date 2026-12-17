#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
use mypikpak_core::library::{CodeKind, D2PassVariant, classify, extract_code};

/// LIB-B03 still pins the normalized value; R6 added the factory kind, so the
/// table unwraps `ExtractedCode.value` and the kind table below covers kind.
fn value(input: &str) -> Option<String> {
    extract_code(input, &[]).map(|extracted| extracted.value)
}

#[test]
fn lib_b03_code_extract_table() {
    let cases = [
        ("ABP-123", Some("ABP-123")),
        ("abp-123", Some("ABP-123")),
        ("作品 ABP-123 中文字幕", Some("ABP-123")),
        ("SSIS_456", Some("SSIS-456")),
        ("FC2-PPV-1234567", Some("FC2-PPV-1234567")),
        ("HEYZO-010120-001", Some("HEYZO-010120-001")),
        ("010120-001", Some("010120-001")),
        ("ABP-123-C", Some("ABP-123")),
        ("ABP-123-UC", Some("ABP-123")),
        ("ABP-123-CH", Some("ABP-123")),
        ("ABP-123-CD1", Some("ABP-123")),
        ("ABP-123-PART1", Some("ABP-123")),
        ("ABP-123 1080p", Some("ABP-123")),
        ("ABP-123 x265", Some("ABP-123")),
        ("ABP-123 HEVC", Some("ABP-123")),
        ("ABP-123 H264", Some("ABP-123")),
        ("ABP-123 javbus", Some("ABP-123")),
        ("ABP-123 www.javlibrary.com", Some("ABP-123")),
        ("ABP-123-C.mp4", Some("ABP-123")),
        ("FC2 PPV 1234567", None),
        ("1920x1080 H264 HEVC X264 X265", None),
        ("720P", None),
        ("1080P", None),
        ("4K", None),
        ("8K", None),
        ("H264", None),
        ("H265", None),
        ("HEVC", None),
        ("X264", None),
        ("X265", None),
        ("www.example.com", None),
        ("javbus", None),
        ("中文字幕", None),
        ("CD1", None),
        ("part1", None),
        ("-C", None),
        ("-UC", None),
        ("ABP123", None),
        ("123ABP", None),
        ("ABP-12", None),
        ("A-123", None),
        ("FC2-PPV", None),
        ("HEYZO-001", Some("HEYZO-001")),
        ("IPX-999", Some("IPX-999")),
        ("SSNI-111", Some("SSNI-111")),
        ("JUL-222", Some("JUL-222")),
        ("MIDE-333", Some("MIDE-333")),
        ("DASD-444", Some("DASD-444")),
        ("MXGS-555", Some("MXGS-555")),
        ("FSDSS-666", Some("FSDSS-666")),
        ("START-777", Some("START-777")),
        ("PRED-888", Some("PRED-888")),
        ("MIDV-999", Some("MIDV-999")),
        ("一本道ABP-123作品", Some("ABP-123")),
    ];
    assert!(cases.len() >= 40);
    for (input, expected) in cases {
        assert_eq!(value(input), expected.map(str::to_owned), "{input}");
    }
    assert_eq!(
        extract_code("影片", &["FC2-PPV-1234567.mp4".into()]).map(|c| c.value),
        Some("FC2-PPV-1234567".into())
    );
    assert_eq!(
        extract_code(
            "Folder",
            &["no-code-largest.mkv".into(), "ABP-123.mp4".into()]
        ),
        None,
        "the store orders video names by descending file size so only the largest filename is consulted first",
    );
}

#[test]
fn scrx_code_kind_table() {
    let cases = [
        // Censored: LIB-B03 normalization, `_` becomes `-`.
        ("ABP-123", Some(("ABP-123", CodeKind::Censored))),
        ("SSIS_456", Some(("SSIS-456", CodeKind::Censored))),
        (
            "作品 IPX-999 中文字幕",
            Some(("IPX-999", CodeKind::Censored)),
        ),
        ("MIDE-333-C", Some(("MIDE-333", CodeKind::Censored))),
        // HEYZO keeps its factory prefix.
        ("HEYZO-1234", Some(("HEYZO-1234", CodeKind::Heyzo))),
        ("heyzo-0101", Some(("HEYZO-0101", CodeKind::Heyzo))),
        // FC2 keeps the PPV marker, discards separators.
        ("FC2-PPV-1234567", Some(("FC2-PPV-1234567", CodeKind::Fc2))),
        ("FC2PPV-1234567", Some(("FC2-PPV-1234567", CodeKind::Fc2))),
        // Tokyo-Hot ids.
        ("n1500", Some(("N1500", CodeKind::TokyoHot))),
        ("k0001", Some(("K0001", CodeKind::TokyoHot))),
        ("red-123", Some(("RED-123", CodeKind::TokyoHot))),
        // 1pondo / Pacopacomama / 10musume keep `_`.
        (
            "010121_001",
            Some(("010121_001", CodeKind::D2Pass(D2PassVariant::Ambiguous))),
        ),
        (
            "1pon-010121_001",
            Some(("010121_001", CodeKind::D2Pass(D2PassVariant::OnePondo))),
        ),
        (
            "1pondo_010121_001",
            Some(("010121_001", CodeKind::D2Pass(D2PassVariant::OnePondo))),
        ),
        (
            "paco-010121_001",
            Some(("010121_001", CodeKind::D2Pass(D2PassVariant::Pacopacomama))),
        ),
        (
            "pacopacomama 010121_001",
            Some(("010121_001", CodeKind::D2Pass(D2PassVariant::Pacopacomama))),
        ),
        (
            "10mu-010121_01",
            Some(("010121_01", CodeKind::D2Pass(D2PassVariant::TenMusume))),
        ),
        (
            "010121_01",
            Some(("010121_01", CodeKind::D2Pass(D2PassVariant::TenMusume))),
        ),
        // Caribbean keeps `-`.
        ("010121-001", Some(("010121-001", CodeKind::Carib))),
        ("carib-010121-001", Some(("010121-001", CodeKind::Carib))),
        ("caribpr 123120-999", Some(("123120-999", CodeKind::Carib))),
        // CR-1: a carib prefix word wins even when the folder used `_`.
        ("carib-010121_001", Some(("010121_001", CodeKind::Carib))),
        // CRX-12: host.tld@ site-prefixed folder names still resolve the factory.
        (
            "1pondo.tv@010121_001",
            Some(("010121_001", CodeKind::D2Pass(D2PassVariant::OnePondo))),
        ),
        (
            "caribbeancom.com@010121_001",
            Some(("010121_001", CodeKind::Carib)),
        ),
        // CRX-11: impossible month/day dates are not D2Pass/Carib codes.
        ("023121_001", None),
        ("043121_001", None),
        ("043121-001", None),
        // False positives never become codes.
        ("1080p", None),
        ("720P", None),
        ("x264", None),
        ("x265", None),
        ("h265", None),
        ("hevc", None),
        ("4k", None),
        ("8k", None),
        ("1920x1080", None),
        ("2021", None),
        ("2024", None),
        ("2021年作品", None),
        ("12月31日", None),
        ("12-31", None),
        ("0101", None),
        ("1231", None),
        ("N1", None),
        ("n123456", None),
        ("N1234-567", Some(("N1234-567", CodeKind::Censored))),
        ("FC2-PPV", None),
        ("FC2 PPV 1234567", None),
        ("RED-12", None),
        ("HEYZO", None),
        ("20240101", None),
        ("12-31-2021", None),
        ("www.example.com", None),
        // CR-4: release-group / codec / resolution tags.
        ("-RARBG", None),
        ("x265-GROUP", None),
        ("WEB-DL", None),
        ("10bit", None),
        ("HEVC-xxx", None),
        ("2160p", None),
    ];
    assert!(cases.len() >= 40);
    for (input, expected) in cases {
        let got = extract_code(input, &[]).map(|c| (c.value, c.kind));
        let want = expected.map(|(value, kind)| (value.to_owned(), kind));
        assert_eq!(got, want, "{input}");
    }
    // classify is the same pure table for stored values.
    assert_eq!(
        classify("010121_001"),
        CodeKind::D2Pass(D2PassVariant::Ambiguous)
    );
    assert_eq!(
        classify("010121_01"),
        CodeKind::D2Pass(D2PassVariant::TenMusume)
    );
    assert_eq!(classify("010121-001"), CodeKind::Carib);
    assert_eq!(classify("HEYZO-1234"), CodeKind::Heyzo);
    assert_eq!(classify("FC2-PPV-1234567"), CodeKind::Fc2);
    assert_eq!(classify("N1500"), CodeKind::TokyoHot);
    assert_eq!(classify("ABP-123"), CodeKind::Censored);
    assert_eq!(classify("junk"), CodeKind::Unknown);
}

#[test]
fn scrx_code_kind_roundtrip() {
    let kinds = [
        CodeKind::Censored,
        CodeKind::Heyzo,
        CodeKind::Fc2,
        CodeKind::TokyoHot,
        CodeKind::D2Pass(D2PassVariant::OnePondo),
        CodeKind::D2Pass(D2PassVariant::TenMusume),
        CodeKind::D2Pass(D2PassVariant::Pacopacomama),
        CodeKind::D2Pass(D2PassVariant::Ambiguous),
        CodeKind::Carib,
        CodeKind::Unknown,
    ];
    for kind in kinds {
        assert_eq!(CodeKind::decode(kind.as_str()), Some(kind), "{kind:?}");
    }
    assert_eq!(CodeKind::decode("bogus"), None);
    assert_eq!(CodeKind::decode(""), None);
}
