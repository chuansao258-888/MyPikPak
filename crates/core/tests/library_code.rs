#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
use mypikpak_core::library::{
    CodeKind, D2PassVariant, WorkCode, WorkVideo, classify, extract_code, extract_work_code,
    normalize_bare_code, work_code,
};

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
        ("ABP123", Some("ABP-123")),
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
        )
        .map(|code| code.value),
        Some("ABP-123".into()),
        "LIB-B69: without sizes all video names are considered and one distinct number wins",
    );
}

fn work_video(name: &str, size: Option<i64>) -> WorkVideo {
    WorkVideo {
        name: name.to_owned(),
        size,
    }
}

#[test]
fn lib_b69_many_video_numbers_yield_no_code() {
    let videos = (0..20_i64)
        .map(|i| work_video(&format!("MPT-{:03}.mp4", 100 + i), Some(1_000_000 + i)))
        .collect::<Vec<_>>();
    assert_eq!(extract_work_code("Flat folder", &videos), None);
    assert_eq!(
        extract_work_code("MPT-102 collection", &videos).map(|code| code.value),
        Some("MPT-102".into()),
        "a number in the folder name wins"
    );
}

#[test]
fn lib_b69_advert_below_ten_percent_is_ignored() {
    let videos = [
        work_video("ABC-123.mp4", Some(2_000_000_000)),
        work_video("SALE-001.mp4", Some(5_000_000)),
    ];
    assert_eq!(
        extract_work_code("Film", &videos).map(|code| code.value),
        Some("ABC-123".into())
    );
    let boundary = [
        work_video("ABC-123.mp4", Some(1_000)),
        work_video("SALE-001.mp4", Some(100)),
    ];
    assert_eq!(extract_work_code("Film", &boundary), None);
    let missing = [
        work_video("ABC-123.mp4", None),
        work_video("SALE-001.mp4", None),
    ];
    assert_eq!(extract_work_code("Film", &missing), None);
}

#[test]
fn lib_b69_parts_of_one_title_share_a_number() {
    let videos = [
        work_video("ABC-123-A.mp4", Some(900)),
        work_video("ABC-123-B.mp4", Some(800)),
    ];
    assert_eq!(
        extract_work_code("Parts", &videos).map(|code| code.value),
        Some("ABC-123".into())
    );
}

#[test]
fn lib_b69_one_video_behaves_as_before() {
    for (folder, name, expected) in [
        ("Folder", "ABC-123.mp4", Some("ABC-123")),
        ("Folder", "ABC-123-A.mp4", None),
        ("BJ0123", "stars299.mp4", Some("BJ-0123")),
        ("Movie", "stars299.mp4", Some("STARS-299")),
        ("ABC-123", "stars299.mp4", Some("ABC-123")),
        ("Noise", "movie.mp4", None),
    ] {
        let got = extract_work_code(folder, &[work_video(name, Some(10))]).map(|code| code.value);
        assert_eq!(got.as_deref(), expected, "{folder} / {name}");
    }
}

#[test]
fn lib_b69_separated_and_different_bare_numbers_are_several() {
    let videos = [
        work_video("ABP-123.mp4", Some(10)),
        work_video("stars299.mp4", Some(9)),
    ];
    assert_eq!(work_code("BJ0123", &videos), WorkCode::Several);
    let same = [
        work_video("ABP-123.mp4", Some(10)),
        work_video("abp123.mp4", Some(9)),
    ];
    assert_eq!(
        extract_work_code("BJ0123", &same).map(|code| code.value),
        Some("ABP-123".into()),
        "the same bare number is one number, and it beats a bare folder code"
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
fn sc_b1_code_without_separator_table() {
    use CodeKind::{Censored, TokyoHot};
    let cases: &[(&str, Option<(&str, CodeKind)>)] = &[
        // SC-B1: whole token is 2-6 letters + 3-5 digits.
        ("stars299", Some(("STARS-299", Censored))),
        ("ssis00123", Some(("SSIS-123", Censored))),
        ("STARS299.mp4", Some(("STARS-299", Censored))),
        ("[site]stars299 中文", Some(("STARS-299", Censored))),
        ("stars299ch", Some(("STARS-299", Censored))),
        ("stars299C", Some(("STARS-299", Censored))),
        ("stars299uc", Some(("STARS-299", Censored))),
        ("stars299-C", Some(("STARS-299", Censored))),
        ("stars299_4K", Some(("STARS-299", Censored))),
        ("stars299-1080p.mp4", Some(("STARS-299", Censored))),
        ("ABP123", Some(("ABP-123", Censored))),
        ("ab123", Some(("AB-123", Censored))),
        ("abc12345", Some(("ABC-12345", Censored))),
        ("ABCDEF999", Some(("ABCDEF-999", Censored))),
        ("BJ0123", Some(("BJ-0123", Censored))),
        ("folder/STARS299/extra", Some(("STARS-299", Censored))),
        // Existing rules keep their result.
        ("N1500", Some(("N1500", TokyoHot))),
        ("K0001", Some(("K0001", TokyoHot))),
        ("stars_299", Some(("STARS-299", Censored))),
        ("ABP-123", Some(("ABP-123", Censored))),
        // Counter-examples: technical words, dates, pure digits, resolutions.
        ("x264", None),
        ("h265", None),
        ("hevc", None),
        ("avc123", None),
        ("mp4", None),
        ("mkv123", None),
        ("fps60", None),
        ("kbps320", None),
        ("10bit", None),
        ("cd1", None),
        ("dvd123", None),
        ("bd123", None),
        ("disc123", None),
        ("disk123", None),
        ("part1", None),
        ("ep01", None),
        ("vol2", None),
        ("no1", None),
        ("sp1", None),
        ("season1", None),
        ("uhd1080", None),
        ("hdr123", None),
        ("aac320", None),
        ("dts123", None),
        ("flac123", None),
        ("web123", None),
        ("img123", None),
        ("dsc123", None),
        ("vid123", None),
        ("mov123", None),
        ("pxl123", None),
        ("fc123", None),
        ("ppv123", None),
        ("heyzo1234", None),
        ("carib123", None),
        ("paco123", None),
        ("1080p", None),
        ("720P", None),
        ("4k", None),
        ("1920x1080", None),
        ("2024", None),
        ("20240101", None),
        ("12-31-2021", None),
        ("a123", None),
        ("abcdefg123", None),
        ("ab123456", None),
        ("123ABP", None),
        ("ab1234CD", None),
        ("stars299chinese", None),
        ("ABP-stars299", None),
        ("stars299-1", None),
        ("hd1080", None),
        ("fhd1080", None),
    ];
    assert!(cases.len() >= 25);
    assert!(
        cases
            .iter()
            .filter(|(_, expected)| expected.is_none())
            .count()
            >= cases.len() / 2
    );
    for (input, expected) in cases {
        let got = extract_code(input, &[]).map(|c| (c.value, c.kind));
        let want = expected.map(|(value, kind)| (value.to_owned(), kind));
        assert_eq!(got, want, "{input}");
    }
}

#[test]
fn sc_b2_separated_video_beats_bare_folder() {
    let got = extract_code("BJ0123", &["ABP-123.mp4".into()]).map(|c| (c.value, c.kind));
    assert_eq!(got, Some(("ABP-123".to_owned(), CodeKind::Censored)));
    let got = extract_code("ABP-123", &["stars299.mp4".into()]).map(|c| c.value);
    assert_eq!(got.as_deref(), Some("ABP-123"));
    let got = extract_code("stars299", &["ssis00123.mp4".into()]).map(|c| c.value);
    assert_eq!(got.as_deref(), Some("STARS-299"));
    let got = extract_code("Movie Collection", &["stars299.mp4".into()]).map(|c| c.value);
    assert_eq!(got.as_deref(), Some("STARS-299"));
}

#[test]
fn sc_b4_manual_code_is_canonical() {
    let cases = [
        ("ABP123", Some("ABP-123")),
        ("  stars299 ", Some("STARS-299")),
        ("ssis00123", Some("SSIS-123")),
        ("stars299ch", Some("STARS-299")),
        ("ABP-123", None),
        ("custom code", None),
        ("A123", None),
        ("x264", None),
        ("", None),
    ];
    for (input, expected) in cases {
        assert_eq!(normalize_bare_code(input).as_deref(), expected, "{input}");
    }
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
