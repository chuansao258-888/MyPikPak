use super::fold_facet_query;
use mypikpak_domain::library::{NfoMetadata, ScrapeDiff};

/// B12 works field by field, whereas B21 unions individual values within fields.
pub fn fill(primary: &mut NfoMetadata, fallback: &NfoMetadata, has_cover: bool) {
    merge(primary, fallback, &[], false, !has_cover);
}
/// LIB-B21 holds for tags and directors; performers come from the source (user 2026-12-28).
pub fn additive(
    current: &mut NfoMetadata,
    incoming: &NfoMetadata,
    removed: &[(String, String)],
) -> ScrapeDiff {
    merge(current, incoming, removed, true, true)
}
fn merge(
    current: &mut NfoMetadata,
    incoming: &NfoMetadata,
    removed: &[(String, String)],
    union: bool,
    fill_landscape: bool,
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
        fanart,
        javdb_id,
        website
    );
    if fill_landscape {
        scalar!(landscape);
    }
    if current.runtime_min.is_none() {
        current.runtime_min = incoming.runtime_min;
        additions.runtime_min = incoming.runtime_min;
    }
    if current.rating.is_none() {
        current.rating = incoming.rating;
        additions.rating = incoming.rating;
    }
    let mut removed_actors = Vec::new();
    if union {
        let names: Vec<_> = incoming
            .actors
            .iter()
            .filter(|name| !fold_facet_query(name).is_empty() && !blocked("actor", name))
            .collect();
        if !names.is_empty() {
            let old = std::mem::take(&mut current.actors);
            for name in names {
                let key = fold_facet_query(name);
                if current
                    .actors
                    .iter()
                    .any(|value| fold_facet_query(value) == key)
                {
                    continue;
                }
                if let Some(existing) = old.iter().find(|value| fold_facet_query(value) == key) {
                    current.actors.push(existing.clone());
                } else {
                    current.actors.push(name.clone());
                    additions.actors.push(name.clone());
                }
            }
            removed_actors = old
                .into_iter()
                .filter(|name| {
                    !current
                        .actors
                        .iter()
                        .any(|value| fold_facet_query(value) == fold_facet_query(name))
                })
                .collect();
            current.actor_thumbs.retain(|name, _| {
                !removed_actors
                    .iter()
                    .any(|removed| fold_facet_query(removed) == fold_facet_query(name))
            });
        }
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
        if kind == "actor" && union {
            continue;
        }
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
        let url = incoming.actor_thumbs.get(name).or_else(|| {
            union
                .then(|| {
                    incoming
                        .actor_thumbs
                        .iter()
                        .find(|(key, _)| fold_facet_query(key) == fold_facet_query(name))
                        .map(|(_, url)| url)
                })
                .flatten()
        });
        if let Some(url) = url {
            current
                .actor_thumbs
                .entry(name.clone())
                .or_insert_with(|| url.clone());
        }
    }
    ScrapeDiff {
        additions,
        removed_actors,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mypikpak_domain::library::{CoverSource, ScrapeCandidate, ScrapeSourceKind};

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
            false,
        );
        assert_eq!(a.tags, ["A"]);
        assert_eq!(a.studio, "s");
    }
    #[test]
    fn sbr_r7_a_fill_brings_no_reference_picture_to_a_covered_hit() {
        let reference = NfoMetadata {
            landscape: "https://example.test/reference.jpg".into(),
            ..Default::default()
        };
        let mut hit = ScrapeCandidate {
            candidate_id: "dmm".into(),
            source: ScrapeSourceKind::Dmm,
            metadata: NfoMetadata::default(),
            cover: CoverSource::DmmOfficialHd,
            diff: ScrapeDiff::default(),
        };
        fill(&mut hit.metadata, &reference, hit.cover.has_picture());
        assert!(hit.metadata.landscape.is_empty());

        hit.cover = CoverSource::NoOfficialCover;
        fill(&mut hit.metadata, &reference, hit.cover.has_picture());
        assert_eq!(hit.metadata.landscape, reference.landscape);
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
    fn cast(names: &[&str]) -> NfoMetadata {
        NfoMetadata {
            actors: names.iter().map(|s| (*s).into()).collect(),
            ..Default::default()
        }
    }
    #[test]
    fn lc88_r2_source_cast_replaces_latin_names_and_men() {
        let mut old = cast(&["Alice", "Man"]);
        old.actor_thumbs.insert("Man".into(), "old".into());
        let diff = additive(&mut old, &cast(&["女性"]), &[]);
        assert_eq!(old.actors, ["女性"]);
        assert_eq!(diff.removed_actors, ["Alice", "Man"]);
        assert_eq!(diff.additions.actors, ["女性"]);
        assert!(old.actor_thumbs.is_empty());
    }
    #[test]
    fn lc88_r2_no_performer_in_hit_changes_nothing() {
        let mut old = cast(&["Alice"]);
        let diff = additive(&mut old, &cast(&[]), &[]);
        assert_eq!(old.actors, ["Alice"]);
        assert!(diff.removed_actors.is_empty());
    }
    #[test]
    fn lc88_r2_removed_by_user_stays_removed() {
        let mut old = cast(&["Alice", "Man"]);
        let diff = additive(
            &mut old,
            &cast(&["Alice", "Bob"]),
            &[("actor".into(), fold_facet_query("Bob"))],
        );
        assert_eq!(old.actors, ["Alice"]);
        assert_eq!(diff.removed_actors, ["Man"]);
        let diff = additive(
            &mut old,
            &cast(&["Bob"]),
            &[("actor".into(), fold_facet_query("Bob"))],
        );
        assert_eq!(old.actors, ["Alice"]);
        assert!(diff.removed_actors.is_empty());
    }
    #[test]
    fn lc88_r2_equal_name_keeps_spelling() {
        let mut old = cast(&["Ａlice", "Bob"]);
        let diff = additive(&mut old, &cast(&["bob", "alice"]), &[]);
        assert_eq!(old.actors, ["Bob", "Ａlice"]);
        assert!(diff.removed_actors.is_empty());
        assert!(diff.additions.actors.is_empty());
    }
    #[test]
    fn lc88_r2_tags_still_union() {
        let mut old = NfoMetadata {
            tags: vec!["A".into()],
            directors: vec!["D".into()],
            ..Default::default()
        };
        let incoming = NfoMetadata {
            tags: vec!["B".into()],
            directors: vec!["E".into()],
            ..Default::default()
        };
        additive(&mut old, &incoming, &[]);
        assert_eq!(old.tags, ["A", "B"]);
        assert_eq!(old.directors, ["D", "E"]);
    }
}
