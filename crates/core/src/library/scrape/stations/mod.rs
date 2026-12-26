//! SRC-M1: the stations of a censored work: DMM, the site of the maker when the
//! label has one, JavDB. One that has nothing, refuses or does not answer passes
//! the work on, and a hit is never lost because a later one fails.
use super::{
    super::{merge, ports::*},
    lookup::{ScrapeLookup, Source},
    memory::incomplete,
};
use mypikpak_domain::{
    error::DomainError,
    library::{NfoMetadata, ScrapeCandidate},
    limits,
};

// reuse-ignore: the order of the stations with their times; with_fallback asks two without.
pub(super) async fn in_order(
    lookup: ScrapeLookup<'_>,
    dmm: Source<'_>,
    maker: Option<&dyn ScrapeSource>,
    javdb: Source<'_>,
) -> Result<Vec<ScrapeCandidate>, DomainError> {
    let mut first = lookup
        .station(
            StepTime::Leaves(limits::SCRAPE_DMM_LEAVES_MS),
            lookup.site_with_fill(dmm.0, dmm.1, javdb.1),
        )
        .await;
    lookup.end_primary();
    let lookup = lookup.secondary();
    if let Ok(hits) = &mut first
        && !hits.is_empty()
    {
        if let [hit] = hits.as_mut_slice() {
            let mut hit_site = dmm.1;
            if maker.is_some() && maker_can_fill(&hit.metadata) {
                let answer = ask_maker(lookup, maker).await;
                // The memory keeps what DMM and JavDB said, never a mixture, and
                // nothing while the maker still owes its answer (R6-6).
                if !answer.as_ref().is_ok_and(Vec::is_empty) {
                    hit_site = None;
                }
                if let Ok([extra]) = answer.as_deref() {
                    merge::fill(&mut hit.metadata, &extra.metadata);
                }
            }
            fill_from_javdb(lookup, hit, hit_site, javdb).await;
        }
        return first;
    }
    if let Ok(mut hits) = ask_maker(lookup, maker).await
        && !hits.is_empty()
    {
        if let [hit] = hits.as_mut_slice() {
            fill_from_javdb(lookup, hit, None, javdb).await;
        }
        return Ok(hits);
    }
    // JavDB has the rest of the time, and its answer is the answer.
    let last = lookup.site(javdb.0, javdb.1).await;
    match (first, last) {
        // "No such work" would hide that DMM did not answer.
        (Err(error), Ok(hits)) if hits.is_empty() => Err(error),
        (_, last) => last,
    }
}

/// The answer of the maker is not remembered: it has no site of its own there.
// reuse-ignore: the call of station for the maker, used at two places.
async fn ask_maker(
    lookup: ScrapeLookup<'_>,
    maker: Option<&dyn ScrapeSource>,
) -> Result<Vec<ScrapeCandidate>, DomainError> {
    let Some(maker) = maker else {
        return Ok(vec![]);
    };
    lookup
        .station(
            StepTime::Leaves(limits::SCRAPE_MAKER_LEAVES_MS),
            lookup.station(
                StepTime::Share(limits::SCRAPE_MAKER_SHARE_MS),
                lookup.site(maker, None),
            ),
        )
        .await
}

async fn fill_from_javdb(
    lookup: ScrapeLookup<'_>,
    hit: &mut ScrapeCandidate,
    hit_site: Option<Site>,
    javdb: Source<'_>,
) {
    if incomplete(&hit.metadata)
        && let Ok(other) = lookup
            .station(
                StepTime::Leaves(limits::SCRAPE_FILL_LEAVES_MS),
                lookup.site(javdb.0, javdb.1),
            )
            .await
    {
        lookup.fill_hit(hit, hit_site, &other, javdb.1);
    }
}

/// Whether a field is empty that the page of a maker gives (SRC-M1 c).
// reuse-ignore: only the fields a maker gives; incomplete asks for every field.
fn maker_can_fill(m: &NfoMetadata) -> bool {
    [&m.title, &m.release_date, &m.studio, &m.label, &m.fanart]
        .iter()
        .any(|value| value.is_empty())
        || m.runtime_min.is_none()
        || m.actors.is_empty()
}

#[cfg(test)]
mod tests;
