mod read;
mod write;
pub use read::parse;
pub use write::encode;

#[cfg(test)]
mod tests {
    use super::*;
    use mypikpak_domain::library::NfoMetadata;
    #[test]
    fn lib_b09_nfo_roundtrip_kodi_fields() {
        let m = NfoMetadata {
            code: "A-123".into(),
            title: "<a&b> \"'".into(),
            original_title: "作品".into(),
            release_date: "2022-01-01".into(),
            runtime_min: Some(90),
            plot: "test".into(),
            rating: Some(4.2),
            studio: "studio".into(),
            label: "label".into(),
            series: "series".into(),
            directors: vec!["d".into()],
            tags: vec!["a".into(), "b".into()],
            actors: vec!["name".into()],
            actor_thumbs: [("name".into(), "a.jpg".into())].into(),
            landscape: "fanart.jpg".into(),
            fanart: "fanart.jpg".into(),
            javdb_id: "abc".into(),
            website: "https://javdb.com/v/abc".into(),
        };
        let bytes = encode(&m);
        assert!(bytes.starts_with(&[239, 187, 191]));
        let text = std::str::from_utf8(&bytes).unwrap();
        assert!(text.contains("<year>2022</year>") && text.contains("&lt;a&amp;b&gt;"));
        assert!(parse(text).unwrap() == m);
        assert!(parse("<!DOCTYPE movie><movie>&xxe;</movie>").is_err());
        assert!(parse("<movie><title>x</movie>").is_err());
        assert_eq!(
            parse("<movie><unknown><title>x</title></unknown><title>y</title></movie>")
                .unwrap()
                .title,
            "y"
        );
    }
}
