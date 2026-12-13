use super::fold_facet_query;
use mypikpak_domain::library::{NfoMetadata, ScrapeDiff};

/// B12 works field by field, whereas B21 unions individual values within fields.
pub fn fill(primary: &mut NfoMetadata, fallback: &NfoMetadata) {
    merge(primary, fallback, &[], false);
}
pub fn additive(
    current: &mut NfoMetadata,
    incoming: &NfoMetadata,
    removed: &[(String, String)],
) -> ScrapeDiff {
    merge(current, incoming, removed, true)
}
fn merge(
    current: &mut NfoMetadata,
    incoming: &NfoMetadata,
    removed: &[(String, String)],
    union: bool,
) -> ScrapeDiff {
    let mut additions = NfoMetadata::default();
    let blocked = |kind: &str, value: &str| {
        removed
            .iter()
            .any(|(k, v)| k == kind && v == &fold_facet_query(value))
    };
    macro_rules! scalar {
 ($($field:ident),*)=>{$(
 if current.$field.trim().is_empty() && !incoming.$field.trim().is_empty() && !blocked(stringify!($field),&incoming.$field) {
 current.$field.clone_from(&incoming.$field);
 additions.$field.clone_from(&incoming.$field);
 }
 )*}
 }
    scalar!(
        code,
        title,
        original_title,
        release_date,
        plot,
        studio,
        label,
        series,
        landscape,
        fanart,
        javdb_id,
        website
    );
    if current.runtime_min.is_none() {
        current.runtime_min = incoming.runtime_min;
        additions.runtime_min = incoming.runtime_min;
    }
    if current.rating.is_none() {
        current.rating = incoming.rating;
        additions.rating = incoming.rating;
    }
    for (kind, old, new, diff) in [
        (
            "actor",
            &mut current.actors,
            &incoming.actors,
            &mut additions.actors,
        ),
        (
            "tag",
            &mut current.tags,
            &incoming.tags,
            &mut additions.tags,
        ),
        (
            "director",
            &mut current.directors,
            &incoming.directors,
            &mut additions.directors,
        ),
    ] {
        if !union && !old.is_empty() {
            continue;
        }
        for value in new {
            let key = fold_facet_query(value);
            if !key.is_empty()
                && !blocked(kind, value)
                && !old.iter().any(|s| fold_facet_query(s) == key)
            {
                old.push(value.clone());
                diff.push(value.clone());
            }
        }
    }
    for name in &current.actors {
        if let Some(url) = incoming.actor_thumbs.get(name) {
            current
                .actor_thumbs
                .entry(name.clone())
                .or_insert_with(|| url.clone());
        }
    }
    ScrapeDiff { additions }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn sample() -> NfoMetadata {
        NfoMetadata {
            title: "first".into(),
            tags: vec!["A".into()],
            ..Default::default()
        }
    }
    #[test]
    fn lib_b12_field_merge_primary_then_fill() {
        let mut a = sample();
        fill(
            &mut a,
            &NfoMetadata {
                tags: vec!["B".into()],
                studio: "s".into(),
                ..Default::default()
            },
        );
        assert_eq!(a.tags, ["A"]);
        assert_eq!(a.studio, "s");
    }
    #[test]
    fn lib_b21_multi_valued_union_never_removes() {
        let mut a = sample();
        let d = additive(
            &mut a,
            &NfoMetadata {
                tags: vec!["Ａ".into(), "B".into()],
                ..Default::default()
            },
            &[],
        );
        assert_eq!(a.tags, ["A", "B"]);
        assert_eq!(d.additions.tags, ["B"]);
    }
    #[test]
    fn lib_b21_scalar_fill_only_when_empty() {
        let mut a = sample();
        let d = additive(
            &mut a,
            &NfoMetadata {
                title: "new".into(),
                rating: Some(4.),
                ..Default::default()
            },
            &[],
        );
        assert_eq!(a.title, "first");
        assert!(d.additions.title.is_empty());
        assert_eq!(a.rating, Some(4.));
    }
    #[test]
    fn lib_b21_tombstoned_values_not_readded() {
        let mut a = NfoMetadata::default();
        additive(&mut a, &sample(), &[("tag".into(), "a".into())]);
        assert!(a.tags.is_empty());
    }
}
