use super::super::candidates::SubtitleCandidate;
use super::{
    SubtitleCandidateKind, choose_subtitle, selection_rank, stems_equal, strictly_earlier_step,
};

fn c(
    kind: SubtitleCandidateKind,
    key: &str,
    label: &str,
    lang: Option<&str>,
    forced: bool,
) -> SubtitleCandidate {
    SubtitleCandidate {
        kind,
        key: key.into(),
        label: label.into(),
        language: lang.map(str::to_owned),
        forced,
        ff_index: None,
    }
}

#[test]
fn vwr_b19_order_remembered_then_switch_then_exact_or_locale_embedded() {
    let list = vec![
        c(
            SubtitleCandidateKind::Cloud,
            "cloud",
            "movie.srt",
            None,
            false,
        ),
        c(
            SubtitleCandidateKind::Embedded,
            "zh",
            "Chinese",
            None,
            false,
        ),
    ];
    assert_eq!(
        choose_subtitle(&list, "movie.mkv", Some("cloud"), None)
            .unwrap()
            .candidate
            .key,
        "cloud"
    );
    assert_eq!(
        choose_subtitle(&list, "movie.mkv", None, Some("cloud"))
            .unwrap()
            .candidate
            .key,
        "cloud"
    );
    assert_eq!(
        choose_subtitle(&list, "movie.mkv", None, None)
            .unwrap()
            .candidate
            .key,
        "cloud"
    );
}

#[test]
fn vwr_b19_first_embedded_before_tagged_external() {
    let list = vec![
        c(
            SubtitleCandidateKind::Cloud,
            "s",
            "movie.chs.srt",
            None,
            false,
        ),
        c(
            SubtitleCandidateKind::Embedded,
            "e",
            "English",
            Some("en"),
            false,
        ),
    ];
    assert_eq!(
        choose_subtitle(&list, "movie.mkv", None, None)
            .unwrap()
            .candidate
            .key,
        "e"
    );
}

#[test]
fn vwr_b19_forced_last() {
    let list = vec![
        c(
            SubtitleCandidateKind::Embedded,
            "f",
            "Chinese forced",
            None,
            true,
        ),
        c(SubtitleCandidateKind::Embedded, "n", "Chinese", None, false),
    ];
    assert_eq!(
        choose_subtitle(&list, "movie.mkv", None, None)
            .unwrap()
            .candidate
            .key,
        "n"
    );
}

#[test]
fn vwr_b19_exact_vs_embedded_lang_vs_tagged_fixture() {
    let list = vec![
        c(
            SubtitleCandidateKind::Cloud,
            "tag",
            "movie.chs.srt",
            None,
            false,
        ),
        c(
            SubtitleCandidateKind::Server,
            "server",
            "movie.chs.srt",
            None,
            false,
        ),
        c(
            SubtitleCandidateKind::Embedded,
            "lang",
            "Track 4",
            Some("zho"),
            false,
        ),
        c(
            SubtitleCandidateKind::Cloud,
            "exact",
            "movie.srt",
            None,
            false,
        ),
    ];
    // Exact cloud and locale/language embedded share step 3; the first in the
    // candidate list wins, and embedded tracks are gathered first.
    assert_eq!(
        choose_subtitle(&list, "movie.mkv", None, None)
            .unwrap()
            .candidate
            .key,
        "lang"
    );
    assert_eq!(selection_rank(&list[2], "movie.mkv", None, None), 4);
    assert!(
        selection_rank(&list[1], "movie.mkv", None, None)
            < selection_rank(&list[0], "movie.mkv", None, None)
    );

    // SUB-R5: exact-stem matching is NFKC + case-insensitive, including
    // full-width compatibility characters.
    assert!(stems_equal("movie.srt", "ＭＯＶＩＥ.mkv"));
    let full_width = vec![
        c(
            SubtitleCandidateKind::Cloud,
            "tag",
            "movie.chs.srt",
            None,
            false,
        ),
        c(
            SubtitleCandidateKind::Cloud,
            "exact_full",
            "movie.srt",
            None,
            false,
        ),
    ];
    assert_eq!(
        choose_subtitle(&full_width, "ＭＯＶＩＥ.mkv", None, None)
            .unwrap()
            .candidate
            .key,
        "exact_full"
    );
}

#[test]
fn vwr_b19_same_step_never_flips() {
    assert!(
        !strictly_earlier_step(8, 10),
        "server and cloud locale tags share step 5"
    );
    assert!(
        !strictly_earlier_step(4, 5),
        "forced status only breaks the initial tie"
    );
    assert!(strictly_earlier_step(8, 12));
    let list = vec![
        c(
            SubtitleCandidateKind::Embedded,
            "first",
            "English 1",
            Some("en"),
            false,
        ),
        c(
            SubtitleCandidateKind::Embedded,
            "second",
            "English 2",
            Some("en"),
            false,
        ),
    ];
    let first = choose_subtitle(&list, "movie.mkv", None, None).unwrap();
    assert_eq!(first.candidate.key, "first");
    assert_eq!(
        selection_rank(&list[1], "movie.mkv", None, None),
        first.rank
    );
}
