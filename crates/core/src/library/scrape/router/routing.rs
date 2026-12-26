use super::super::{ScrapeLookup, stations::in_order};
use crate::library::{CodeKind, D2PassVariant, classify, ports::*};
use mypikpak_domain::library::{ScrapeCandidate, ScrapeSourceKind};
use std::sync::Arc;

pub struct ScrapeRouter {
    pub dmm: Arc<dyn ScrapeSource>,
    pub javdb: Arc<dyn ScrapeSource>,
    pub one_pondo: Arc<dyn ScrapeSource>,
    pub ten_musume: Arc<dyn ScrapeSource>,
    pub pacopacomama: Arc<dyn ScrapeSource>,
    pub carib: Arc<dyn ScrapeSource>,
    pub tokyo_hot: Arc<dyn ScrapeSource>,
    /// SRC-M1: the sites of makers; serves only the labels of its table.
    pub maker: Arc<dyn ScrapeSource>,
}

impl ScrapeRouter {
    // reuse-ignore: routing uses decoded code kinds to select a source and its lane.
    fn primary(&self, kind: CodeKind) -> (&dyn ScrapeSource, Site) {
        match kind {
            CodeKind::Censored => (self.dmm.as_ref(), Site::Dmm),
            CodeKind::D2Pass(D2PassVariant::OnePondo | D2PassVariant::Ambiguous) => {
                (self.one_pondo.as_ref(), Site::OnePondo)
            }
            CodeKind::D2Pass(D2PassVariant::TenMusume) => {
                (self.ten_musume.as_ref(), Site::TenMusume)
            }
            CodeKind::D2Pass(D2PassVariant::Pacopacomama) => {
                (self.pacopacomama.as_ref(), Site::Pacopacomama)
            }
            CodeKind::Carib => (self.carib.as_ref(), Site::Carib),
            CodeKind::TokyoHot => (self.tokyo_hot.as_ref(), Site::TokyoHot),
            CodeKind::Heyzo | CodeKind::Fc2 | CodeKind::Unknown => {
                (self.javdb.as_ref(), Site::JavDb)
            }
        }
    }
}

impl ScrapeSource for ScrapeRouter {
    fn lookup<'a>(
        &'a self,
        http: &'a dyn ScrapeHttp,
        code: &'a str,
    ) -> LibraryFuture<'a, Vec<ScrapeCandidate>> {
        self.lookup_kind(http, code, None)
    }

    fn lookup_kind<'a>(
        &'a self,
        http: &'a dyn ScrapeHttp,
        code: &'a str,
        kind: Option<CodeKind>,
    ) -> LibraryFuture<'a, Vec<ScrapeCandidate>> {
        self.lookup_observed(ScrapeLookup::plain(http, code, kind))
    }

    // reuse-ignore: this dispatches live lookups after the stored kind has been decoded.
    fn lookup_observed<'a>(
        &'a self,
        mut lookup: ScrapeLookup<'a>,
    ) -> LibraryFuture<'a, Vec<ScrapeCandidate>> {
        Box::pin(async move {
            lookup.check()?;
            let kind = lookup.kind.unwrap_or_else(|| classify(lookup.code));
            lookup.kind = Some(kind);
            let (primary, site) = self.primary(kind);
            let javdb = (self.javdb.as_ref(), Some(Site::JavDb));
            if site == Site::Dmm {
                let maker = self.maker.serves(lookup.code).then(|| self.maker.as_ref());
                return in_order(lookup, (primary, Some(site)), maker, javdb).await;
            }
            let hits = lookup.site(primary, Some(site)).await;
            if site == Site::JavDb || hits.as_ref().is_ok_and(|hits| !hits.is_empty()) {
                return hits;
            }
            let lookup = lookup.secondary();
            if kind == CodeKind::D2Pass(D2PassVariant::Ambiguous) {
                // The stored number cannot distinguish these factories.
                for (source, site) in [
                    (self.pacopacomama.as_ref(), Site::Pacopacomama),
                    (self.ten_musume.as_ref(), Site::TenMusume),
                    (self.carib.as_ref(), Site::Carib),
                ] {
                    if let Ok(hits) = lookup.site(source, Some(site)).await
                        && !hits.is_empty()
                    {
                        return Ok(hits);
                    }
                }
            }
            lookup.site(javdb.0, javdb.1).await
        })
    }

    fn admission_route(&self, kind: CodeKind) -> Option<Site> {
        Some(self.primary(kind).1)
    }

    fn refusing_source(&self) -> Option<ScrapeSourceKind> {
        self.javdb.refusing_source()
    }
}
