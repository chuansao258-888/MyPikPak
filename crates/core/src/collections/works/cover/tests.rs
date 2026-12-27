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

fn standing(folder: &str, files: &[DriveEntry], manual: Option<&str>) -> Option<String> {
    let files = files.iter().map(Picture::from).collect::<Vec<_>>();
    standing_cover(folder, &files, manual).map(|cover| cover.id.to_owned())
}
#[test]
fn lc80_a_named_the_chosen_or_the_only_picture_is_the_cover() {
    let still = |id: &str| image(id, &format!("{id}.jpg"), 1600.into(), 900.into());
    for name in ["ABC-123.jpg", "poster.PNG", "fanart.jpg", "封面.webp"] {
        let files = [still("s1"), image("named", name, None, None), still("s2")];
        let found = standing("ABC-123", &files, None);
        assert_eq!(found.as_deref(), Some("named"), "{name}");
    }
    let stills = [still("s1"), still("s2")];
    let chosen = standing("ABC-123", &stills, Some("s2"));
    assert_eq!(chosen.as_deref(), Some("s2"));
    // Neither a file of another kind nor a temporary upload is a second picture.
    let files = [
        still("s1"),
        video("v"),
        image("gif", "ABC-123.gif", None, None),
        image("temp", ".fanart.jpg.mpk-0123456789ab.tmp", None, None),
    ];
    assert_eq!(standing("ABC-123", &files, None).as_deref(), Some("s1"));
    assert_eq!(standing("ABC-123", &files[1..], None), None);
}
#[test]
fn lc80_several_stills_without_a_name_are_no_cover() {
    let files = [
        image("s1", "s1.jpg", 1600.into(), 900.into()),
        image("s2", "s2.jpg", 900.into(), 1600.into()),
        image("logo", "logo.png", None, None),
    ];
    assert_eq!(standing("ABC-123", &files, None), None);
    assert_eq!(standing("ABC-123", &files, Some("gone")), None);
    // A row of numbered stills has the name of the folder or the word too.
    for names in [
        ["ABC-123-1.jpg", "ABC-123-2.jpg"],
        ["still-01.jpg", "still-02.jpg"],
        ["剧照（1）.jpg", "剧照（2）.jpg"],
    ] {
        let files = [
            image("s1", names[0], None, None),
            image("s2", names[1], None, None),
        ];
        assert_eq!(standing("ABC-123", &files, None), None, "{names:?}");
        assert_eq!(
            standing("ABC-123", &files, Some("s2")).as_deref(),
            Some("s2")
        );
    }
    let files = [
        image("own", "ABC-123.jpg", 900.into(), 600.into()),
        image("next", "ABC-124.jpg", None, None),
    ];
    assert_eq!(standing("ABC-123", &files, None).as_deref(), Some("own"));
    let files = [
        image("small", "poster.jpg", None, None),
        image("big", "POSTER.JPG", None, None),
    ];
    assert_eq!(standing("ABC-123", &files, None).as_deref(), Some("big"));
    let files = [
        image("fanart", "ABC-123-fanart.jpg", None, None),
        image("thumb", "ABC-123-thumb.jpg", None, None),
    ];
    assert_eq!(standing("ABC-123", &files, None).as_deref(), Some("fanart"));
}
#[test]
fn lc80_the_cover_is_the_picture_that_the_wall_shows() {
    // The size decides between two names, for the wall and for the write.
    let files = [
        image("poster", "poster.jpg", 600.into(), 900.into()),
        image("named", "ABC-123.jpg", 900.into(), 600.into()),
        image("s1", "s1.jpg", 1600.into(), 900.into()),
    ];
    for (manual, id) in [(None, "named"), (Some("s1"), "s1"), (Some("gone"), "named")] {
        let wall = choose_cover("ABC-123", &files, manual).entry_id;
        assert_eq!(wall.as_deref(), Some(id), "{manual:?}");
        assert_eq!(standing("ABC-123", &files, manual), wall, "{manual:?}");
    }
}
