//! SRC-M1: the stations of a censored work: DMM, the site of the maker when the
//! label has one, JavLibrary, JavDB. One that has nothing, refuses or does not
//! answer passes the work on, and a hit is never lost because a later one fails.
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
    javlibrary: Source<'_>,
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
            fill_dmm_hit(lookup, hit, dmm, maker, javlibrary, javdb).await;
        }
        return first;
    }
    if let Ok(mut hits) = ask_maker(lookup, maker).await
        && !hits.is_empty()
    {
        if let [hit] = hits.as_mut_slice() {
            fill_from_stations(lookup, hit, None, javlibrary, javdb).await;
        }
        return Ok(hits);
    }
    after_javlibrary(lookup, first, javlibrary, javdb).await
}

// reuse-ignore: the last two stations of in_order; lookup_observed chooses the route.
async fn after_javlibrary(
    lookup: ScrapeLookup<'_>,
    first: Result<Vec<ScrapeCandidate>, DomainError>,
    javlibrary: Source<'_>,
    javdb: Source<'_>,
) -> Result<Vec<ScrapeCandidate>, DomainError> {
    let library = ask_javlibrary(lookup, javlibrary, javdb.1).await;
    let check_required = matches!(&library, Err(DomainError::ScrapeCheckRequired));
    if let Ok(mut hits) = library
        && !hits.is_empty()
    {
        if let [hit] = hits.as_mut_slice() {
            fill_from_javdb(lookup, hit, javlibrary.1, javdb).await;
        }
        return Ok(hits);
    }
    // JavDB has the rest of the time, and its answer is the answer.
    let last = lookup.site(javdb.0, javdb.1).await;
    if check_required && gave_nothing(&last) {
        return Err(DomainError::ScrapeCheckRequired);
    }
    match (first, last) {
        // "No such work" would hide that DMM did not answer.
        (Err(error), Ok(hits)) if hits.is_empty() => Err(error),
        (_, last) => last,
    }
}

async fn fill_dmm_hit(
    lookup: ScrapeLookup<'_>,
    hit: &mut ScrapeCandidate,
    dmm: Source<'_>,
    maker: Option<&dyn ScrapeSource>,
    javlibrary: Source<'_>,
    javdb: Source<'_>,
) {
    let hit_site = fill_from_maker(lookup, hit, dmm.1, maker).await;
    fill_from_stations(lookup, hit, hit_site, javlibrary, javdb).await;
}

// reuse-ignore: fills a hit from the maker; site_with_fill asks a site and its memory.
async fn fill_from_maker(
    lookup: ScrapeLookup<'_>,
    hit: &mut ScrapeCandidate,
    mut hit_site: Option<Site>,
    maker: Option<&dyn ScrapeSource>,
) -> Option<Site> {
    if !maker.is_some_and(|_| maker_can_fill(&hit.metadata)) {
        return hit_site;
    }
    let answer = ask_maker(lookup, maker).await;
    // The memory keeps what DMM and JavDB said, never a mixture, and
    // nothing while the maker still owes its answer (R6-6).
    if !answer.as_ref().is_ok_and(Vec::is_empty) {
        hit_site = None;
    }
    if let Ok([extra]) = answer.as_deref() {
        let has_cover = hit.cover.has_picture();
        merge::fill(&mut hit.metadata, &extra.metadata, has_cover);
    }
    hit_site
}

async fn fill_from_stations(
    lookup: ScrapeLookup<'_>,
    hit: &mut ScrapeCandidate,
    mut hit_site: Option<Site>,
    javlibrary: Source<'_>,
    javdb: Source<'_>,
) {
    if fill_from_javlibrary(lookup, hit, javlibrary).await {
        hit_site = None;
    }
    fill_from_javdb(lookup, hit, hit_site, javdb).await;
}

async fn fill_from_javlibrary(
    lookup: ScrapeLookup<'_>,
    hit: &mut ScrapeCandidate,
    javlibrary: Source<'_>,
) -> bool {
    if !incomplete(&hit.metadata) {
        return false;
    }
    let Ok(other) = lookup
        .station(
            StepTime::Leaves(limits::SCRAPE_FILL_LEAVES_MS),
            lookup.site(javlibrary.0, javlibrary.1),
        )
        .await
    else {
        return false;
    };
    if !matches!(other.as_slice(), [_]) {
        return false;
    }
    lookup.fill_hit(hit, None, &other, javlibrary.1);
    true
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

async fn ask_javlibrary(
    lookup: ScrapeLookup<'_>,
    javlibrary: Source<'_>,
    fill_site: Option<Site>,
) -> Result<Vec<ScrapeCandidate>, DomainError> {
    lookup
        .station(
            StepTime::Leaves(limits::SCRAPE_JAVLIBRARY_LEAVES_MS),
            lookup.site_with_fill(javlibrary.0, javlibrary.1, fill_site),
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

fn gave_nothing(result: &Result<Vec<ScrapeCandidate>, DomainError>) -> bool {
    !result.as_ref().is_ok_and(|hits| !hits.is_empty())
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
