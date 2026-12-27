#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
use mypikpak_core::library::extract_code;
use mypikpak_core::library::organize::{
    NameFit, NameNumbers, NameShape, better_match, classify_file_name, classify_folder_name,
    compare_pair_names, decide_group, family_number, own_folder_name, pair_ticked, same_work_parts,
    scan_numbers, title_text,
};
use mypikpak_domain::library::{
    FamilyNumber, OrganizeDecision, OrganizeEntry, OrganizeEntryKind, OrganizeReason,
};

fn entry(id: &str, name: &str, kind: OrganizeEntryKind, size: Option<u64>) -> OrganizeEntry {
    OrganizeEntry {
        entry_id: id.into(),
        parent_id: "container".into(),
        name: name.into(),
        kind,
        size_bytes: size,
    }
}

fn key(family: &str, number: &str) -> FamilyNumber {
    FamilyNumber {
        family: family.into(),
        number: number.into(),
    }
}

#[test]
fn lib_b35_five_name_shapes_ranges_two_numbers_and_no_number() {
    // The five shapes of section 2: set folder, loose video, loose picture,
    // loose subtitle and a plain container.
    assert_eq!(
        classify_folder_name("n0076.星降る夜の手紙.朝霧みなと", false),
        NameShape::Unit(key("tokyo_hot:N", "76"))
    );
    assert_eq!(
        classify_file_name("(Tokyo-Hot)(n0501)星降る夜の手紙 朝霧みなと.wmv", "video"),
        NameShape::Loose {
            key: key("tokyo_hot:N", "501"),
            kind: OrganizeEntryKind::Video,
        }
    );
    assert_eq!(
        classify_file_name("n0501.jpg", "image"),
        NameShape::Loose {
            key: key("tokyo_hot:N", "501"),
            kind: OrganizeEntryKind::Picture,
        }
    );
    assert_eq!(
        classify_file_name("n0501.srt", "other"),
        NameShape::Loose {
            key: key("tokyo_hot:N", "501"),
            kind: OrganizeEntryKind::Subtitle,
        }
    );
    assert_eq!(
        classify_folder_name("星降る夜の手紙 合集", false),
        NameShape::Container
    );

    // A range is a container even though it spells two ends.
    assert_eq!(scan_numbers("n0001-n0010"), NameNumbers::Range);
    assert_eq!(
        classify_folder_name("n0001-n0010", false),
        NameShape::Container
    );
    assert_eq!(scan_numbers("n0001～n0010"), NameNumbers::Range);

    // Two numbers or no number make a container; a root is always a container.
    assert_eq!(
        classify_folder_name("n0001 n0002", false),
        NameShape::Container
    );
    assert!(matches!(
        scan_numbers("n0001 ABP-123"),
        NameNumbers::Several(keys) if keys.len() == 2 && keys[0] != keys[1]
    ));
    assert_eq!(
        classify_folder_name("未整理の作品", false),
        NameShape::Container
    );
    assert_eq!(scan_numbers("未整理の作品"), NameNumbers::None);
    assert_eq!(classify_folder_name("n0076", true), NameShape::Container);
}

#[test]
fn lib_b35_distinct_numbers_are_deduplicated_by_family_and_number() {
    assert_eq!(
        scan_numbers("n0076.星降る夜の手紙.朝霧みなと n0076.jpg"),
        NameNumbers::One(key("tokyo_hot:N", "76"))
    );
    let different = scan_numbers("ABP-123 n0002");
    match different {
        NameNumbers::Several(keys) => {
            assert_eq!(keys.len(), 2);
            assert!(keys.contains(&key("censored:ABP", "123")));
            assert!(keys.contains(&key("tokyo_hot:N", "2")));
        }
        other => panic!("expected two families, got {other:?}"),
    }
}

#[test]
fn lib_b36_one_unit_and_a_loose_video_is_a_pair() {
    let units = vec![entry(
        "u",
        "n0501.星降る夜の手紙.朝霧みなと",
        OrganizeEntryKind::Unit,
        None,
    )];
    let loose = vec![entry(
        "v",
        "(Tokyo-Hot)(n0501)星降る夜の手紙 朝霧みなと.wmv",
        OrganizeEntryKind::Video,
        Some(100),
    )];
    let decision = decide_group(&units, &loose, true);
    assert_eq!(decision.decision, OrganizeDecision::Pair);
    assert_eq!(decision.reason, None);
}

#[test]
fn lib_b36_no_unit_with_videos_is_an_own_folder_named_by_the_largest() {
    let loose = vec![
        entry("v1", "n0501-cd1.wmv", OrganizeEntryKind::Video, Some(10)),
        entry("v2", "n0501-cd2.wmv", OrganizeEntryKind::Video, Some(20)),
    ];
    let decision = decide_group(&[], &loose, true);
    assert_eq!(decision.decision, OrganizeDecision::OwnFolder);
    assert_eq!(
        own_folder_name("(Tokyo-Hot)(n0501)星降る夜の手紙 朝霧みなと.wmv"),
        "(Tokyo-Hot)(n0501)星降る夜の手紙 朝霧みなと"
    );
    assert_eq!(own_folder_name("n0501-cd2.wmv"), "n0501");
    assert!(same_work_parts(&[
        "n0501-cd1.wmv".into(),
        "n0501-cd2.wmv".into()
    ]));
    let crossing = vec![
        entry("v1", "n0501.mp4", OrganizeEntryKind::Video, Some(10)),
        entry("v2", "n0502.mp4", OrganizeEntryKind::Video, Some(20)),
    ];
    assert_eq!(
        decide_group(&[], &crossing, true).reason,
        Some(OrganizeReason::SeveralVideosNotParts)
    );
}

#[test]
fn lib_b36_one_unit_alone_moves_only_with_all_together() {
    let units = vec![entry(
        "u",
        "n0501.星降る夜の手紙.朝霧みなと",
        OrganizeEntryKind::Unit,
        None,
    )];
    assert_eq!(
        decide_group(&units, &[], true).decision,
        OrganizeDecision::MoveOnly
    );
    assert_eq!(
        decide_group(&units, &[], false).reason,
        Some(OrganizeReason::NotAllTogether)
    );
}

#[test]
fn lib_b36_left_out_rows_have_their_reason() {
    let unit_a = entry("a", "n0501.a", OrganizeEntryKind::Unit, None);
    let unit_b = entry("b", "n0502.b", OrganizeEntryKind::Unit, None);
    assert_eq!(
        decide_group(&[unit_a, unit_b], &[], true).reason,
        Some(OrganizeReason::SeveralUnits)
    );
    let pictures = vec![entry("p", "n0501.jpg", OrganizeEntryKind::Picture, Some(1))];
    assert_eq!(
        decide_group(&[], &pictures, true).reason,
        Some(OrganizeReason::LooseWithoutVideo)
    );
    let unit = entry("u", "n0501.u", OrganizeEntryKind::Unit, None);
    assert_eq!(
        decide_group(std::slice::from_ref(&unit), &pictures, true).reason,
        Some(OrganizeReason::LooseWithoutVideo)
    );
    let mixed = vec![
        entry("v1", "n0501.mp4", OrganizeEntryKind::Video, Some(10)),
        entry("v2", "n0502.mp4", OrganizeEntryKind::Video, Some(20)),
    ];
    assert_eq!(
        decide_group(&[unit], &mixed, true).reason,
        Some(OrganizeReason::SeveralVideosNotParts)
    );
}

fn next_value(state: &mut u64) -> u64 {
    *state = state
        .wrapping_mul(6_364_136_223_846_793_005)
        .wrapping_add(1_442_695_040_888_963_407);
    *state >> 33
}

/// LIB-B36 property: generated groups always fall into exactly one row of the
/// decision table, with the reason that table names.
#[test]
fn lib_b36_every_group_has_one_row() {
    let mut state = 0x51a7_0f4d_2233_4455_u64;
    for _ in 0..4_000 {
        let unit_count = (next_value(&mut state) % 4) as usize;
        let video_count = (next_value(&mut state) % 4) as usize;
        let other_count = (next_value(&mut state) % 3) as usize;
        let all_together = next_value(&mut state).is_multiple_of(2);
        let mut units = Vec::new();
        for index in 0..unit_count {
            units.push(entry(
                &format!("u{index}"),
                &format!("n00{}0.u", index + 1),
                OrganizeEntryKind::Unit,
                None,
            ));
        }
        let mut loose = Vec::new();
        for index in 0..video_count {
            let name = match next_value(&mut state) % 3 {
                0 => format!("n0501-cd{}.mp4", index + 1),
                1 => format!("n0501-part{}.mp4", index + 1),
                _ => format!("n0{}{}.mp4", 501 + index, index),
            };
            loose.push(entry(
                &format!("v{index}"),
                &name,
                OrganizeEntryKind::Video,
                Some(u64::try_from(index + 1).unwrap_or(1)),
            ));
        }
        for index in 0..other_count {
            let kind = if index % 2 == 0 {
                OrganizeEntryKind::Picture
            } else {
                OrganizeEntryKind::Subtitle
            };
            let name = if kind == OrganizeEntryKind::Picture {
                format!("n0501-{index}.jpg")
            } else {
                format!("n0501-{index}.srt")
            };
            loose.push(entry(&format!("o{index}"), &name, kind, Some(1)));
        }
        let decision = decide_group(&units, &loose, all_together);
        let videos = loose
            .iter()
            .filter(|entry| entry.kind == OrganizeEntryKind::Video)
            .count();
        let parts = same_work_parts(
            &loose
                .iter()
                .filter(|entry| entry.kind == OrganizeEntryKind::Video)
                .map(|entry| entry.name.clone())
                .collect::<Vec<_>>(),
        );
        let eligible_video = videos == 1 || (videos > 1 && parts);
        let moves_only = units.len() == 1 && loose.is_empty() && all_together;
        let rows = [
            (OrganizeDecision::Pair, units.len() == 1 && eligible_video),
            (
                OrganizeDecision::OwnFolder,
                units.is_empty() && eligible_video,
            ),
            (OrganizeDecision::MoveOnly, moves_only),
            (
                OrganizeDecision::LeftOut,
                units.len() >= 2 || (videos > 1 && !parts) || (videos == 0 && !moves_only),
            ),
        ];
        assert_eq!(
            rows.iter()
                .filter(|(_, applies)| *applies)
                .map(|(row, _)| *row)
                .collect::<Vec<_>>(),
            vec![decision.decision]
        );
        match decision.decision {
            OrganizeDecision::Pair => {
                assert_eq!(units.len(), 1);
                assert!(videos >= 1);
                assert!(videos == 1 || parts);
                assert_eq!(decision.reason, None);
            }
            OrganizeDecision::OwnFolder => {
                assert!(units.is_empty());
                assert!(videos >= 1);
                assert!(videos == 1 || parts);
                assert_eq!(decision.reason, None);
            }
            OrganizeDecision::MoveOnly => {
                assert_eq!(units.len(), 1);
                assert_eq!(loose.len(), 0);
                assert!(all_together);
                assert_eq!(decision.reason, None);
            }
            OrganizeDecision::LeftOut => {
                let reason = decision.reason.expect("every left-out row says why");
                let expected = if units.len() >= 2 {
                    OrganizeReason::SeveralUnits
                } else if videos > 1 && !parts {
                    OrganizeReason::SeveralVideosNotParts
                } else if units.len() == 1 && loose.is_empty() && !all_together {
                    OrganizeReason::NotAllTogether
                } else {
                    OrganizeReason::LooseWithoutVideo
                };
                assert_eq!(reason, expected);
            }
        }
        // The same group always gets the same row.
        assert_eq!(decide_group(&units, &loose, all_together), decision);
    }
}

#[test]
fn lib_b42_a_pair_whose_names_do_not_fit_is_not_ticked_and_offers_a_better_number() {
    let unit_same = "n0501.星降る夜の手紙.朝霧みなと";
    let video_same = "(Tokyo-Hot)(n0501)星降る夜の手紙 朝霧みなと.wmv";
    assert_eq!(compare_pair_names(unit_same, video_same), NameFit::Fit);
    assert!(pair_ticked(NameFit::Fit));
    assert_eq!(title_text(unit_same, false), title_text(video_same, true));

    let unit_other = "n0600.全く別の題名.別人";
    let video_other = "(Tokyo-Hot)(n0600)星降る夜の手紙 朝霧みなと.wmv";
    assert_eq!(
        compare_pair_names(unit_other, video_other),
        NameFit::Mismatch
    );
    assert!(!pair_ticked(NameFit::Mismatch));

    let candidates = vec![
        (key("tokyo_hot:N", "501"), unit_same.to_owned(), false),
        (
            key("tokyo_hot:N", "700"),
            "n0700.別の作品.別の人".to_owned(),
            false,
        ),
    ];
    assert_eq!(
        better_match(unit_other, video_other, &candidates),
        Some(key("tokyo_hot:N", "501"))
    );
}

#[test]
fn lib_b43_a_pair_where_one_side_has_no_title_is_ticked_without_a_mark() {
    assert_eq!(
        compare_pair_names("n0503", "(Tokyo-Hot)(n0503)星降る夜の手紙 朝霧みなと.wmv"),
        NameFit::OneSideHasNoTitle
    );
    assert!(pair_ticked(NameFit::OneSideHasNoTitle));
    assert_eq!(
        compare_pair_names("n0504.星降る夜の手紙.朝霧みなと", "n0504.wmv"),
        NameFit::OneSideHasNoTitle
    );
    assert!(pair_ticked(compare_pair_names(
        "n0504.星降る夜の手紙.朝霧みなと",
        "n0504.wmv"
    )));
}

/// ORG-1: a digits-only right end is a range end only after a Tokyo-Hot code
/// with at least three digits; HEYZO-1234-567 stays one code.
#[test]
fn lib_b35_range_ends_follow_the_ruling() {
    assert_eq!(scan_numbers("n0001-0010"), NameNumbers::Range);
    assert_eq!(
        classify_folder_name("n0001-0010", false),
        NameShape::Container
    );
    assert_eq!(scan_numbers("n0501-0510"), NameNumbers::Range);
    assert!(!matches!(scan_numbers("n0501-2"), NameNumbers::Range));
    assert!(!matches!(
        scan_numbers("HEYZO-1234-567"),
        NameNumbers::Range
    ));
    assert!(!matches!(scan_numbers("n0501-1080p"), NameNumbers::Range));
}

/// ORG-8: range markers need a code or at least three digits on both ends.
#[test]
fn lib_b35_range_markers_need_number_shaped_ends() {
    assert!(!matches!(
        scan_numbers("n0501 Ready To Race 2"),
        NameNumbers::Range
    ));
    assert_eq!(scan_numbers("n0501 ~ n0510"), NameNumbers::Range);
    assert!(!matches!(scan_numbers("n0501~2"), NameNumbers::Range));
    assert_eq!(scan_numbers("0501 TO 0510"), NameNumbers::Range);
}

/// ORG-3: a site prefix does not add a second number; the bare fallback only
/// applies when no real rule found a number in the whole name.
#[test]
fn lib_b35_site_prefix_is_not_a_second_number() {
    assert_eq!(
        scan_numbers("hjd2048.com_n0076.title"),
        NameNumbers::One(key("tokyo_hot:N", "76"))
    );
    assert_eq!(
        scan_numbers("hjd2048.com_n0076"),
        NameNumbers::One(key("tokyo_hot:N", "76"))
    );
    assert_eq!(
        scan_numbers("stars299"),
        NameNumbers::One(key("censored:STARS", "299"))
    );
}

/// ORG-9: candidate names keep the video flag so a unit title with a short
/// dotted suffix is not stripped as an extension.
#[test]
fn lib_b42_better_match_keeps_unit_suffixes() {
    let unit = "n0501.Rina";
    let video = "(Tokyo-Hot)(n0600)rina.wmv";
    let as_unit = vec![(key("tokyo_hot:N", "501"), unit.to_owned(), false)];
    assert_eq!(
        better_match("n0600.other", video, &as_unit),
        Some(key("tokyo_hot:N", "501"))
    );
    let as_video = vec![(key("tokyo_hot:N", "501"), unit.to_owned(), true)];
    assert_eq!(better_match("n0600.other", video, &as_video), None);
}

#[test]
fn sbr_r15_the_sister_sites_are_never_one_work() {
    let work = |name: &str| family_number(&extract_code(name, &[]).unwrap());
    assert_eq!(work("h4610-ori1234.mp4"), work("H4610 ORI1234 photos"));
    assert_ne!(work("C0930-KI220101"), work("H0930-KI220101"));
    assert_ne!(work("H4610-ORI1234"), work("H4610-KI1234"));
}
