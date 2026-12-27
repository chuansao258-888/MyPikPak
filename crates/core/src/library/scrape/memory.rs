use super::super::{CodeKind, ports::Site};
use crate::{limits::LIBRARY_SCRAPE_MEMORY_WORKS, shared::sync::lock};
use mypikpak_domain::library::{NfoMetadata, ScrapeCandidate};
use std::{
    collections::{HashMap, VecDeque},
    sync::Mutex,
};

type WorkKey = (String, CodeKind);
type Answers = HashMap<Site, Answer>;

#[derive(Clone)]
pub(super) struct Answer {
    pub(super) hit: ScrapeCandidate,
    pub(super) fill: Option<(Site, ScrapeCandidate)>,
}

#[derive(Default)]
pub(crate) struct AnswerMemory(Mutex<Entries>);

#[derive(Default)]
struct Entries {
    works: HashMap<WorkKey, Answers>,
    order: VecDeque<WorkKey>,
}

impl AnswerMemory {
    pub(super) fn get(&self, code: &str, kind: CodeKind, site: Site) -> Option<Answer> {
        lock(&self.0)
            .works
            .get(&(code.to_owned(), kind))?
            .get(&site)
            .cloned()
    }

    // reuse-ignore: this only stores a complete answer; site_with_fill reads and asks.
    pub(super) fn remember(
        &self,
        code: &str,
        kind: CodeKind,
        site: Site,
        hits: &[ScrapeCandidate],
    ) {
        let [hit] = hits else { return };
        if !incomplete(&hit.metadata) {
            self.insert(
                code,
                kind,
                site,
                Answer {
                    hit: hit.clone(),
                    fill: None,
                },
            );
        }
    }

    pub(super) fn remember_fill(
        &self,
        code: &str,
        kind: CodeKind,
        site: Site,
        hit: ScrapeCandidate,
        fill: (Site, ScrapeCandidate),
    ) {
        self.insert(
            code,
            kind,
            site,
            Answer {
                hit,
                fill: Some(fill),
            },
        );
    }

    fn insert(&self, code: &str, kind: CodeKind, site: Site, answer: Answer) {
        let key = (code.to_owned(), kind);
        let mut entries = lock(&self.0);
        if !entries.works.contains_key(&key) {
            if entries.works.len() == LIBRARY_SCRAPE_MEMORY_WORKS
                && let Some(oldest) = entries.order.pop_front()
            {
                entries.works.remove(&oldest);
            }
            entries.order.push_back(key.clone());
        }
        entries.works.entry(key).or_default().insert(site, answer);
    }
}

// reuse-ignore: the shared completeness policy for fallback and the site cache.
// SBR-R21: a missing plot, original title, series or rating is no reason to ask the next site:
// the later ones have no plot, many works have no series, and JavDB counts every page.
pub(super) fn incomplete(m: &NfoMetadata) -> bool {
    [&m.title, &m.release_date, &m.studio, &m.label]
        .iter()
        .any(|v| v.is_empty())
        || (m.fanart.is_empty() && m.landscape.is_empty())
        || m.runtime_min.is_none()
        || m.actors.is_empty()
        || m.tags.is_empty()
        || m.directors.is_empty()
}
