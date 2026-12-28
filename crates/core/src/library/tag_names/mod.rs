//! LIB-B73, LC-101: tags have one language and one name for a meaning. A source
//! brings only the names of the table; anything else is not taken.
mod table;

use super::fold_facet_query;
use mypikpak_domain::library::TagGroup;
use std::{
    collections::{HashMap, HashSet},
    sync::LazyLock,
};

static NAMES: LazyLock<HashMap<String, Option<(&'static str, TagGroup)>>> = LazyLock::new(|| {
    let named = table::NAMES.iter().flat_map(|(name, group, spellings)| {
        std::iter::once(*name)
            .chain(spellings.iter().copied())
            .map(move |spelling| (fold_facet_query(spelling), Some((*name, *group))))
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
        Some(entry) => (*entry).map(|(name, _)| name),
        None => (!table::HIDDEN_PREFIXES
            .iter()
            .any(|prefix| key.starts_with(prefix)))
        .then_some(source),
    }
}

/// The JavLibrary group of a tag that has a shown name in the table.
pub fn tag_group(name: &str) -> Option<TagGroup> {
    let key = fold_facet_query(name);
    (*NAMES.get(&key)?).map(|(_, group)| group)
}

/// Whether the table lists `source` as a shown name or one of its spellings.
pub fn is_known_tag(source: &str) -> bool {
    matches!(NAMES.get(&fold_facet_query(source)), Some(Some(_)))
}

/// Gives the tags of a source their shown names; doubles after that fall
/// together, and a name that the table lacks is left out (LC-101).
pub fn unify(tags: &mut Vec<String>) {
    let mut seen: HashSet<String> = table::HIDDEN_FROM_SOURCES
        .iter()
        .map(|name| fold_facet_query(name))
        .collect();
    *tags = std::mem::take(tags)
        .into_iter()
        .filter(|tag| is_known_tag(tag))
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
        for (name, _, spellings) in table::NAMES {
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
            ("白天出軌", "NTR"),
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

    #[test]
    fn lc101_one_meaning_has_one_name_on_every_site() {
        for (name, spellings) in [
            ("近亲相奸", ["近親相姦", "亂倫", "乱伦"]),
            ("NTR", ["寝取り・寝取られ・NTR", "白天出軌", "白天出轨"]),
            ("不伦", ["不倫", "出軌", "浮気"]),
            ("深喉", ["イラマチオ", "Irrumatio", "强制口交"]),
            ("骑乘位", ["騎乗位", "女上位", "Cowgirl"]),
            ("捆绑", ["縛り・緊縛", "緊縛", "綑綁"]),
            ("泳装", ["水着", "泳裝", "Swimsuit"]),
            ("白虎", ["パイパン", "無毛", "无毛"]),
            ("淫乱", ["淫乱・ハード系", "淫亂真實", "淫亂"]),
            ("自拍", ["ハメ撮り", "第一人稱攝影", "第一人称摄影"]),
            // Clothes are only clothes.
            ("水手服", ["セーラー服", "水手服", " 水手 服"]),
            ("制服", ["校服", "学生服", "Uniform"]),
            ("熟女", ["熟女/人妻", "成熟的女人", "MILF"]),
            ("模特", ["モデル系", "モデル", "模特兒"]),
            ("无码破解", ["無碼破解", "无码破解", " 無碼 破解"]),
        ] {
            for spelling in spellings {
                assert_eq!(tag_name(spelling), Some(name), "{spelling}");
            }
            let mut tags = spellings.map(str::to_owned).to_vec();
            unify(&mut tags);
            assert_eq!(tags, [name]);
        }
    }

    #[test]
    fn lc101_a_source_brings_only_names_of_the_table() {
        let mut tags = [
            "色白",
            "1080p",
            "60fps",
            "超VIP",
            "ロリ",
            "表にない",
            "表外的词",
            "素人",
        ]
        .map(str::to_owned)
        .to_vec();
        unify(&mut tags);
        assert_eq!(tags, ["白皙", "素人"]);
        // A stored one may be the user's own word.
        assert_eq!(tag_name("表外的词"), Some("表外的词"));
        assert_eq!(tag_name("1080p"), Some("1080p"));
        assert_eq!(tag_name("超VIP"), None);
    }

    #[test]
    fn lc92_r2_every_name_has_one_group() {
        for (name, group, spellings) in table::NAMES {
            assert_eq!(tag_group(name), Some(*group), "{name}");
            for spelling in *spellings {
                assert_eq!(tag_group(spelling), Some(*group), "{spelling}");
            }
        }
        for spelling in table::HIDDEN {
            assert_eq!(tag_group(spelling), None, "{spelling}");
        }
    }

    #[test]
    fn lc92_r2_spellings_of_javlibrary_give_the_shown_names() {
        for (ja, cn, shown, group) in [
            ("温泉", "温泉", "温泉", TagGroup::Theme),
            ("旅行", "旅行", "旅行", TagGroup::Theme),
            ("制服", "制服", "制服", TagGroup::Costume),
        ] {
            for spelling in [ja, cn] {
                assert_eq!(tag_name(spelling), Some(shown), "{spelling}");
                assert_eq!(tag_group(spelling), Some(group), "{spelling}");
            }
        }
    }

    #[test]
    fn lc92_r2_an_own_tag_has_no_group() {
        assert_eq!(tag_group("自分の分類"), None);
    }
}
