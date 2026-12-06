use super::*;
use mypikpak_domain::drive::{EntryId, EntryKind};
fn image(id: &str, name: &str, w: Option<u32>, h: Option<u32>) -> DriveEntry {
    DriveEntry {
        width: w,
        height: h,
        id: EntryId(id.into()),
        name: name.into(),
        kind: EntryKind::File,
        category: EntryCategory::Image,
        size_bytes: None,
        content_hash: None,
        modified_at: None,
        created_at: None,
        starred: false,
    }
}
fn video(id: &str) -> DriveEntry {
    video_named(id, "film.mkv")
}
fn video_named(id: &str, name: &str) -> DriveEntry {
    DriveEntry {
        category: EntryCategory::Video,
        ..image(id, name, None, None)
    }
}
#[test]
fn col_3b_cover_score_keyword_similarity_landscape() {
    let e = image("1", "Ｆｉｌｍ-fanart.jpg", 1600.into(), 900.into());
    assert_eq!(score_cover("Film", &e), 200);
}
#[test]
fn col_3b_token_not_substring() {
    let e = image("1", "uncovered.jpg", None, None);
    assert_eq!(score_cover("other film", &e), 0);
    let e = image("2", "Film海报.jpg", None, None);
    assert_eq!(score_cover("unrelated", &e), 100);
}
#[test]
fn col_3b_negative_tokens_and_kodi_conventions() {
    for name in ["poster.jpg", "folder.jpg"] {
        assert_eq!(score_cover("", &image("1", name, None, None)), 100);
    }
    assert_eq!(score_cover("", &image("1", "fanart.jpg", None, None)), 110);
    assert_eq!(score_cover("", &image("1", "poster.jpg", None, None)), 100);
    for name in ["banner.jpg", "logo.jpg", "clearart.jpg", "disc.jpg"] {
        assert_eq!(score_cover("", &image("1", name, None, None)), -80);
    }
    assert_eq!(
        score_cover("", &image("1", "film-poster.jpg", None, None)),
        100
    );
    assert_eq!(
        score_cover("", &image("1", "film-fanart.jpg", None, None)),
        110
    );
    assert_eq!(
        score_cover(
            "movie",
            &image("1", "movie-poster-still-03.jpg", None, None)
        ),
        170
    );
    let poster = image("poster", "poster.jpg", None, None);
    let fanart = image("fanart", "fanart.jpg", None, None);
    assert_eq!(
        choose_cover("", &[poster, fanart], None)
            .entry_id
            .as_deref(),
        Some("fanart")
    );
    assert_eq!(
        score_cover("", &image("1", "movie-landscape.jpg", None, None)),
        110
    );
}
#[test]
fn col_3b_short_names_need_exact() {
    assert_eq!(score_cover("AB", &image("1", "ABCD.jpg", None, None)), 0);
    assert_eq!(score_cover("AB", &image("1", "AB.jpg", None, None)), 60);
}
#[test]
fn col_3b_fullwidth_nfkc() {
    assert_eq!(
        score_cover(
            "Film",
            &image("1", "Ｆｉｌｍ．ｐｏｓｔｅｒ.jpg", None, None)
        ),
        160
    );
}
#[test]
fn col_3b_unknown_dimensions() {
    assert_eq!(
        score_cover("other", &image("1", "poster.jpg", None, None)),
        100
    );
}
#[test]
fn col_3b_dimensions_prefer_landscape() {
    assert_eq!(
        score_cover(
            "other",
            &image("1", "unknown.jpg", 1200.into(), 1000.into())
        ),
        30
    );
    assert_eq!(
        score_cover(
            "other",
            &image("1", "unknown.jpg", 1000.into(), 1200.into())
        ),
        -20
    );
}
#[test]
fn col_3b_cover_ties_area_name_id() {
    let a = image("b", "Alpha.jpg", 100.into(), 100.into());
    let b = image("a", "Beta.jpg", 100.into(), 100.into());
    let c = image("c", "Gamma.jpg", 200.into(), 200.into());
    assert_eq!(
        choose_cover("", &[a, b, c], None).entry_id.as_deref(),
        Some("c")
    );
    let a = image("b", "Alpha.jpg", 100.into(), 100.into());
    let b = image("a", "Beta.jpg", 100.into(), 100.into());
    assert_eq!(
        choose_cover("", &[a, b], None).entry_id.as_deref(),
        Some("b")
    );
    let a = image("b", "Alpha.jpg", 100.into(), 100.into());
    let b = image("a", "Alpha.jpg", 100.into(), 100.into());
    assert_eq!(
        choose_cover("", &[a, b], None).entry_id.as_deref(),
        Some("a")
    );
}
#[test]
fn col_3b_manual_cover_wins_and_falls_back() {
    let a = image("a", "poster.jpg", None, None);
    let b = image("b", "fanart.jpg", None, None);
    assert_eq!(
        choose_cover("film", &[a.clone(), b], Some("b")).source,
        CoverSource::Manual
    );
    assert_eq!(
        choose_cover("film", &[a], Some("missing")).source,
        CoverSource::Auto
    );
}
#[test]
fn col_3b_no_image_uses_video_frame() {
    assert_eq!(
        choose_cover("film", &[video("v")], None).source,
        CoverSource::VideoFrame
    );
    let first = video_named("ten", "Episode 10.mkv");
    let second = video_named("two", "Episode 2.mkv");
    let unsupported = image("raw", "poster.raw", None, None);
    assert_eq!(
        choose_cover("film", &[first, second, unsupported], Some("raw"))
            .entry_id
            .as_deref(),
        Some("two")
    );
}
