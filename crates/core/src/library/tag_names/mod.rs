//! LIB-B73: tags have one language. A source spelling of a genre has one
//! Simplified Chinese name, or is not shown.
mod table;

use super::fold_facet_query;
use std::{
    collections::{HashMap, HashSet},
    sync::LazyLock,
};

static NAMES: LazyLock<HashMap<String, Option<&'static str>>> = LazyLock::new(|| {
    let named = table::NAMES.iter().flat_map(|(name, spellings)| {
        std::iter::once(name)
            .chain(*spellings)
            .map(move |spelling| (fold_facet_query(spelling), Some(*name)))
    });
    let hidden = table::HIDDEN
        .iter()
        .map(|spelling| (fold_facet_query(spelling), None));
    named.chain(hidden).collect()
});

/// The shown name of a source tag, or nothing when it only describes the offer
/// or the technique. An unknown name stays as it is.
pub fn tag_name(source: &str) -> Option<&str> {
    let key = fold_facet_query(source);
    match NAMES.get(&key) {
        Some(name) => *name,
        None => (!table::HIDDEN_PREFIXES
            .iter()
            .any(|prefix| key.starts_with(prefix)))
        .then_some(source),
    }
}

/// Renames the tags of a source; doubles after that fall together.
pub fn unify(tags: &mut Vec<String>) {
    let mut seen: HashSet<String> = table::HIDDEN_FROM_SOURCES
        .iter()
        .map(|name| fold_facet_query(name))
        .collect();
    *tags = std::mem::take(tags)
        .into_iter()
        .filter_map(|tag| tag_name(&tag).map(str::to_owned))
        .filter(|tag| seen.insert(fold_facet_query(tag)))
        .collect();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lib_b73_table_has_no_doubles_and_is_stable_on_its_results() {
        let mut seen = HashSet::new();
        for (name, spellings) in table::NAMES {
            assert_eq!(tag_name(name), Some(*name));
            for spelling in std::iter::once(name).chain(*spellings) {
                assert!(seen.insert(fold_facet_query(spelling)), "{spelling}");
                assert_eq!(tag_name(spelling), Some(*name), "{spelling}");
            }
        }
        for spelling in table::HIDDEN {
            assert!(seen.insert(fold_facet_query(spelling)), "{spelling}");
            assert_eq!(tag_name(spelling), None, "{spelling}");
        }
        for name in table::HIDDEN_FROM_SOURCES {
            assert!(!table::HIDDEN.contains(name), "{name}");
            assert_eq!(tag_name(name), Some(*name), "a stored one stays");
            let mut tags = vec![(*name).to_owned(), "巨乳".to_owned()];
            unify(&mut tags);
            assert_eq!(tags, ["巨乳"], "{name}");
        }
    }

    #[test]
    fn lib_b73_stored_names_get_one_simplified_name_or_none() {
        for (source, name) in [
            ("單體作品", "单体作品"),
            ("単体作品", "单体作品"),
            ("苗條", "苗条"),
            ("濫交", "乱交"),
            ("紀錄片", "纪录片"),
            ("素人作品", "素人"),
            ("已婚婦女", "人妻"),
            ("熟女", "熟女"),
            ("白天出軌", "白天出轨"),
            ("巨乳", "巨乳"),
            ("中出", "中出"),
            ("肛門・肛交", "肛交"),
            ("多P", "多P"),
            ("深喉", "深喉"),
            ("玩具", "玩具"),
            ("M男", "M男"),
            ("電マ", "电动按摩器"),
            ("ぶっかけ", "群射"),
            ("拘束", "拘束"),
        ] {
            assert_eq!(tag_name(source), Some(name), "{source}");
        }
        for source in ["デジモ", "ハイビジョン", "独占配信", "特典あり"] {
            assert_eq!(tag_name(source), None, "{source}");
        }
        assert_eq!(tag_name("自分の分類"), Some("自分の分類"));
        // Words that a user may have typed are never dropped from the library.
        assert_eq!(tag_name("特典版"), Some("特典版"));
        assert_eq!(tag_name("高畫質"), Some("高画质"));
        let mut tags = vec!["高畫質".to_owned(), "數位馬賽克".to_owned()];
        unify(&mut tags);
        assert!(tags.is_empty(), "a source loses them: {tags:?}");
    }

    #[test]
    fn lib_b77_d_words_of_tokyo_hot_have_a_name() {
        for (source, name) in [
            ("ブッカケ", "群射"),
            ("3P～複数プレイ", "多P"),
            ("オモチャ・異物挿入", "玩具"),
            ("フェチ", "恋物"),
            ("悪戯", "恶作剧"),
            ("言葉責め", "言语羞辱"),
            ("クスコ", "扩阴器"),
            ("スカ", "嗜粪"),
            ("Oral", "口交"),
            ("Anal", "肛交"),
            ("Fetish", "恋物"),
            ("Pranked", "恶作剧"),
            ("Masturbation", "自慰"),
            ("Dirty Talk", "淫语"),
            ("Suka", "嗜粪"),
        ] {
            assert_eq!(tag_name(source), Some(name), "{source}");
        }
    }
}
