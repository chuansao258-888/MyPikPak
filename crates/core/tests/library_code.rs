use mypikpak_core::library::extract_code;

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
        assert_eq!(
            extract_code(input, &[]),
            expected.map(str::to_owned),
            "{input}"
        );
    }
    assert_eq!(
        extract_code("影片", &["FC2-PPV-1234567.mp4".into()]),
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
